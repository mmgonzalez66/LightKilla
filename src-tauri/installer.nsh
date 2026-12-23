; Lo que LightKilla añade al instalador y al desinstalador de Tauri.
;
; Cuando se actualiza sola, un servicio abre el instalador con `/S /UPDATE` y sin nadie delante: en
; silencio, nada puede quedarse esperando una respuesta.

; Los dos programas, siempre en la misma carpeta.
!define APP_EXE "lightkilla.exe"
!define SERVICE_EXE "lightkilla-servicio.exe"

; Lo que `lightkilla-servicio.exe` deja puesto en Windows.
!define TASK "LightKilla - actualizaciones"
!define RAM_SERVICE "LightKillaRam"
!define UPDATE_SERVICE "LightKillaActualizar"

; La carpeta donde el servicio de las actualizaciones deja los instaladores, y el archivo que tiene cogido
; ahí quien instala a mano.
!define UPDATES "actualizaciones"
!define TURN "instalando.exe"

; Cómo puede quedar LightKilla al volver atrás.
!define BACK "Sigue la versión de antes."
!define UNFINISHED "Ha quedado a medias."
!define HALFWAY "Ha quedado a medias: otro programa no deja volver a la versión de antes."

; El archivo `${TURN}`, mientras está cogido.
Var Turn
; El instalador que no se deja borrar.
Var InUse
; Dónde están los dos programas de antes mientras se copian los nuevos.
Var OldApp
Var OldService
; La versión que enseñaba Windows.
Var OldVersion
; Una de las tres frases de arriba, o nada si no se ha vuelto atrás.
Var Outcome
; Lo que Windows todavía tiene de LightKilla al desinstalarla.
Var Left
; Lo que contesta el programa del servicio: su código de salida, `error` si no se ha podido abrir o
; `timeout` si no acaba, y lo que ha escrito.
Var ServiceResult
Var ServiceOutput
; Si se pidió borrar los datos del usuario: `$DeleteAppDataCheckboxState` se pone a 0 antes de tiempo.
Var DeleteUserData
Var RunAsUserResult

; Cuenta que algo ha ido mal. En silencio no enseña nada y con `/P` lo deja en los detalles.
!macro Tell message
  DetailPrint "${message}"
  ${If} ${Silent}
    !insertmacro WriteErrorToConsole "${message}$\n"
  ${EndIf}
  ${If} $PassiveMode <> 1
    MessageBox MB_ICONEXCLAMATION "${message}" /SD IDOK
  ${EndIf}
!macroend

; Si la app está abierta, la cierra o no sigue. Después de actualizarse sola puede seguir abierta con el
; programa de antes, que está apartado.
!macro CloseApp
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${APP_EXE}" "${PRODUCTNAME}"
  FindFirst $R0 $R1 "$INSTDIR\${APP_EXE}.*.viejo"
  ${DoWhile} $R1 != ""
    !insertmacro CheckIfAppIsRunning "$INSTDIR\$R1" "${PRODUCTNAME}"
    FindNext $R0 $R1
  ${Loop}
  FindClose $R0
!macroend

; Quien abre el instalador a mano y el servicio de las actualizaciones no pueden trabajar a la vez: uno
; borraría los programas que ha apartado el otro. Cada uno tiene cogido mientras trabaja un `.exe` de
; `${UPDATES}`, que nadie más puede borrar: primero coge el suyo y después mira si hay otro. Así, si
; empiezan a la vez, siempre hay uno que ve al otro. Los que no son de nadie se borran.
;
; Insiste 5 segundos, porque el servicio puede estar solo mirando si hay algo que ordenar. Si `$InUse` no
; queda vacío, hay otro trabajando.
Function TakeTurn
  ${For} $R0 1 10
    CreateDirectory "$INSTDIR\${UPDATES}"
    ${If} $Turn == ""
      ; Mientras lo tiene abierto, NSIS solo deja leerlo.
      FileOpen $Turn "$INSTDIR\${UPDATES}\${TURN}" w
    ${EndIf}
    StrCpy $InUse ""
    FindFirst $0 $1 "$INSTDIR\${UPDATES}\*.exe"
    ${DoWhile} $1 != ""
      ${If} $1 != "${TURN}"
      ${OrIf} $Turn == ""
        ClearErrors
        Delete "$INSTDIR\${UPDATES}\$1"
        ${If} ${Errors}
          StrCpy $InUse $1
        ${EndIf}
      ${EndIf}
      FindNext $0 $1
    ${Loop}
    FindClose $0
    ${If} $InUse == ""
    ${AndIf} $Turn != ""
      Return
    ${EndIf}
    Sleep 500
  ${Next}
  ; Si no hay nadie, es que ahí no se puede escribir. El servicio tampoco podría: se instala igual.
  Call LeaveTurn
FunctionEnd

Function LeaveTurn
  FileClose $Turn
  StrCpy $Turn ""
  Delete "$INSTDIR\${UPDATES}\${TURN}"
  ${IfNot} ${FileExists} "$INSTDIR\${SERVICE_EXE}"
    ; La carpeta es del servicio: si no lo hay, el desinstalador puede ser el de la 0.1.0, que no la conoce.
    RMDir "$INSTDIR\${UPDATES}"
  ${EndIf}
FunctionEnd

; Si no puede cogerlo, lo cuenta y para sin haber tocado nada.
!macro TakeTurnOrStop
  Call TakeTurn
  ${If} $InUse != ""
    !insertmacro Tell "LightKilla se está actualizando sola y no se ha instalado nada. Espera unos minutos y vuelve a abrir el instalador."
    Abort "LightKilla se está actualizando: no se ha instalado nada."
  ${EndIf}
!macroend

; Windows no deja sustituir un programa en uso, pero sí cambiarle el nombre: queda como
; `<programa>.<N>.viejo`. N es mayor que todos los que haya, porque el servicio de las actualizaciones
; recupera el más alto.
!macro SetAside program old
  ${If} ${FileExists} "$INSTDIR\${program}"
    StrCpy $0 0
    StrLen $1 "${program}."
    FindFirst $2 $3 "$INSTDIR\${program}.*.viejo"
    ${DoWhile} $3 != ""
      StrCpy $3 $3 -6 $1
      ${If} $3 > $0
        StrCpy $0 $3
      ${EndIf}
      FindNext $2 $3
    ${Loop}
    FindClose $2
    IntOp $0 $0 + 1
    StrCpy ${old} "$INSTDIR\${program}.$0.viejo"
    Rename "$INSTDIR\${program}" "${old}"
  ${EndIf}
!macroend

; Vuelve a poner en su sitio un programa apartado y deja en `$0` si ha podido. Mientras no puede, se
; queda el que haya: mejor el nuevo que ninguno.
!macro PutBack program old
  StrCpy $0 1
  ${If} ${FileExists} "${old}"
    ; 1: sustituye de una vez al que haya.
    System::Call 'kernel32::MoveFileEx(t "${old}", t "$INSTDIR\${program}", i 1) i .r0'
    ${If} $0 = 0
      ; Quien lo tiene abierto no deja moverlo, pero quizá sí leerlo.
      System::Call 'kernel32::CopyFile(t "${old}", t "$INSTDIR\${program}.copia.viejo", i 0) i .r0'
      ${If} $0 <> 0
        System::Call 'kernel32::MoveFileEx(t "$INSTDIR\${program}.copia.viejo", t "$INSTDIR\${program}", i 1) i .r0'
      ${EndIf}
      Delete "$INSTDIR\${program}.copia.viejo"
      ${If} $0 = 0
      ${AndIfNot} ${FileExists} "$INSTDIR\${program}"
        ; Quien tiene abierta la carpeta puede no dejar cambiar el nombre a nada hacia ella, pero sí copiar.
        System::Call 'kernel32::CopyFile(t "${old}", t "$INSTDIR\${program}", i 1) i .r0'
      ${EndIf}
    ${EndIf}
    ${If} $0 = 0
      ; Si lo que está en uso es el de su sitio, vale cuando es el mismo, como la copia del servicio.
      GetFileTime "${old}" $1 $2
      GetFileTime "$INSTDIR\${program}" $3 $4
      ${If} "$1 $2" == "$3 $4"
        StrCpy $0 1
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; Vuelven los dos programas de antes, aunque ya se hubiera copiado alguno nuevo. Insiste 5 segundos,
; porque un antivirus puede tenerlos abiertos un momento, y deja en `$Outcome` cómo ha quedado.
Function PutBackBoth
  ${If} "$OldApp$OldService" == ""
    StrCpy $Outcome "${UNFINISHED}"
    Return
  ${EndIf}
  StrCpy $R2 0
  ${For} $R0 1 10
    ; Primero el del servicio, que sabe recuperar el otro.
    !insertmacro PutBack "${SERVICE_EXE}" $OldService
    StrCpy $R1 $0
    ; Un servicio nuevo con la app de antes ya no vería nada que instalar y se quedarían así: si él no
    ; puede volver, ella solo vuelve cuando no hay otra.
    ${If} $R1 = 1
    ${OrIfNot} ${FileExists} "$INSTDIR\${APP_EXE}"
      !insertmacro PutBack "${APP_EXE}" $OldApp
      StrCpy $R2 $0
      ${If} $R1 = 1
      ${AndIf} $R2 = 1
        ${If} $OldService == ""
          ; La 0.1.0 no tenía.
          Delete "$INSTDIR\${SERVICE_EXE}"
        ${EndIf}
        StrCpy $Outcome "${BACK}"
        ${If} $OldApp == ""
        ${AndIf} ${FileExists} "$INSTDIR\${APP_EXE}"
          ; Antes faltaba: la app que queda es la nueva, y Windows tiene que enseñar su versión.
          StrCpy $Outcome "${UNFINISHED}"
          StrCpy $OldVersion ""
        ${EndIf}
        Return
      ${EndIf}
    ${EndIf}
    Sleep 500
  ${Next}
  StrCpy $Outcome "${HALFWAY}"
  ${If} $R2 = 0
    ; La app que queda es la nueva: Windows tiene que enseñar su versión.
    StrCpy $OldVersion ""
  ${EndIf}
FunctionEnd

; Si la copia falla o se cancela a medias. Los ganchos que paran ya han vuelto atrás y lo han contado.
Function .onInstFailed
  ${If} $Outcome == ""
    Call PutBackBoth
    ${If} $Turn != ""
      ; Los avisos pueden quedarse abiertos horas. Si no lo tiene, la carpeta puede ser de otro programa.
      Call LeaveTurn
    ${EndIf}
    ${If} $Outcome == "${HALFWAY}"
      ; `Tell` no vale aquí: usa cosas que la plantilla define después.
      MessageBox MB_ICONEXCLAMATION "LightKilla no se ha instalado. ${HALFWAY} Vuelve a abrir el instalador." /SD IDOK
    ${EndIf}
  ${EndIf}
FunctionEnd

; La plantilla escribe la versión nueva antes de saber si todo ha ido bien.
!macro RestoreVersion
  ${If} $OldVersion != ""
    WriteRegStr SHCTX "${UNINSTKEY}" "DisplayVersion" $OldVersion
  ${EndIf}
!macroend

; Vuelve atrás, cuenta por qué y cómo ha quedado, y para.
!macro GoBack why advice abort
  Call PutBackBoth
  Call LeaveTurn
  !insertmacro RestoreVersion
  !insertmacro Tell "${why} $Outcome ${advice}"
  Abort "${abort}"
!macroend

; Los programas nuevos no se han podido copiar.
!macro NotCopied
  !insertmacro GoBack "No se han podido copiar los programas de LightKilla." "Vuelve a abrir el instalador." "Faltan programas: no se ha podido instalar."
!macroend

; Le da una orden al programa del servicio, sin enseñar su consola. Él espera como mucho medio minuto a
; Windows: si en minuto y medio no ha acabado, se cierra.
!macro RunService order
  DetailPrint "Servicios de Windows: ${order}..."
  nsExec::ExecToStack /MBCS /TIMEOUT=90000 '"$INSTDIR\${SERVICE_EXE}" ${order}'
  Pop $ServiceResult
  Pop $ServiceOutput
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} ${Silent}
  ${AndIf} $UpdateMode = 1
    ; Lo ejecuta el sistema, y la plantilla vuelve a guardar el acceso directo del escritorio público: en
    ; algunos PC, cualquiera puede cambiar esa carpeta por un enlace a otra. Así no se siguen los que ha
    ; creado alguien sin permisos de administrador (16 es `ProcessRedirectionTrustPolicy`). Si este Windows no
    ; lo admite, todo sigue igual. A mano no se pone: hay quien tiene su carpeta temporal en otro disco con uno.
    System::Call 'kernel32::SetProcessMitigationPolicy(i 16, *i 1, p 4) i .r0'
  ${EndIf}

  ; Fuera de Archivos de programa cualquiera podría cambiar `uninstall.exe`, que después corre como
  ; administrador. Se comprueba antes de copiar nada, y también con `/S` y `/D=`.
  ${If} $INSTDIR != "$PROGRAMFILES64\${PRODUCTNAME}"
    ${If} ${Silent}
      !insertmacro WriteErrorToConsole "LightKilla solo se puede instalar en $PROGRAMFILES64\${PRODUCTNAME}. No se ha instalado nada.$\n"
    ${Else}
      MessageBox MB_ICONSTOP "LightKilla solo se puede instalar en esta carpeta, protegida por Windows:$\n$\n$PROGRAMFILES64\${PRODUCTNAME}$\n$\nEn otra, cualquier programa podría cambiar sus archivos, y algunos se ejecutan como administrador. No se ha instalado nada: abre otra vez el instalador y elige esa carpeta."
    ${EndIf}
    ; La plantilla ya la ha creado. Solo se quita si está vacía.
    SetOutPath "$TEMP"
    RMDir "$INSTDIR"
    Abort "Carpeta no permitida: no se ha instalado nada."
  ${EndIf}

  ; Cuando se actualiza sola, el servicio no puede cerrar la app: sigue abierta con el programa de antes
  ; hasta que se reinicia.
  ${IfNot} ${Silent}
  ${OrIf} $UpdateMode <> 1
    ; Antes de tocar nada: si no se puede o se cancela, todo sigue como estaba. Mientras pregunta por la
    ; app no tiene cogido el turno: la pregunta puede quedarse abierta horas.
    !insertmacro TakeTurnOrStop
    Call LeaveTurn
    !insertmacro CloseApp
    !insertmacro TakeTurnOrStop
  ${EndIf}

  ReadRegStr $OldVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  ; Primero la app: si se corta aquí, el servicio la recupera.
  !insertmacro SetAside "${APP_EXE}" $OldApp
  !insertmacro SetAside "${SERVICE_EXE}" $OldService
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
  ${OrIf} ${FileExists} "$INSTDIR\${SERVICE_EXE}"
    !insertmacro GoBack "Otro programa está usando los archivos de LightKilla y no se ha instalado nada." "Espera un momento y vuelve a abrir el instalador." "Archivos en uso: no se ha instalado nada."
  ${EndIf}

  ${If} ${FileExists} "$OldService"
    ; Si el PC se apaga a media copia, tiene que seguir habiendo un servicio que lo arregle. Esta copia del
    ; de antes no está en uso: el nuevo puede sustituirla.
    System::Call 'kernel32::CopyFile(t "$OldService", t "$INSTDIR\${SERVICE_EXE}", i 0) i .r0'
    ${If} $0 = 0
      !insertmacro GoBack "No se ha podido copiar el programa de antes y no se ha instalado nada." "Comprueba que queda sitio en el disco y vuelve a abrir el instalador. Si sigue igual, desinstala antes LightKilla." "No se ha podido copiar el programa de antes: no se ha instalado nada."
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; En silencio, lo que no se puede copiar se salta sin avisar. Los de antes están apartados: si hay
  ; alguno con su nombre, es el nuevo o la copia del servicio.
  ${IfNot} ${FileExists} "$INSTDIR\${APP_EXE}"
  ${OrIfNot} ${FileExists} "$INSTDIR\${SERVICE_EXE}"
    !insertmacro NotCopied
  ${EndIf}
  !insertmacro RunService "registrar"
  ; Vaya bien o mal, primero dice su versión: la de la copia es otra. Lo demás son los problemas.
  StrLen $0 "${VERSION}$\n"
  StrCpy $1 $ServiceOutput $0
  ${If} $1 == "${VERSION}$\n"
    StrCpy $ServiceOutput $ServiceOutput "" $0
  ${ElseIf} $ServiceResult == 0
  ${OrIf} $ServiceResult == 1
    !insertmacro NotCopied
  ${EndIf}

  ; Lo que sobra se quita ahora, que ya no hace falta para volver atrás. Cuando se actualiza sola, los
  ; programas de antes los borra el servicio, que todavía puede tener que recuperarlos.
  Delete "$INSTDIR\lightkilla-ram.exe"
  ${IfNot} ${Silent}
  ${OrIf} $UpdateMode <> 1
    Delete "$INSTDIR\*.viejo"
    Call LeaveTurn
  ${EndIf}

  ${If} $ServiceResult != 0
    ${If} ${Silent}
    ${AndIf} $UpdateMode = 1
      ; Con un 3, el servicio de las actualizaciones vuelve a poner los programas de antes.
      !insertmacro RestoreVersion
    ${EndIf}
    !insertmacro Tell "LightKilla se ha instalado, pero falta algo: puede que no cambie las luces de la RAM o que no se actualice sola. Reinicia el PC y vuelve a instalarla.$\n$\n$ServiceOutput"
    ; El 1 y el 2 son de NSIS: cancelado por el usuario y cancelado por el instalador.
    SetErrorLevel 3
  ${EndIf}
!macroend

; Apunta ese servicio si Windows todavía lo tiene. 1060 es que no existe.
!macro CheckService name
  nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\sc.exe" query ${name}'
  Pop $0
  ${If} $0 != 1060
    StrCpy $Left "$Left$\n- El servicio ${name}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Quien abre el desinstalador puede darle otra carpeta, y esto corre como administrador.
  StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"

  ; Tauri borraría los datos del usuario como administrador y siguiendo enlaces, que podrían llevar a
  ; otra carpeta. Con la casilla a 0 no lo hace; se borran al final, en POSTUNINSTALL.
  StrCpy $DeleteUserData $DeleteAppDataCheckboxState
  StrCpy $DeleteAppDataCheckboxState 0

  ; Antes de tocar nada: si se cancela, los servicios y sus archivos siguen como estaban.
  !insertmacro CloseApp

  !insertmacro RunService "retirar"
  ${If} $ServiceResult != 0
  ${AndIf} $ServiceResult != 1
    ; Falta ese programa o no se abre: que la tarea y los servicios no se queden sin él. Si alguna de las
    ; tres falla, se ve al final.
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\schtasks.exe" /delete /f /tn "${TASK}"'
    Pop $0
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\sc.exe" delete ${RAM_SERVICE}'
    Pop $0
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\sc.exe" delete ${UPDATE_SERVICE}'
    Pop $0
  ${EndIf}

  ; Windows no deja borrar un programa en uso. Si es el servicio de las actualizaciones, puede estar
  ; instalando una versión y volvería a ponerlo todo: no se desinstala hasta que acabe. El de la RAM se
  ; cierra solo a los 45 segundos; `retirar` ya ha esperado 30. El programa de ahora se borra el último:
  ; si no se puede con los de antes, sigue en su sitio para repetirlo.
  ${For} $R0 1 40
    Delete "$INSTDIR\${SERVICE_EXE}.*.viejo"
    ${IfNot} ${FileExists} "$INSTDIR\${SERVICE_EXE}.*.viejo"
      Delete "$INSTDIR\${SERVICE_EXE}"
    ${EndIf}
    ${IfNot} ${FileExists} "$INSTDIR\${SERVICE_EXE}*"
      ${ExitFor}
    ${EndIf}
    Sleep 500
  ${Next}
  ${If} ${FileExists} "$INSTDIR\${SERVICE_EXE}*"
    !insertmacro Tell "No se ha desinstalado: LightKilla todavía está trabajando, quizá porque se está actualizando. Espera unos minutos y vuelve a desinstalarla. Si sigue igual, reinicia antes el PC.$\n$\nHasta entonces, o hasta que la instales otra vez, no puede cambiar las luces de la RAM ni actualizarse sola."
    Abort "LightKilla está trabajando: no se ha desinstalado."
  ${EndIf}

  ${If} $ServiceResult != 0
    DetailPrint "$ServiceOutput"
    ; Lo que antes no se ha podido quitar quizá ya no está: se pregunta otra vez y se avisa solo de lo que
    ; queda. Si no hay tarea, `schtasks` da 1.
    StrCpy $Left ""
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\schtasks.exe" /query /tn "${TASK}"'
    Pop $0
    ${If} $0 != 1
      StrCpy $Left "$\n- La tarea programada ${TASK}"
    ${EndIf}
    !insertmacro CheckService ${RAM_SERVICE}
    !insertmacro CheckService ${UPDATE_SERVICE}
    ${If} $Left != ""
      !insertmacro Tell "LightKilla se desinstala, pero puede que Windows todavía conserve esto:$\n$Left$\n$\nReinicia el PC. Si después sigue ahí, instala LightKilla y vuelve a desinstalarla."
    ${EndIf}
  ${EndIf}

  ; El programa de la RAM de la 0.1.0, el informe de la RAM, las licencias de versiones anteriores y lo de las
  ; actualizaciones. Va antes que lo demás porque Tauri solo borra los archivos de esta versión, y solo quita
  ; la carpeta de la app si se ha quedado vacía.
  Delete "$INSTDIR\lightkilla-ram.exe"
  Delete "$INSTDIR\ram-estado.json"
  Delete "$INSTDIR\ram-estado.*.tmp"
  RMDir /r "$INSTDIR\LICENSES"
  RMDir /r /REBOOTOK "$INSTDIR\${UPDATES}"
  Delete /REBOOTOK "$INSTDIR\*.viejo"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Si algo seguía en uso, la carpeta se va con ello al reiniciar.
  ${If} ${FileExists} "$INSTDIR\*.viejo"
    RMDir /REBOOTOK "$INSTDIR"
  ${EndIf}

  ; Solo con la casilla «Eliminar los datos de aplicación». Al actualizar no se toca ningún ajuste.
  ${If} $DeleteUserData = 1
  ${AndIf} $UpdateMode <> 1
    ; El registro, igual que lo hace Tauri.
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"

    ; Los ajustes, las copias de la placa y los datos de la ventana, con los permisos del usuario.
    ; `rd` quita un enlace sin entrar en él, y es ese `cmd` quien sabe las carpetas del usuario.
    nsis_tauri_utils::RunAsUser "$SYSDIR\cmd.exe" '/d /c rd /s /q "%APPDATA%\${PRODUCTNAME}" & rd /s /q "%APPDATA%\${BUNDLEID}" & rd /s /q "%LOCALAPPDATA%\${BUNDLEID}"'
    Pop $RunAsUserResult
    ; Si no ha podido abrirse como el usuario, no se borra nada como administrador: se avisa.
    ${If} $RunAsUserResult <> 0
      DetailPrint "No se han podido borrar los datos de LightKilla."
      ${If} $PassiveMode <> 1
        MessageBox MB_ICONEXCLAMATION "LightKilla se ha desinstalado, pero no se han podido borrar tus datos. Puedes borrar tú estas carpetas:$\n$\n%APPDATA%\${PRODUCTNAME}$\n%APPDATA%\${BUNDLEID}$\n%LOCALAPPDATA%\${BUNDLEID}" /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend
