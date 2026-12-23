# Prueba el instalador de verdad: instala LightKilla, usa sus servicios, la actualiza con la app abierta y la
# desinstala. Con `-SoloEncima`, instala una versión ya publicada, le pone encima la nueva y desinstala. Con
# `-Publicada`, instala una versión anterior y espera a que se ponga sola la última publicada.
# Solo para una máquina de usar y tirar, como las de GitHub: crea servicios, tareas y un usuario.
# Uso: powershell -File scripts/prueba-instalador.ps1 -Instalador <exe>
#   [-Nuevo <exe> [-SoloEncima] | -Publicada <versión>]
param(
    [Parameter(Mandatory)] [string]$Instalador,
    # La versión a la que se actualiza. Si no se da, vuelve a ser la misma.
    [string]$Nuevo = $Instalador,
    # `-Instalador` es de otra versión: cómo deja el PC solo se comprueba con la nueva.
    [switch]$SoloEncima,
    # El número de la última publicada en GitHub: 1.2.3.
    [string]$Publicada
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

$folder = "$env:ProgramW6432\LightKilla"
$app = "$folder\lightkilla.exe"
$program = "$folder\lightkilla-servicio.exe"
$status = "$folder\actualizaciones\estado.json"
$orders = [ordered]@{ LightKillaRam = 'ram'; LightKillaActualizar = 'actualizar' }
$permissions = 'D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)' +
    '(A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)'
$task = 'LightKilla - actualizaciones'
$uninstallKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LightKilla'

# Lo que crea la propia prueba.
$user = 'lk-prueba'
$shared = "$env:PUBLIC\lk-prueba"
$updateTask = 'Prueba del instalador'

function Assert-Equal([string]$what, $got, $expected) {
    if ("$got" -cne "$expected") { throw "MAL: $what. Sale «$got» y se esperaba «$expected»." }
    Write-Host "bien: $what"
}

function Wait-For([string]$what, [int]$seconds, [scriptblock]$ready) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $ready)) {
        if ($clock.Elapsed.TotalSeconds -gt $seconds) { throw "MAL: $what. No ha pasado en $seconds segundos." }
        Start-Sleep -Milliseconds 200
    }
    Write-Host "bien: $what"
}

function Get-Version([string]$file) { (Get-Item $file).VersionInfo.ProductVersion }

function Get-Permissions([string]$name) {
    $text = (sc.exe sdshow $name) -join ''
    (New-Object Security.AccessControl.RawSecurityDescriptor $text).GetSddlForm('Access')
}

# Qué puede hacer cada cuenta con la tarea. Windows añade alguna entrada suya: se suman las de cada una.
function Get-TaskPermissions {
    $service = New-Object -ComObject Schedule.Service
    $service.Connect()
    $text = $service.GetFolder('\').GetTask($task).GetSecurityDescriptor(4)
    $found = @{}
    foreach ($entry in (New-Object Security.AccessControl.RawSecurityDescriptor $text).DiscretionaryAcl) {
        $who = "$($entry.SecurityIdentifier)"
        $found[$who] = $found[$who] -bor $entry.AccessMask
    }
    ($found.Keys | Sort-Object | ForEach-Object { '{0} {1:x}' -f $_, $found[$_] }) -join ', '
}

# Cómo ha acabado un servicio: `Stopped 0 0` si bien y `Stopped 1066 <código>` si da un código suyo.
function Get-Outcome([string]$name) {
    $found = Get-CimInstance Win32_Service -Filter "Name='$name'"
    if (-not $found) { return 'no existe' }
    "$($found.State) $($found.ExitCode) $($found.ServiceSpecificExitCode)"
}

# La tarea salta sola cada pocos minutos y al conectarse a la red: se cruzaría con lo que hace la prueba. El
# servicio puede estar trabajando todavía, por ella o por la app, que también lo usa por su cuenta.
function Disable-UpdateTask {
    Disable-ScheduledTask -TaskPath '\' -TaskName $task | Out-Null
    Wait-For 'el servicio está libre' 90 { (Get-Outcome LightKillaActualizar) -like 'Stopped *' }
}

function Enable-UpdateTask { Enable-ScheduledTask -TaskPath '\' -TaskName $task | Out-Null }

# Le da una orden al servicio de las actualizaciones. La tarea se queda desactivada.
function Send-Order([string[]]$order) {
    Disable-UpdateTask
    sc.exe start LightKillaActualizar @order | Out-Null
    Assert-Equal "el servicio recibe «$order»" $LASTEXITCODE 0
}

# Inicia la tarea programada y espera a que el servicio acabe: más de los 5 minutos que da él al instalador.
function Start-UpdateTask {
    $before = [IO.File]::GetLastWriteTimeUtc($status)
    Start-ScheduledTask -TaskPath '\' -TaskName $task
    Wait-For 'la tarea inicia el servicio y él deja dicho cómo ha ido' 360 {
        [IO.File]::GetLastWriteTimeUtc($status) -gt $before -and (Get-Outcome LightKillaActualizar) -like 'Stopped *'
    }
}

# Por qué ha fallado lo último que ha hecho el servicio de las actualizaciones. Nada, si ha ido bien. Con la orden
# de la tarea acaba con un 0 aunque falle: solo se sabe por aquí.
function Get-UpdateError { (Get-Content $status -Raw -Encoding UTF8 | ConvertFrom-Json).error }

function Install-App([string]$arguments = '/S', [int]$code = 0) {
    $setup = Start-Process $Instalador -ArgumentList $arguments -PassThru
    # Sin pedirlo ahora, no se podría saber con qué código acaba.
    $null = $setup.Handle
    Wait-For 'el instalador acaba sin preguntar' 120 { $setup.HasExited }
    Assert-Equal "el instalador acaba con un $code" $setup.ExitCode $code
}

function Assert-Installed([string]$version) {
    foreach ($name in $orders.Keys) {
        $found = Get-CimInstance Win32_Service -Filter "Name='$name'"
        Assert-Equal "${name}: cuenta, inicio y programa" `
            "$($found.StartName), $($found.StartMode), $($found.PathName)" `
            "LocalSystem, Manual, `"$program`" $($orders[$name])"
        Assert-Equal "${name}: permisos" (Get-Permissions $name) $permissions
    }
    $found = Get-ScheduledTask -TaskPath '\' -TaskName $task
    $order = "$($found.Actions.Execute) $($found.Actions.Arguments)"
    Assert-Equal 'la tarea: cuenta, activada y orden' `
        "$($found.Principal.UserId), $($found.Settings.Enabled), $order" `
        'SYSTEM, True, %SystemRoot%\System32\sc.exe start LightKillaActualizar programada'
    Assert-Equal 'la tarea: al encender, al conectarse a la red y cada cierto tiempo' `
        (($found.Triggers.CimClass.CimClassName | Sort-Object) -join ', ') `
        'MSFT_TaskBootTrigger, MSFT_TaskEventTrigger, MSFT_TaskTimeTrigger'
    # Su dueño, el sistema, los administradores y los usuarios: `120089` es verla y `1f01ff`, todo.
    Assert-Equal 'la tarea: permisos' (Get-TaskPermissions) `
        'S-1-3-4 120089, S-1-5-18 1f01ff, S-1-5-32-544 1f01ff, S-1-5-32-545 120089'
    Assert-Equal 'la versión de la app' (Get-Version $app) $version
    Assert-Equal 'la versión del servicio' (Get-Version $program) $version
    Assert-Equal 'la versión que enseña Windows' (Get-ItemProperty $uninstallKey).DisplayVersion $version
}

function Open-App {
    $opened = Start-Process $app -PassThru
    # Al abrirse pregunta al servicio si hay otra versión, y no puede ser justo mientras se instala.
    Start-Sleep -Seconds 15
    Assert-Equal 'la app se abre y sigue abierta' $opened.HasExited $false
    $opened
}

# Actualiza como lo hace el servicio: con la cuenta del sistema, que no tiene escritorio, y su carpeta
# para lo temporal. Da el código con el que acaba el instalador. Si instala, deja la tarea activada otra vez.
function Update-App {
    Disable-UpdateTask
    $temporary = "$folder\actualizaciones"
    $action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\cmd.exe" `
        -Argument "/d /c `"set TEMP=$temporary&& set TMP=$temporary&& `"$Nuevo`" /S /UPDATE`""
    Register-ScheduledTask $updateTask -User SYSTEM -RunLevel Highest -Action $action | Out-Null
    Start-ScheduledTask $updateTask
    # Mientras no acaba, Windows da estos: todavía no ha empezado, en cola y en marcha.
    Wait-For 'el instalador acaba sin preguntar' 300 {
        (Get-ScheduledTaskInfo $updateTask).LastTaskResult -notin 0x41303, 0x41325, 0x41301
    }
    (Get-ScheduledTaskInfo $updateTask).LastTaskResult
    Unregister-ScheduledTask $updateTask -Confirm:$false
}

# Hace esas órdenes como un usuario sin privilegios. Delante llevan el código que tienen que dar: el 5 es
# «acceso denegado».
function Test-AsUser([string]$what, [string[]]$expected) {
    $results = "$shared\resultado.txt"
    Remove-Item $results -ErrorAction SilentlyContinue
    $batch = @('@echo off', 'cd /d "%~dp0"') + ($expected -replace '^\d+', 'call :probar') +
        @('exit /b', ':probar', '%* > nul 2>&1', '>> resultado.txt echo %errorlevel% %*', 'exit /b')
    Set-Content "$shared\usuario.cmd" $batch -Encoding Ascii
    Start-Process "$env:SystemRoot\System32\cmd.exe" -ArgumentList "/d /c `"$shared\usuario.cmd`"" `
        -Credential $credential -WorkingDirectory $shared -WindowStyle Hidden
    Wait-For 'el usuario prueba todas las órdenes' 60 {
        (Test-Path $results) -and @(Get-Content $results).Count -ge $expected.Count
    }
    Assert-Equal $what ((Get-Content $results) -join "`n") ($expected -join "`n")
}

function Uninstall-App {
    # Sigue desde una copia suya en otra carpeta: hay que esperar a que desaparezca todo.
    Start-Process "$folder\uninstall.exe" -ArgumentList '/S'
    Wait-For 'no queda nada' 120 { -not (Get-Leftovers) }
}

# Todo lo que podría quedar de LightKilla en Windows.
function Get-Leftovers {
    $places = $folder, $uninstallKey, "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\LightKilla.lnk",
        "$env:PUBLIC\Desktop\LightKilla.lnk"
    $places | Where-Object { Test-Path $_ }
    Get-ChildItem $folder -Recurse -ErrorAction SilentlyContinue | ForEach-Object FullName
    Get-Service 'LightKilla*' | ForEach-Object { "servicio $($_.Name)" }
    Get-ScheduledTask | Where-Object TaskName -Like 'LightKilla*' | ForEach-Object { "tarea $($_.TaskName)" }
    Get-Process 'lightkilla*' | ForEach-Object { "programa $($_.Name)" }
}

function Show-State {
    Write-Host '--- Lo que hay al fallar'
    Get-Leftovers | Write-Host
    $orders.Keys | ForEach-Object { Write-Host "${_}: $(Get-Outcome $_)" }
    Get-Content $status -Raw -Encoding UTF8 -ErrorAction SilentlyContinue | Write-Host
}

# Lo que se encontrará la nueva en los PC que ya tienen LightKilla: los archivos, los servicios y la tarea de otra.
function Test-OverPublished {
    Write-Host '--- Instalar la versión publicada'
    Install-App
    Assert-Equal 'la versión de la app' (Get-Version $app) (Get-Version $Instalador)

    # La tarea de la publicada no se inicia: dejaría apuntado qué hay publicado y la nueva no comprobaría su
    # firma. Y si estuviera rota, tampoco dejaría publicar la que la arreglara.
    Write-Host '--- Ponerle encima la nueva'
    Assert-Equal 'el instalador acaba bien' (Update-App) 0
    Assert-Installed (Get-Version $Nuevo)
    # Sin nada apuntado de antes, lo descarga y comprueba su firma. Si no pudiera, tampoco recibiría la que lo
    # arreglara.
    Start-UpdateTask
    Assert-Equal 'ha podido mirar qué hay publicado' (Get-UpdateError) ''

    Write-Host '--- Desinstalar'
    Uninstall-App
}

# Como en el PC de cualquiera: aquí solo se inicia la tarea, y la versión nueva la pone el servicio.
function Test-Published {
    Write-Host '--- Instalar la versión anterior'
    Install-App
    Assert-Equal 'la versión de la app' (Get-Version $app) (Get-Version $Instalador)

    Write-Host "--- Esperar a que se ponga sola la $Publicada"
    # GitHub puede tardar un poco en darla como la última y, si un intento falla, el siguiente es al cuarto de hora.
    Wait-For "la $Publicada se ha puesto sola" 1200 {
        Start-UpdateTask
        $done = (Get-Version $app) -eq $Publicada
        if (-not $done) { Start-Sleep -Seconds 15 }
        $done
    }
    Assert-Equal 'no ha fallado nada' (Get-UpdateError) ''
    Assert-Installed $Publicada
}

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($env:CI -ne 'true' -or -not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Esta prueba instala y desinstala LightKilla de verdad: solo funciona con CI=true y como administrador.'
}
if (Get-Leftovers) { throw 'En este PC ya hay una LightKilla: no se toca.' }
$Instalador = (Resolve-Path $Instalador).ProviderPath
$Nuevo = (Resolve-Path $Nuevo).ProviderPath

if ($SoloEncima -or $Publicada) {
    try { if ($SoloEncima) { Test-OverPublished } else { Test-Published } } catch { Show-State; throw }
    Write-Host 'Todo bien.'
    exit 0
}

try {
    Write-Host '--- Un usuario sin privilegios se adelanta y crea la tarea'
    $password = 'Aa1!' + [guid]::NewGuid().ToString('N').Substring(0, 10)
    net.exe user $user $password /add | Out-Null
    Assert-Equal 'el usuario de prueba se crea' $LASTEXITCODE 0
    $secure = ConvertTo-SecureString $password -AsPlainText -Force
    $credential = New-Object pscredential "$env:COMPUTERNAME\$user", $secure
    New-Item $shared -ItemType Directory | Out-Null
    Test-AsUser 'puede crearla' "0 schtasks.exe /create /tn `"$task`" /tr notepad.exe /sc daily"

    Write-Host '--- Intentar instalarla en otra carpeta'
    Install-App "/S /D=$shared\LightKilla" 2
    Assert-Equal 'no la deja creada' (Test-Path "$shared\LightKilla") $false

    Write-Host '--- Instalar'
    Install-App
    Assert-Installed (Get-Version $Instalador)

    Write-Host '--- El mismo usuario, con LightKilla instalada'
    $nonce = '0123456789abcdef'
    # `copy` da un 1 también si el archivo está en uso: la app está cerrada y estos dos no existen.
    $new = "$folder\nuevo.txt", "$folder\actualizaciones\nuevo.txt"
    # Con la tarea activada: desactivada, nadie podría iniciarla.
    Test-AsUser 'puede ver la tarea y nada más' @(
        "0 schtasks.exe /query /tn `"$task`""
        "1 schtasks.exe /run /tn `"$task`""
        "1 schtasks.exe /change /disable /tn `"$task`""
        "1 schtasks.exe /delete /f /tn `"$task`""
        "5 icacls.exe `"$env:SystemRoot\System32\Tasks\$task`" /grant ${user}:F"
    )
    Disable-UpdateTask
    Test-AsUser 'puede iniciar los servicios y nada más' @(
        "0 sc.exe start LightKillaRam leer $nonce"
        '0 sc.exe start LightKillaActualizar basura'
        '0 sc.exe query LightKillaRam'
        '5 sc.exe stop LightKillaRam'
        '5 sc.exe config LightKillaRam binPath= C:\Windows\notepad.exe'
        '5 sc.exe sdset LightKillaRam D:(A;;GA;;;WD)'
        '5 sc.exe delete LightKillaRam'
        "1 copy /y nul `"$app`""
        "1 copy /y nul `"$($new[0])`""
        "1 copy /y nul `"$($new[1])`""
    )
    Assert-Equal 'no ha creado ningún archivo' (Test-Path $new) 'False False'
    Wait-For '«leer» acaba bien' 60 { (Get-Outcome LightKillaRam) -eq 'Stopped 0 0' }
    $report = Get-Content "$folder\ram-estado.json" -Raw | ConvertFrom-Json
    Assert-Equal "el informe de la RAM es el de esa petición ($($report.cause))" $report.nonce $nonce
    Wait-For 'una orden mala acaba con un 2' 60 { (Get-Outcome LightKillaActualizar) -eq 'Stopped 1066 2' }

    Write-Host '--- La tarea programada'
    # Con las automáticas apagadas solo mira qué hay publicado.
    Send-Order automaticas, no
    Wait-For 'las automáticas se apagan' 60 { (Get-Outcome LightKillaActualizar) -eq 'Stopped 0 0' }
    Enable-UpdateTask
    Start-UpdateTask
    # Tiene que llegar a GitHub con la cuenta del sistema y, si ya hay algo publicado, comprobar su firma.
    Assert-Equal 'ha podido mirar qué hay publicado' (Get-UpdateError) ''

    Write-Host '--- Actualizar sin poder copiar el servicio de antes'
    # Mientras esté abierto así se le puede cambiar el nombre, pero no leerlo.
    $held = [IO.File]::Open($program, 'Open', 'Read', 'Delete')
    Assert-Equal 'el instalador no sigue' (Update-App) 2
    $held.Close()
    Enable-UpdateTask
    Assert-Equal 'no queda nada apartado' (Test-Path "$folder\*.viejo") $false
    Assert-Installed (Get-Version $Instalador)

    Write-Host '--- Actualizar con la app abierta'
    $opened = Open-App
    Assert-Equal 'el instalador acaba bien' (Update-App) 0
    Assert-Equal 'la app de antes sigue abierta' $opened.HasExited $false
    Assert-Equal 'y su programa, apartado' (Test-Path "$app.1.viejo") $true
    # Con la tarea activada otra vez, la app puede ver la versión nueva y reiniciarse: se cierra ya.
    Stop-Process -Id $opened.Id -Force -Confirm:$false
    $opened.WaitForExit()
    Assert-Installed (Get-Version $Nuevo)
    Send-Order automaticas, si
    Wait-For 'lo apartado se borra cuando ya no se usa' 60 { -not (Test-Path "$folder\*.viejo") }

    Write-Host '--- Desinstalar con la app abierta'
    # Como si una versión anterior llevara otra licencia: el desinstalador no la conoce.
    New-Item "$folder\LICENSES\De-otra-version-1.0\viejo.txt" -Force | Out-Null
    $opened = Open-App
    Uninstall-App
}
catch {
    Show-State
    throw
}
finally {
    Unregister-ScheduledTask $updateTask -Confirm:$false -ErrorAction SilentlyContinue
    net.exe user $user /delete | Out-Null
    Remove-Item $shared -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host 'Todo bien.'
# Sin esto, valdría el código del último programa.
exit 0
