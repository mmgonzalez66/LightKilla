<p align="center"><img src="public/logo.svg" width="128" alt="LightKilla"></p>

<h1 align="center">LightKilla</h1>

<p align="center">Las luces del PC, a tu gusto y guardadas en cada componente.</p>

LightKilla es una aplicación para Windows 11 que cambia las luces (RGB) de lo que va dentro del PC: la placa base, los
ventiladores y las tiras conectados a ella, y la memoria RAM. El resultado se guarda **en la memoria de cada componente**,
para que siga igual con la app cerrada y al encender el PC. Mira [qué está probado y qué no](#qué-está-probado-y-qué-no).

- Busca sola los [componentes compatibles](#componentes-compatibles), que de momento son pocos, y dice qué ha visto si no lo son.
- Cada luz tiene su efecto, color, brillo y velocidad, según lo que admita. También puedes apagarlas todas de una vez.
- Windows pide permiso al instalarla. Después, ni para cambiar luces ni para actualizarse.
- Se actualiza sola, aunque no la abras. Si no lo quieres, puedes desactivarlo.
- No deja ningún programa abierto al cerrarla, ni siquiera un icono junto al reloj. Lo que instala para no pedir permisos
  [solo se abre cuando hace falta](#qué-deja-en-tu-pc).
- Sin cuentas y sin telemetría propia. Se conecta a GitHub para actualizarse; la pieza de Windows que dibuja la ventana,
  [a Microsoft](#a-qué-se-conecta).
- No necesita ningún otro programa de luces.

[Compatibles](#componentes-compatibles) · [Instalar](#instalar) · [Usar](#usar) · [Actualizaciones](#actualizaciones) ·
[Qué deja en tu PC](#qué-deja-en-tu-pc) · [Desarrollar](#desarrollar) · [Registro de cambios](CHANGELOG.md)

## Componentes compatibles

| Componente | Cuáles |
|---|---|
| Placa base | MSI con Mystic Light por USB (`0DB0:0076`, 185 bytes) y modelo `7D03` o posterior: conectores JRGB1, JRGB2, JARGB 1 y JARGB 2 |
| Memoria RAM | Con controlador ENE `AUDA0-E6K5-0101`, en placas AMD. Solo se ha probado con DDR5 |

Los ventiladores, las tiras y las luces de la torre se cambian desde el conector de la placa en el que están enchufados. A
cada conector le puedes poner el nombre que quieras.

Esos cuatro conectores son los de los modelos `7E12`, `7E16`, `7E24`, `7E26`, `7E27` y `7E30`. En otro admitido puede faltar
alguno en la lista o salir uno que la placa no tenga: LightKilla lo avisa en **Ajustes › Luces**. El modelo de la tuya sale en la
aplicación **Información del sistema** de Windows, junto al producto de la placa base: `MS-7E27`, por ejemplo.

**¿No sabes si el tuyo vale?** Abre LightKilla: busca sola en cualquier PC con Windows 11 y no cambia ninguna luz hasta que tú
lo pides. Si la placa o la RAM no son compatibles, lo dice. En placas AMD, para saber si la RAM lo es hace falta
[PawnIO](#para-las-luces-de-la-ram-pawnio).

**¿Por qué no hay más?** Escribir a ciegas en la memoria de un aparato puede estropearlo, así que solo entran familias que se
puedan probar con el aparato delante. Tampoco entra un componente que no sepa guardar su configuración.

## Qué está probado y qué no

Con la versión 0.1.0, el 22 de diciembre de 2026, en el PC del autor:

- LightKilla puso en verde fijo los cuatro conectores de la placa MSI PRO B650M-P y los dos módulos de RAM. Lo confirmó
  volviendo a leerlo de cada componente, y no quedó ninguno sin guardar.
- Después apagó la RAM, y también lo confirmó.

Con la 0.2.0, el 23 de diciembre de 2026, en ese mismo PC:

- El instalador publicado la puso encima de otra 0.2.0 anterior.
- Su servicio puso en blanco fijo los dos módulos de RAM, y lo confirmó volviendo a leerlo de cada uno.

Falta por probar:

- Que las luces que pone LightKilla sigan igual tras apagar el PC del todo. Con las luces apagadas sí se comprobó, el 21 de
  diciembre de 2026, antes de la primera versión.
- Que se actualice sola en un PC de verdad. En una máquina de GitHub, la 0.2.0 se puso sola la 0.2.1.
- Cualquier otro modelo de la tabla de compatibles.

El resto se ha probado con aparatos simulados.

## Instalar

1. Descarga el instalador de la [última versión](https://github.com/mmgonzalez66/LightKilla/releases/latest): es el archivo
   que acaba en `_x64-setup.exe`. Si Edge avisa de que no se descarga habitualmente, abre los tres puntos de la descarga,
   elige **Conservar** y confírmalo. También puedes [crearlo tú](#crear-el-instalador) desde el código.
2. Ábrelo. Es probable que salga [un aviso de Windows](#el-aviso-de-windows-al-abrirlo). Después, acepta el permiso de
   administrador: sale en amarillo porque el instalador no lleva firma digital.
3. Deja la carpeta que propone, `C:\Program Files\LightKilla`: es la única que admite. En otra, cualquier programa podría
   cambiar archivos que después se ejecutan con todos los permisos.
4. Abre LightKilla desde el menú Inicio.

La ventana la dibuja WebView2, una pieza de Microsoft que Windows 11 ya trae. Si te faltara, instálala desde
[su página oficial](https://developer.microsoft.com/es-es/microsoft-edge/webview2/) (opción **Programa previo Evergreen**).

### El aviso de Windows al abrirlo

Lo enseña SmartScreen, la protección de Windows que avisa de los programas descargados que aún conoce poca gente. El
instalador no lleva firma digital, un certificado de pago que identifica al autor, y
[sin ella](https://learn.microsoft.com/es-es/windows/apps/package-and-deploy/smartscreen-reputation) cada versión nueva
vuelve a ser una desconocida.

El aviso no dice que haya un virus: dice que Windows no lo sabe. [Comprueba la descarga](#comprobar-la-descarga) y, si está
bien, abre en el aviso la parte de más información y elige ejecutarlo.

Algunos PC tienen además activado el **Control Inteligente de Aplicaciones**, que bloquea los programas sin firma digital que
no conoce y [no admite excepciones](https://support.microsoft.com/es-es/topic/285ea03d-fa88-4d56-882e-6698afdb7003). Si es tu
caso, lo más probable es que Windows no te deje usar LightKilla. Se puede desactivar en Seguridad de Windows, pero entonces
tampoco te protege de los demás programas: piénsalo bien antes.

### Comprobar la descarga

Junto al instalador se publican dos archivos pequeños: `SHA256SUMS`, con su huella (un número que cambia si cambia un solo
byte), y `SHA256SUMS.minisig`, con la firma del autor. Descarga los tres en la misma carpeta, haz clic en ella con el botón
derecho y elige **Abrir en Terminal**. Son dos comprobaciones, y hacen falta las dos. Pega cada orden y pulsa Intro:

1. **La huella** dice si el instalador es el que se publicó y ha llegado entero. Tiene que salir `True`:

   ```powershell
   $huella, $archivo = -split (Get-Content SHA256SUMS); (Get-FileHash $archivo).Hash -eq $huella
   ```

2. **La firma** dice si esa huella es del autor de LightKilla. Hace falta [minisign](https://jedisct1.github.io/minisign/), un
   programa libre: instálalo con `winget install jedisct1.minisign` y abre otra terminal en la carpeta. Tiene que salir
   `Signature and comment signature verified` y, debajo, la versión que has descargado:

   ```powershell
   minisign -Vm SHA256SUMS -P RWS/epCu1QSrTeHJ/L3kG+5hBWC8MLDJuCYHq21zfJr8aKz0MV1eMh6h
   ```

Si alguna falla, no abras el instalador: bórralo y descárgalo otra vez. Las actualizaciones automáticas hacen solas estas dos
comprobaciones.

### Pasar de la 0.1.0 a la 0.2.0

La 0.1.0 no sabe actualizarse, así que la 0.2.0 se instala a mano **una sola vez**. A partir de ahí se actualiza sola.

1. Cierra LightKilla, descarga el instalador nuevo y ábrelo.
2. Dirá que hay una versión anterior y que es mejor desinstalarla, pero no hace falta. Elige **No desinstalar**: la nueva se
   pone encima y conserva tus ajustes. Con **Desinstalar antes de instalar** también se conservan, siempre que no marques
   **Eliminar los datos de aplicación**.

### Para las luces de la RAM: PawnIO

Windows no deja que un programa normal hable con la memoria RAM. Hace falta **PawnIO**, un controlador (un programa que da
acceso a una pieza del PC) que se instala aparte desde [pawnio.eu](https://pawnio.eu). Si falta, LightKilla te lo dice y te
lleva a su página. Las luces de la placa funcionan sin él, y si tu RAM no tiene luces no lo instales: no cambiaría nada.

## Usar

1. Elige una luz en el centro de la ventana.
2. Cambia el efecto, el color, el brillo o la velocidad en el panel.
3. Pulsa **Aplicar cambios**. Hasta entonces no se cambia nada en el componente.

**Apagar todo** actúa al momento, sin pulsar Aplicar. Cuando todas las luces que ves están apagadas, ese mismo botón pasa a ser
**Encender todo**: enciende cada una con su último efecto y color. Las ocultas no cuentan ni se encienden. Con **Deshacer**, en
el aviso que sale después, vuelven las luces y también los cambios que tuvieras sin aplicar. Pasa el ratón por un icono y verás
qué hace.

- **RAM:** se lee sola al abrir la app, y mientras tanto puedes cambiar las demás luces. Si después usas otro programa de
  luces, pulsa la tecla F5 o la flecha en círculo (**Volver a leer los componentes**).
- **Juegos:** con VALORANT, League of Legends, Teamfight Tactics, 2XKO, CS2 o FACEIT abiertos no se toca la RAM, ni para
  leerla, para no molestar a sus antitrampas.
- **Conectores vacíos:** la placa no sabe si hay algo enchufado en cada conector. Los que no uses se pueden ocultar, y
  recuperar en **Ajustes › Luces**.
- **Tiras direccionables (JARGB):** pon en **Número de LED** los que tenga la tira.
- **Nombres:** escribe el que quieras en **Nombre** y se guarda solo. Con Esc vuelve el que había, y si lo dejas vacío, el de
  serie.
- **Otros programas de luces:** ciérralos antes. Si los dos cambian la misma luz, gana el último. Si uno se ha quedado con el
  control de la placa, sus luces salen como **Controlada por otro programa**: cámbialas o pulsa **Apagar todo** y LightKilla lo
  recupera. Las que no cambies pueden quedarse apagadas o seguir saliendo así. Y si con uno has apagado todas las luces, puede
  que no lo haya guardado y vuelvan al encender el PC: para guardarlo, pulsa **Encender todo** y después **Apagar todo**.

### Si algo falla

| Qué pasa | Qué hacer |
|---|---|
| No aparece un componente | Mira en **Ajustes › Luces** si dice por qué, y si está en la [tabla de compatibles](#componentes-compatibles). Si está, cierra otros programas de luces y pulsa F5 |
| «El aparato no responde» | Cierra otros programas de luces y vuelve a intentarlo. Si sigue igual, reinicia el PC |
| Una luz dice «Sin guardar» | El último cambio falló y no se sabe si se ha guardado. Elígela y pulsa **Volver a aplicar** |
| La tarjeta de la RAM dice «Falta PawnIO» | [Instálalo](#para-las-luces-de-la-ram-pawnio) y vuelve a la ventana: lo comprueba sola |
| La tarjeta de la RAM dice «Sin leer» | No se ha podido leer, por ejemplo porque hay un juego abierto. Ciérralo y vuelve a la ventana: se lee sola. Si sigue igual, elígela y pulsa **Buscar luces**: si falla, te dirá por qué |
| «No se han podido guardar los ajustes» | El aviso dice qué archivo es. En el Explorador, botón derecho sobre él › **Propiedades**, y quita **Solo lectura**. Mientras no se pueda guardar, las luces de la RAM no se cambian |
| «Falta un servicio de LightKilla» o «está desactivado» | Instala encima la [última versión](https://github.com/mmgonzalez66/LightKilla/releases/latest). Si pregunta, elige **Añadir o reinstalar componentes** o **No desinstalar**, la que salga |
| No se actualiza | El motivo sale en **Ajustes › Actualizaciones**. Pulsa **Buscar actualizaciones**, que también la instala si las automáticas están encendidas, o **Instalar ahora**. Si no se arregla, instala encima la última versión, como en la fila anterior. Si sales a internet por un proxy puesto solo en tu usuario, LightKilla puede no verlo: instala tú cada versión |
| El instalador dice que LightKilla «se está actualizando sola» | No ha instalado nada. Espera unos minutos y vuelve a abrirlo |
| No se desinstala porque «todavía está trabajando» | Puede que se esté actualizando. Espera unos minutos y vuelve a intentarlo. Si sigue igual, reinicia antes el PC. Hasta que se desinstale no puede cambiar las luces de la RAM ni actualizarse sola: si prefieres quedártela, vuelve a instalarla |

## Actualizaciones

LightKilla mira si hay una versión nueva cada cinco minutos, al conectarse a internet y al abrirla, y la instala en segundo
plano. Con el PC encendido suele llegar pocos minutos después de publicarse. No hace falta abrirla ni dar permiso.

- Si la tienes abierta, se reinicia sola cuando es la ventana que estás usando, llevas tres segundos sin tocar nada y no hay
  cambios sin aplicar, nada a medias ni avisos sin cerrar. Si tocas algo mientras avisa, espera otra vez.
- Al abrirla después te enseña una vez las **Novedades**. El historial está siempre en **Ajustes › Acerca de**.
- Si una actualización falla, sigue la versión que tenías y se vuelve a intentar: primero al cuarto de hora, después cada vez
  más espaciado y, pasados unos días, una vez por semana. En LightKilla, un aviso arriba te lleva al motivo y a **Instalar ahora**, que lo intenta siempre. En algún caso raro,
  como un corte de luz o apagar el PC justo al copiarla, puede que tengas que reinstalar LightKilla.

**Para apagarlas**, quita **Actualizar automáticamente** en **Ajustes › Actualizaciones**. LightKilla seguirá mirando si hay
una versión nueva, pero solo te avisará: se instala cuando tú pulses **Instalar ahora**. Con las automáticas encendidas,
**Buscar actualizaciones** instala lo que encuentre, también si hace poco falló; con ellas apagadas, solo te lo dice.

## Qué deja en tu PC

Para cambiar las luces de la RAM y para instalar una versión nueva hacen falta permisos que una aplicación normal no tiene.
Para no pedírtelos cada vez, el instalador deja preparadas tres cosas:

| Qué | Para qué sirve | Cuándo se abre |
|---|---|---|
| Servicio «LightKilla: luces de la RAM» | Lee y cambia las luces de la RAM | Cuando LightKilla las lee o las cambia |
| Servicio «LightKilla: actualizaciones» | Busca e instala las versiones nuevas | Cuando lo llama la tarea, cada vez que abres la app y cuando lo pides en **Ajustes › Actualizaciones** |
| Tarea «LightKilla - actualizaciones» | Llama al servicio anterior | Cada cinco minutos, al conectarse a una red y al reiniciar Windows, si hay internet. Si no hay nada nuevo, dura menos de un segundo |

Un servicio es un programa que abre el propio Windows, sin ventana. Una tarea programada es un aviso para que Windows haga
algo a su hora. Estos servicios **no se quedan funcionando**: hacen lo que se les pide y se cierran.

Puedes verlos en las aplicaciones **Servicios** y **Programador de tareas** de Windows. Se quitan al
[desinstalar](#desinstalar).

### A qué se conecta

LightKilla no tiene telemetría propia: no envía ningún dato de tu PC ni de cómo la usas. Su servicio de actualizaciones solo
se conecta a GitHub, que es donde se publica:

- **Para mirar si hay una versión nueva:** cada cinco minutos con el PC encendido, al conectarse a una red, al reiniciar
  Windows, al abrir la app y cuando pulsas **Buscar actualizaciones**. Normalmente es una sola pregunta de unos 10 KB.
- **Para descargarla:** solo si hay una y se va a instalar.

GitHub ve lo que en cualquier descarga: tu dirección de internet (IP) y qué versión de LightKilla pregunta.

Aparte, mientras la ventana está abierta, WebView2, la pieza que la dibuja, se conecta por su cuenta con Microsoft: descarga
listas de seguridad y otras piezas suyas, y
[envía datos de diagnóstico](https://learn.microsoft.com/es-es/microsoft-edge/webview2/concepts/data-privacy). Los opcionales
se apagan en **Configuración › Privacidad y seguridad › Comentarios y diagnósticos**; los obligatorios, no.

### La contrapartida

Para que Windows no pregunte cada vez, esos servicios hacen caso a cualquier programa que abras tú, no solo a LightKilla. Un
programa malintencionado podría cambiar las luces de la RAM o no dejar que LightKilla las cambie mientras tanto, adelantar o
frenar una actualización, y apagar o encender las automáticas. Nada más, por tres motivos:

- Solo entienden una lista cerrada de órdenes. Nunca les llega una dirección, una carpeta ni un programa que abrir.
- Solo instalan lo que lleva la firma de LightKilla, y solo si es más nuevo que lo que tienes.
- Sus archivos están en Archivos de programa, donde solo puede escribir un administrador.

### Dónde guarda las cosas

| Qué | Dónde |
|---|---|
| Efectos y colores | En la memoria de cada componente |
| Nombres, luces ocultas y lo último que se supo de la RAM | `%APPDATA%\LightKilla\settings.json` |
| Copia de la memoria de la placa, hecha antes del primer cambio | `%APPDATA%\LightKilla\copias` |
| Tema y estilo de la ventana | `%LOCALAPPDATA%\net.apfutura.lightkilla` |
| Lo último que hicieron los servicios | `C:\Program Files\LightKilla`: `ram-estado.json` y `actualizaciones` |
| Si las actualizaciones automáticas están encendidas | Registro de Windows, `HKLM\Software\mmgonzalez66\LightKilla` |

Las direcciones que empiezan por `%` se pegan en la barra de arriba del Explorador de archivos. El Registro no hace falta
tocarlo: eso se cambia en la app. La copia de la placa es una precaución: no hay un botón para restaurarla.

### Desinstalar

En **Configuración › Aplicaciones › Aplicaciones instaladas**. Se van el programa, los dos servicios y la tarea; las luces se
quedan como estén. Los ajustes, el tema y las copias de la placa solo se borran si marcas **Eliminar los datos de
aplicación**.

PawnIO va aparte, porque pueden usarlo otros programas: si ya no lo necesitas, desinstálalo desde la misma lista.

## Desarrollar

Hace falta Windows 11 de 64 bits, [Rust](https://rustup.rs), las Build Tools de Visual Studio con C++ y Node.js 22.12 o
posterior.

```sh
npx -y pnpm@10 install
npx -y pnpm@10 tauri dev    # la app completa: escribe en los aparatos de verdad
npx -y pnpm@10 dev          # solo la interfaz, con aparatos simulados, en http://localhost:1420
```

Con `tauri dev` no funcionan la RAM ni las actualizaciones, porque dependen de los servicios que registra el instalador. Para
probarlas, [créalo](#crear-el-instalador) e instala LightKilla. Y desinstálala antes de volver a `tauri dev`: usaría esos
servicios sin ver el resultado, así que cambiaría la RAM de verdad y dejaría la luz «Sin guardar».

Para ver qué se detecta en un PC, sin cambiar nada: `cargo run -p lightkilla-core --example detectar`. De la RAM solo dice si
la placa es AMD: los módulos los busca la app instalada, con PawnIO.

Comprobaciones antes de un commit. GitHub las repite con cada cambio (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npx -y pnpm@10 build
npx -y pnpm@10 test:ui
```

| Carpeta | Qué contiene |
|---|---|
| `crates/lightkilla-core` | Modelo de las luces, protocolo de la placa, detección, ajustes y cómo se habla con los servicios |
| `crates/lightkilla-ram` | Protocolo de la RAM |
| `crates/lightkilla-service` | Los dos servicios, su registro en Windows y la tarea programada |
| `src-tauri` | Ventana, motor e instalador |
| `src` | Interfaz (React) |
| `packaging` | Clave pública con la que se comprueba la firma de cada versión |
| `scripts` | Crear el instalador, reunir las licencias y comprobaciones |

### Crear el instalador

```sh
npx -y pnpm@10 install
npx -y pnpm@10 release
```

Comprueba que todo lleva la misma versión, compila los dos programas, mira que no lleven dentro la carpeta de tu usuario y
deja el instalador en `target/release/bundle/nsis`. La primera vez, Tauri descarga NSIS, la herramienta que lo crea.

También actualiza `LICENSES/DEPENDENCIAS.txt`, con las licencias de las bibliotecas que van dentro. Si cambias alguna
biblioteca, guarda ese archivo en el mismo commit; para crearlo sin compilar los programas: `node scripts/licenses.mjs`. Lo
demás que va dentro, como NSIS o los iconos, se apunta a mano en `THIRD-PARTY.md`.

### Publicar una versión

Se publica subiendo una etiqueta de Git, y GitHub hace el resto (`.github/workflows/release.yml`): pasa todas las pruebas;
crea el instalador; lo instala, lo actualiza y lo desinstala en una máquina suya; en otra, lo pone encima de la última versión
publicada, como en los PC que ya tienen LightKilla; lo firma y lo publica. Si algo de eso falla, no se publica nada. Los PC con
LightKilla encuentran la versión nueva solos, en unos minutos.

Después de publicar, GitHub instala la versión anterior y comprueba que descarga e instala sola la nueva. Si ese último trabajo
sale en rojo, la nueva ya está publicada, pero puede que no llegue sola a quien tiene la anterior: hay que arreglarlo con otra versión y,
mientras tanto, reinstalar a mano. Con la primera no hay nada que probar, porque no hay anterior.

**Una sola vez, en GitHub.** El repositorio tiene que ser público, para que las apps puedan descargar. El de
[Display00](https://github.com/mmgonzalez66/Display00), también: las pruebas lo descargan para comparar el aspecto. En
**Settings**:

1. En **Environments › New environment**, crea uno llamado `publicar`
   ([guía de GitHub](https://docs.github.com/es/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)).
2. En su apartado **Deployment branches**, elige **Selected branches and tags** y añade una regla de tipo **Tag** con `v*`.
3. En **Environment secrets**, añade `MINISIGN_SECRET_KEY` con todo el contenido del archivo de la clave secreta, que no puede
   llevar contraseña. Ponla **solo ahí**: entre los secretos del repositorio podría usarla cualquier otro flujo de GitHub.
4. Recomendado: marca **Required reviewers**, añádete y pulsa **Save protection rules**. Ninguna versión saldrá sin que la
   apruebes. Si solo estás tú, deja **Prevent self-review** sin marcar.
5. Recomendado: de vuelta en **Settings**, en el apartado **Releases**, marca **Enable release immutability**. Así nadie puede
   cambiar los archivos de una versión ya publicada.

La clave secreta es la pareja de `packaging/minisign.pub`, que va dentro de cada LightKilla instalada. Guarda una copia en un
sitio seguro: si se pierde, ninguna podrá volver a actualizarse sola.

**Cada versión:**

1. Cambia el número en `Cargo.toml`, `package.json` y `src-tauri/tauri.conf.json`, y ejecuta `cargo update --workspace` para
   que llegue a `Cargo.lock`.
2. Cuenta los cambios en una entrada nueva de `CHANGELOG.md`: es lo que sale en GitHub y en **Novedades**.
3. Comprueba con `node scripts/check-version.mjs` que todo lleva el mismo número. Súbelo y espera a que **Comprobar** salga en
   verde en la pestaña **Actions**.
4. Sube la etiqueta, siempre con un número mayor que el último publicado:

   ```sh
   git tag v0.3.0
   git push origin v0.3.0
   ```

5. Si has puesto la aprobación, abre **Publicar** en la pestaña **Actions**, pulsa **Review deployments**, marca `publicar` y
   pulsa **Approve and deploy**. Tienes cinco días. Pasado ese plazo, empieza de nuevo con **Re-run all jobs**, que se puede
   usar hasta 30 días después de la primera ejecución.

Las versiones de Rust, de Node y de pnpm con las que se publica están al principio de `.github/workflows/ci.yml`.

### Añadir una familia de aparatos USB

1. Crea su archivo en `crates/lightkilla-core/src`, decláralo en `lib.rs` y pon en él un tipo que cumpla el trait `Driver`
   (`model.rs`). `msi.rs` sirve de modelo:
   - `read` lee las luces.
   - `apply` escribe, guarda y devuelve lo releído. Nada se da por guardado sin releerlo.
   - `resend` recibe las luces cuyo último cambio falló: el siguiente `apply` tiene que enviarlas aunque ya se vean como se
     pide.
   - `may_have_written` dice si el último `apply` ha podido escribir algo, aunque haya fallado.
   - `backup` da una copia de la memoria del aparato. Es obligatoria: se guarda antes del primer cambio y, sin ella, no se
     escribe.
2. Antes de escribir, comprueba que el aparato es el esperado. Si no lo es, responde `LightError::WrongDevice`.
3. Haz que se encuentre, en `detect.rs`: `candidates` elige por marca, producto y página de uso, y `scan` da su identificador
   (`familia:número de serie`), su tipo, su nombre y su controlador. `open_first` se queda con el primero que se abre, porque
   un PC solo tiene una placa base: si de tu familia puede haber varios aparatos, ábrelos todos.
4. Si no es una placa base, añade su tipo a `Kind`, en `detect.rs` y en `src/lib/types.ts`. El compilador señala lo que falte.
5. Escribe sus pruebas en `crates/lightkilla-core/tests` con un aparato simulado (`HidPort`), y pruébala después con uno de
   verdad.

La RAM va aparte, en `crates/lightkilla-ram`, porque solo el servicio tiene los permisos que necesita.

## Documentación

[Diseño](docs/superpowers/specs/2026-12-21-lightkilla-desde-cero-design.md), con los protocolos y las decisiones · Planes de
trabajo de la [0.1.0](docs/superpowers/plans/2026-12-21-lightkilla-desde-cero.md) y de la
[0.2.0](docs/superpowers/plans/2026-12-22-lightkilla-0.2.0.md)

## Licencia

[MIT](LICENSE) © 2026 [mmgonzalez66](https://github.com/mmgonzalez66). La interfaz viene de
[Display00](https://github.com/mmgonzalez66/Display00), del mismo autor. Lo que LightKilla incluye de terceros está en
[THIRD-PARTY.md](THIRD-PARTY.md), y los textos de sus licencias, en [LICENSES](LICENSES). El instalador copia todo eso
junto a la app.
