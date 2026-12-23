# LightKilla · diseño

Fecha: 2026-12-21, ampliado el 2026-12-22 para la 0.2.0. Sustituye al diseño anterior (rama `primera-version`). Decisiones delegadas
por el usuario: «no me preguntes cosas. Elije lo que creas que pueda funcionar mejor y ya cuando tengas el producto finalizado lo chequeo yo».

Marcas: **[usuario]** lo pidió; **[propuesta]** decisión mía, corregible; **[comprobado]** visto en este PC;
**[sin comprobar]** hay que verlo con el aparato delante.

## Qué es

Una aplicación de Windows 11, en Rust, para personalizar las luces (RGB) del PC en el que se ejecute.

**[usuario]**
1. «Poder configurar las luces de la torre del pc y componentes.»
2. «Que dicha configuración de luces se guarde en la "memoria" de dichos componentes, tiene que seguir activo este cambio aunque
   no esté iniciada la aplicacion, es decir, desde el mismo momento que inicias el pc.»
3. «Que te autodetecte los componentes que tienen disponibles rgb o leds para modificar.»
4. «Super super super ligera […] y que además sea super fluída.»
5. «En cuanto a frontend, usa literalmente lo mismo que se usa en la otra aplicación mia "Display00".»
6. «No quiero que la aplicación dependa de ninguna otra, quiero que sea una aplicación de 0.»

Tras probar la 0.1.0 (2026-12-22):

7. «Cada vez que aplicas cambios te pide permisos de administrador.» No debe pedirlos.
8. «Quitar opciones de leds de teclados u otros componentes que no sean hardware del pc como tal (ram, ventiladores, gráficas, etc.).»
9. «Al igual que en display00, quiero que la aplicación se actualice para toda la gente que lo tiene descargado automáticamente, en segundo
   plano y sin que necesiten abrir la aplicación siquiera, y […] que haya una opción en ajustes para poder seleccionar las
   "actualizaciones automáticas".»
10. «Por defecto que el tema que esté seleccionado sea anime>sistema.»
11. «Al igual que en Display00, que salga un log de las actualizaciones.»

## Lo que significa cada punto

- **Configurar:** efecto, color, brillo y velocidad por luz, más apagar y encender. Un botón apaga todo de una vez.
- **Guardar en el componente:** cada cambio se escribe en la memoria del aparato. No hay icono de bandeja, ni arranque con Windows,
  ni ajuste que reponer al iniciar sesión. Un componente que no pueda guardar no se ofrece.
- **Autodetectar:** la app pregunta a cada aparato y solo enseña los que responden al protocolo esperado. Conectar o desconectar
  uno actualiza la ventana sola, por aviso de Windows y sin sondeo. La RAM se lee sola al abrir, sin detener a los demás.
- **Solo hardware del PC:** nada de teclados, ratones ni otros periféricos.
- **Ligera:** ningún proceso en reposo y sin telemetría propia. La app no usa la red: solo la usa el servicio de actualizaciones, con GitHub,
  menos de un segundo cada cinco minutos. Instalador de menos de 10 MB.
  WebView2 sí se conecta por su cuenta con Microsoft mientras la ventana está abierta: descarga piezas suyas, entre ellas listas de seguridad
  **[comprobado]**, y envía datos de diagnóstico, los opcionales según el ajuste de Windows. Se cuenta en el README y no se limita: Microsoft
  desaconseja las banderas del navegador en programas publicados. SmartScreen va desactivado dentro de la ventana (lo hace `wry`).
- **Sin permisos de administrador:** los pide una sola vez Windows, al instalar. Después, ni al aplicar ni al actualizar.
- **Desde cero y sin depender de otra app:** ni OpenRGB, ni MSI Center, ni ningún otro programa de luces, ni incluidos ni como
  requisito. Los protocolos se programan aquí a partir de sus datos (números de registro y posiciones), sin copiar código ajeno.

**Límite que no se puede quitar:** Windows no deja a ningún programa normal hablar con el bus de la RAM; hace falta un controlador
firmado por Microsoft. Se usa PawnIO **[comprobado: 2.2.0 instalado]**. Solo afecta a la RAM: sin él, todo lo demás funciona.

## Componentes admitidos

| Familia | Se reconoce por | Comprobable aquí |
|---|---|---|
| Placas MSI Mystic Light de 185 bytes | USB `0DB0:0076`, página `0001`, serie con modelo ≥ `7D03` | Sí: PRO B650M-P (`7E27`) |
| RAM DDR5 con controlador ENE `AUDA0-E6K5-0101`, en placas AMD | direcciones `0x70`–`0x77` del bus, firma y versión | Sí: 2 módulos |

Los ventiladores, las tiras y las luces de la torre van por los conectores de la placa: se configuran ahí y se les puede cambiar el nombre.

Añadir una familia es añadir un archivo que cumpla el trait `Driver`. **[propuesta]** No se incluyen familias que no se puedan probar:
escribir a ciegas en la memoria de un aparato ajeno puede estropearlo. El README lo dice así. Por eso no hay tarjetas gráficas: la de este PC,
muy probablemente una MSI RTX 4060 Ventus 2X, no tiene luces según TweakTown y Tom's Hardware.

## Lo que no puede pasar

- Dañar un aparato: identidad comprobada antes de escribir, solo valores de estas tablas, nunca escribir si ya está como se pide y consta guardado así.
- Escribir en el bus de la RAM fuera de `0x70`–`0x77`: ahí también viven la identificación y la alimentación de los módulos.
- Decir que algo está guardado sin haberlo releído del aparato.
- Molestar a los antitrampas: con VALORANT, League of Legends, Teamfight Tactics, 2XKO, CS2 o FACEIT abiertos no se toca la RAM.
- Aceptar datos de fuera en los servicios más allá de su lista cerrada de argumentos.
- Instalar algo que no lleve la firma de LightKilla, o una versión igual o más vieja que la instalada.
- Quedarse sin app: si una actualización falla a medias, sigue la versión anterior. En algún caso raro, como un corte de luz o apagar el PC justo al
  copiarla, puede que haya que reinstalar LightKilla: mientras se escribe el programa del servicio (menos de un segundo) o en los segundos siguientes a
  instalar, antes de que Windows lo lleve todo al disco.
- Dejar en el PC servicios o tareas después de desinstalar.

## Modelo

- **Luz (`Light`):** lo que se configura por separado (un conector, un módulo).
- **Aspecto (`Look`):** `effect` (identificador), `color` (`#rrggbb`), `brightness` 1–100, `speed` 0–100, `length` (número de LED; 0 si no
  aplica). Apagada es `effect: "off"`.
- **Efecto (`Effect`):** `id`, `name` en español y qué admite: `color`, `brightness`, `speed`.
- El color va siempre a plena intensidad (su componente mayor vale 255; el negro pasa a blanco): la intensidad la pone el brillo.
- Los porcentajes se ajustan a los pasos del aparato (`brightnessStep`, `speedStep`), así lo releído es igual a lo pedido.
- Un efecto desconocido que ya tuviera el aparato se muestra como «Efecto n.º N» y se puede conservar. Si es el modo directo de la placa
  se llama «Controlada por otro programa», y un módulo de RAM en «Fijo» con LED de distinto color, «Varios colores». Una vez quitado no se puede
  volver a poner: ese cambio se descarta, se dice qué luz es y las demás siguen.
- **Comprobar lo escrito:** se compara solo lo que cuenta. Apagada: que esté apagada. Encendida: el efecto y los valores que ese efecto admite, más el
  número de LED si la luz lo tiene y el efecto admite brillo. Una luz apagada se lee con brillo 100 si el aparato tiene un 0.
- Cada luz recuerda su último aspecto encendido (`lastOn`), para que «Encender» lo recupere. De serie: fijo, blanco, 100 %. Uno de otro
  programa no sustituye a uno que LightKilla sabe poner.

## Protocolos

### Placa MSI (USB, sin administrador)

- Informe de característica `0x52`, exactamente 185 bytes **[comprobado]**. El byte 184 ordena guardar: se envía a 1, se lee a 0.
- Modelo = 4 primeras cifras hexadecimales del número de serie. Menor que `7D03` → no admitida.
- Los cuatro conectores de la tabla son los de `7E12`, `7E16`, `7E24`, `7E26`, `7E27` y `7E30`, según la tabla pública de OpenRGB; **[comprobado]** solo en
  `7E27`. Otros modelos admitidos pueden tener otros: `7E25` lleva un JRGB y tres JARGB. Se enseñan los mismos cuatro, con un aviso en Ajustes › Luces, y
  no se dice «todo apagado». El tercer JARGB no se escribe sin una placa delante.
- Escribir: leer; cambiar solo las zonas pedidas; enviar lo leído y después lo nuevo (los dos con el byte 184 a 1); esperar 100 ms y
  releer hasta 5 veces.

| Zona | Clave | Bytes | Tipo |
|---|---|---|---|
| JRGB1 | `jrgb1` | 1–10 | 12 V |
| JRGB2 | `jrgb2` | 134–143 | 12 V |
| JARGB 1 | `jargb1` | 31–41 | 5 V direccionable |
| JARGB 2 | `jargb2` | 42–52 | 5 V direccionable |
| Común | — | 74–83 | acompaña a las JRGB |

Dentro de una zona: `[0]` modo; `[1..4]` color RGB; `[4]` velocidad (bits 0–1, de 0 a 2) y brillo (bits 2–6, de 0 a 10); `[5..8]` segundo
color, igual al primero; `[8]` marcas: bit 7 = color propio; `[9]` 0; `[10]`, solo JARGB, número de LED: hasta 200 en JARGB 1 y 240 en JARGB 2, o los que
ya tuviera si son más.

- **Apagada:** `01 00 00 00 20 00 00 00 00 00` y `78` en las JARGB **[comprobado: aguanta un apagado completo]**. Se reconoce por modo 1 y
  color negro, o brillo 0 en cualquier modo distinto de 0. El chip reescribe otros bytes al arrancar **[comprobado: el 142]**.
- **Efecto de fábrica (modo 0):** `00 ff 00 00 2a ff 00 00 80 00` y `64` en las JARGB **[comprobado: es como estaba]**.
- Demás efectos: modo, color, `brillo/10 << 2 | velocidad/50`, segundo color, marcas = `(anterior & 0x7f) | (0x80 si el efecto usa color)`, 0, LED.
- **Zona común:** si se cambia una JRGB, toma modo y colores de la primera JRGB encendida que no esté en modo directo, o los de apagada si no hay ninguna. En su byte 4 se
  quita el bit 7; marcas = `(anterior | 0x01) & 0xCF`; byte 9 a 0. Con «fábrica»: `1a ff 00 00 28 00 ff 00 81 00`. **[sin comprobar]**
- **Modo directo:** `25` en el byte 74 significa que otro programa maneja las luces LED a LED, y las zonas no dicen cómo se ven. Al cambiar cualquier luz,
  la zona común vuelve al modo normal en los dos envíos, porque los dos se guardan. Las zonas que no se cambian quedan como dicen sus bytes: normalmente
  apagadas, y una con `25` en su propio byte de modo lo conserva y sigue saliendo como «Controlada por otro programa» hasta que se cambie.
  **[sin comprobar en la placa]**
- **Lo leído no demuestra que esté guardado:** la app apunta por luz el último cambio verificado (`boardSaved`), mientras las lecturas coincidan con él. Si
  se pide un aspecto que ya se ve pero no consta, se envía igualmente. La interfaz no enseña que no consta: con todas las luces visibles apagadas ofrece
  «Encender todo», y para guardar el apagado hay que encender y apagar.

| Modo | id | Nombre | Color | Vel. | JRGB |
|---|---|---|---|---|---|
| 1 | `static` | Fijo | sí | no | sí |
| 2 | `breathing` | Respiración | sí | sí | sí |
| 3 | `flashing` | Parpadeo | sí | sí | sí |
| 4 | `double-flashing` | Parpadeo doble | sí | sí | sí |
| 5 | `lightning` | Relámpago | sí | sí | sí |
| 0 | `factory` | Efecto de fábrica | no | no | sí |
| 7 | `meteor` | Meteoro | sí | sí | no |
| 15 | `color-ring` | Anillo de color | no | sí | no |
| 16 | `planetary` | Planetario | no | sí | no |
| 17 | `double-meteor` | Meteoro doble | no | sí | no |
| 18 | `energy` | Energía | no | sí | no |
| 19 | `blink` | Destello | sí | sí | no |
| 20 | `clock` | Reloj | no | sí | no |
| 21 | `color-pulse` | Pulso de color | sí | sí | no |
| 22 | `color-shift` | Cambio de color | no | sí | no |
| 23 | `color-wave` | Onda de color | sí | sí | no |
| 24 | `marquee` | Marquesina | sí | sí | no |
| 26 | `rainbow-wave` | Onda arcoíris | no | sí | no |
| 27 | `visor` | Visera | sí | sí | no |
| 36 | `stack` | Apilado | sí | sí | no |
| 38 | `fire` | Fuego | no | sí | no |

Todos admiten brillo salvo `factory`. Pasos: brillo 10, velocidad 50.

### RAM ENE (a través de su servicio)

- Solo en placas AMD: hay un aparato PCI `VEN_1022&DEV_790B` presente (se mira sin permisos).
- `C:\Program Files\PawnIO\PawnIOLib.dll` por ruta completa y módulo oficial `SmbusPIIX4.bin` de PawnIO.Modules 0.2.12, SHA-256
  `91f9b4b1c39e3d399ce48477a89d8f6bd3e58a2241064a4daec3a1513dff56e5` **[comprobado]**, incluido en el programa.
- Todo el trabajo con el cerrojo compartido `Global\Access_SMBUS.HTP.Method` tomado (espera máxima 5 s): FanControl usa el mismo bus. Se crea
  abierto a todos, `D:(A;;GA;;;WD)`, como hace LibreHardwareMonitor: con los permisos de serie de un servicio, FanControl no podría usarlo.
- Elegir registro: palabra en `0x00` con los bytes del registro invertidos. Escribir dato: byte en `0x01`. Leer: byte en `0x81`.

| Registro | Uso |
|---|---|
| `0x1000`–`0x100F` | versión: `AUDA0-E6K5-0101` |
| `0x1C02` | número de LED: 1–10 |
| `0x8020` | modo directo: siempre se pone a 0 |
| `0x8021`, `0x8022`, `0x8023` | modo; velocidad (0 rápida – 4 lenta); dirección (0) |
| `0x8160` + 3·n | color del LED n, en orden rojo, azul, verde |
| `0x80A0` | `0x01` aplicar, `0xAA` guardar |
| `0x80F8`, `0x80F9` | ranura y dirección nueva (desplazada un bit a la izquierda) |

- Tras un apagado completo los módulos pueden responder en la dirección común `0x77`: se reparten por ranura (0–7) en la siguiente
  dirección libre de `0x70`–`0x76`, sin retroceder. En cada ranura, antes de escribir, se vuelve a comprobar la identidad de `0x77`.
- Identidad: `0xA0`–`0xAF` devuelven 0 a 15 y los 15 primeros registros de la versión coinciden (el 16.º no se mira: su valor no está comprobado).
- Efectos: 0 `off`; 1 `static` Fijo (color, sin velocidad); 2 `breathing` Respiración (color); 3 `flashing` Parpadeo (color); 4 `spectrum` Ciclo de color;
  5 `rainbow` Arcoíris; 7 `chase-fade` Persecución suave (color); 9 `chase` Persecución (color); 13 `flicker` Titileo.
- No tiene brillo propio: en los efectos con color se multiplica el color; en los demás no se ofrece. Pasos: brillo 10, velocidad 25.
- **Guardar siempre:** si un módulo pedido ya tiene esos valores, no se reescriben, pero se manda igualmente `0x01` y `0xAA`, por si un intento anterior
  falló justo al aplicar o al guardar. Para no repetirlo sin motivo, la app no pide los módulos que ha leído o
  cambiado desde que se abrió y que recuerda guardados así.
- Al leer, color y brillo se deducen de los bytes del primer LED; en «Fijo» se miran todos y, si no son iguales, el efecto es «Varios colores». Al escribir se comparan los bytes y se devuelve el aspecto pedido, porque con poco brillo
  el redondeo cambiaría el tono deducido.

La app lee la RAM sola al abrirse, en segundo plano, y con «Volver a leer los componentes» (también F5 o Ctrl+R). Nunca con un juego antitrampas
abierto: la lectura automática se calla y la que pide el usuario lo explica. Mientras no haya terminado una lectura se enseña lo último que se leyó o
cambió, con esa nota; el motor dice en `ramReading` si hay una en marcha. Una lectura no impide cambiar otras luces, ni cerrar la ventana, ni
reiniciarse tras una actualización, y si mientras tanto se cambia la RAM, lo leído se descarta y se repite. Si no
pudo leerla por faltar PawnIO o por un juego, lo hace una vez al volver a la ventana cuando ya se puede. Si lo que contesta no es un módulo conocido, la
lista queda vacía; los módulos ya conocidos solo se olvidan si la lectura la pide el usuario.

Si un cambio falla a medias, el módulo queda marcado como dudoso: se sigue enseñando, un aviso pide volver a aplicarlo y el siguiente cambio se le
manda aunque parezca igual. Leer no quita la duda, porque lo leído puede estar solo en la memoria temporal: un módulo cuenta como guardado cuando lo
confirma un cambio verificado y mientras las lecturas posteriores coincidan con él.

## Servicios de Windows

Un servicio es un programa que Windows abre por su cuenta con los permisos del sistema. Los de LightKilla son **a petición**: se abren cuando hacen falta,
hacen una cosa y se cierran. La app nunca se eleva. Los dos son el mismo `lightkilla-servicio.exe`:

| Servicio | Línea de órdenes | Órdenes que acepta al iniciarlo |
|---|---|---|
| `LightKillaRam` · «LightKilla: luces de la RAM» | `ram` | `leer <n>` · `poner <n> <módulo>=<efecto>,<rrggbb>,<brillo>,<velocidad>…` |
| `LightKillaActualizar` · «LightKilla: actualizaciones» | `actualizar` | `buscar` · `instalar` · `automaticas si` · `automaticas no` · `programada` |

- `<n>` son 16 cifras hexadecimales y `<módulo>` va de `70` a `77`. Cualquier otra cosa se rechaza entera. Nunca reciben rutas, direcciones ni versiones.
- Cuenta LocalSystem, inicio manual. Son dos para que actualizar no deje la RAM esperando.
- Cada petición tiene un límite: 45 s la RAM y 19 min las actualizaciones. Si algo se queda parado, el servicio se cierra solo y Windows lo da por caído.
  La app tampoco espera más que el suyo (60 s la RAM, 90 s buscar una versión, 20 min instalarla y 30 s el interruptor), aunque Windows retenga el inicio.
- Permisos: `D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)`. Son los de serie de
  Windows más uno: quien ha iniciado sesión en el PC puede iniciarlos. No puede cambiarlos, pararlos ni borrarlos.
- La tarea programada: `D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)(A;;FR;;;OW)`. Control total para el sistema y los administradores, y lectura para los
  usuarios. No hereda permisos. Al instalar siempre se quita la que haya y se crea otra: si
  solo se cambiara, Windows dejaría los permisos de quien la creó antes con ese nombre **[comprobado en GitHub]**. Si falla insiste
  hasta 30 s y, si Windows no admite el aviso de la red, la crea sin él.
- **Contrapartida:** cualquier programa del usuario puede cambiar las luces de la RAM, tener ocupado su servicio para que LightKilla no las
  cambie mientras tanto, adelantar o frenar una actualización firmada, y apagar o encender las automáticas. Nada más.
- Código de salida: 0 hecho (la RAM sale con 0 siempre que hay informe, aunque lo que cuente sea un fallo); 1 no se ha podido, con el motivo en el resultado
  si se ha podido escribir; 2 órdenes que no valen; 3 fuera de Archivos de programa. Con 2 y 3 no se hace nada. La app solo manda órdenes que valen, así
  que para ella un 2 es la respuesta a otro programa: «no se sabe». Tampoco se sabe si Windows dice que el servicio no ha contestado a tiempo (1053).
  `programada` acaba con 0 aunque no haya podido mirar, con el motivo en `estado.json`: si no, Windows apuntaría un error en su registro cada cinco minutos.
- Resultado de la RAM: `ram-estado.json`, junto al programa (solo un administrador puede modificarlo), con `<n>` para saber que es de esa petición.
- El instalador ejecuta `lightkilla-servicio.exe registrar` y el desinstalador, `retirar`. `registrar` se puede repetir: cambia lo que ya existe sin borrarlo,
  porque al actualizar el propio servicio está en marcha. Dice de qué versión es: si no es la del instalador, el servicio nuevo no se ha copiado y se
  vuelve atrás.

## Actualizaciones

- **Cuándo:** una tarea programada, «LightKilla - actualizaciones» (Windows no admite dos puntos en ese nombre), inicia el servicio
  con `programada` cada cinco minutos, con hasta uno de margen al azar; 30 segundos después de conectarse a una red (evento 10000 de
  `Microsoft-Windows-NetworkProfile/Operational`), porque con el Inicio rápido encender el PC no cuenta como arrancar; y dos minutos después de cada
  arranque completo. Solo con red y también con batería. No despierta el PC, y no hace falta abrir la app ni iniciar sesión. La app pide lo mismo una vez
  cada vez que se abre, en silencio (`refresh_update`): que el servicio esté ocupado no se enseña como fallo; cualquier otro rechazo se ve en Ajustes.
- **Cuánto cuesta:** una sola petición `HEAD` a `releases/latest/download/SHA256SUMS`, sin seguir la redirección, que ya lleva la versión. Si es la conocida
  y no hay nada que instalar, acaba ahí. No va firmada: solo ahorra trabajo y nunca decide qué se instala. Si no se puede saber, se mira todo; con un 429
  o un 503 no se pregunta nada más hasta la pasada siguiente.
- **De dónde:** `https://github.com/mmgonzalez66/LightKilla/releases/latest/download/`. Primero `SHA256SUMS` y `SHA256SUMS.minisig`, los dos de la
  misma versión aunque se publique otra entre uno y otro; con la firma comprobada
  contra la clave pública que lleva el programa (`packaging/minisign.pub`), la versión y la huella salen de su única línea
  `LightKilla_<versión>_x64-setup.exe`. Un 404 en `SHA256SUMS` es un error y conserva lo que se sabía: ya hay versiones publicadas.
- **Red:** WinHTTP de Windows, solo `https`, con tope de tamaño (64 KiB los textos, 64 MiB el instalador) y de tiempo.
- **Dónde:** `C:\Program Files\LightKilla\actualizaciones\`, donde solo escribe un administrador. Es también la carpeta temporal del instalador. Se comprueba la
  huella del archivo ya guardado, se ejecuta con `/S /UPDATE` y se borra.
- **Enlaces ajenos:** en la actualización en silencio, el instalador no sigue los puntos de unión (carpetas que llevan a otra) creados por quien no es administrador.
- **A mano y sola, nunca a la vez:** cada uno coge primero un `.exe` en esa carpeta, que mientras tanto nadie puede borrar, y después mira si hay otro cogido.
  El instalador abierto a mano crea uno vacío: si el servicio está instalando, lo dice y para sin tocar nada. El servicio tiene cogido el que ha descargado:
  si hay una instalación a mano en marcha, no instala, lo dice y no cuenta como intento. Durante la descarga gana quien instala a mano, porque todavía no
  se ha tocado nada: el servicio ve después que su programa ha cambiado, borra lo descargado y acaba sin error. Si ya ha cambiado antes de descargar, tampoco descarga.
- **Con la app abierta:** Windows no deja sustituir un programa en uso, pero sí cambiarle el nombre **[comprobado con un instalador mínimo]**. El instalador
  aparta `lightkilla.exe` y `lightkilla-servicio.exe` como `….N.viejo`. Los borra el servicio cuando ya no se usan o, a mano, el propio instalador.
- **Si algo falla:** mientras copia, también a mano, el instalador deja en su sitio una copia del servicio de antes, así que siempre hay uno que funciona
  aunque se corte. El 0 del instalador no basta, porque NSIS se salta un archivo ocupado y sale con 0 **[comprobado]**: la app tiene que haberse copiado de
  nuevo y el servicio, haber cambiado. Si no, vuelven los de antes, reconocidos por su huella. El servicio nuevo no se deja con la app vieja, porque ya no
  vería nada que instalar, salvo que no quede otra app. Cuando vuelven los de antes, y salvo que el instalador haya parado él con un 2, el servicio devuelto
  se registra otra vez: la tarea podía haberse quedado sin crear.
- **Reintentos:** tras un fallo, la tarea espera 15 min, 1 h, 4 h, 12 h y tres veces 24 h; después, una semana cada vez. Cuentan también las descargas
  cortadas, no el no poder mirar. Una versión nueva empieza de cero. «Instalar ahora» no espera nunca, y «Buscar actualizaciones» tampoco si las
  automáticas están encendidas: tras mirar, la app pide `instalar`. Por eso `buscar` solo deja un error si no ha podido mirar. Si no se puede escribir
  `estado.json`, no se descarga nada.
- **`actualizaciones\estado.json`:** la última comprobación, la última versión publicada, el error, la versión instalada, que el servicio apunta en cada
  petición, y los intentos de instalar la última (`attempts`): cuántos van, cómo acabó el último y qué app tiene que volver si se cortó. `registrar` olvida
  la instalada, para que una versión anterior puesta encima a mano no se crea actualizada, y el error, que al reinstalar ya no cuenta. Los intentos no los
  olvida: hacen falta para arreglar un corte.
- **Reinicio, como en Display00:** la app vigila ese archivo por aviso de Windows. Vuelve a leerlo cuando se publica una versión más nueva, cuando se instala y
  cuando cambia el motivo por el que no se ha podido. Al ver una versión nueva instalada espera a que pasen 3 s sin pulsar, teclear ni mover la rueda,
  avisa y se reinicia sola a los 1,5 s. Si se toca algo durante el aviso, se cancela y se repite después. Si hay cambios sin aplicar, algo a medias, un
  aviso sin cerrar o un «Deshacer» a la vista, espera a que termine; si la ventana no está en primer plano, espera a que lo esté. Sigue el mismo
  camino que cerrar la ventana, así que no corta un cambio de luces, y anota la versión (`lightkilla.restartedFor`) para hacerlo una sola vez.
- **Interruptor:** «Actualizar automáticamente», encendido de serie. Lo guarda el servicio en `HKLM\Software\mmgonzalez66\LightKilla`, valor `AutoUpdate`. Apagado, la
  tarea solo mira si hay versión nueva y la app la enseña arriba. Encendido, la app solo la enseña ahí si la última petición dejó un error.
- La 0.1.0 no sabe actualizarse: la 0.2.0 se instala a mano una vez.
- **Publicar:** se sube una etiqueta `v*` a GitHub y `release.yml` hace el resto. Pasa todas las pruebas, crea el instalador, lo instala, lo actualiza y lo
  desinstala en una máquina de GitHub, lo pone en otra encima de la última versión publicada y firma ese mismo archivo. Lo sube como borrador, que las apps no ven, y solo lo publica si lo subido es igual, byte
  a byte, a lo firmado. Después, otro trabajo instala la versión anterior e inicia su tarea programada hasta que se pone sola la nueva: si falla, la nueva ya
  está publicada, pero hay que arreglarlo con otra. La clave secreta está en un entorno de GitHub llamado `publicar`, limitado a etiquetas `v*`, y en la
  copia que guarda el usuario.

## Interfaz

Copia literal de Display00 0.7.0 (commit `978a648`, licencia MIT): sus CSS idénticos byte a byte, sus 17 temas y sus 3 estilos, su ventana, barra,
pestañas, lienzo, panel, barra de cambios, avisos y Ajustes. Donde Display00 enseña una pantalla, LightKilla enseña una luz. Lo único nuevo
son los controles que Display00 no tiene (color y deslizadores) y el brillo de color de cada tarjeta, hechos con sus mismas variables. Los colores de
las luces (muestras y arcoíris) son datos, no parte del tema: van escritos tal cual. «Número de LED» solo se enseña si el efecto admite brillo.

El funcionamiento también es el suyo: se edita, aparece «Tienes cambios sin aplicar» y al aplicar se escribe y se guarda. Así arrastrar un
deslizador no gasta la memoria de los aparatos.
Una luz cuyo último cambio falló cuando ya podía haberse escrito algo sale «Sin guardar» y se puede volver a aplicar, aunque se vea como se pidió.
F5 y Ctrl+R releen los componentes en vez de recargar la página, y el menú del botón derecho del navegador solo sale en los campos de texto: recargar
perdería los cambios sin aplicar.

Un solo botón apaga o enciende todas las luces. Cuenta solo las visibles y mira cómo están de verdad; con alguna «Sin guardar» sigue siendo «Apagar
todo», para poder repetirlo. El segundo clic de un doble clic se ignora. Lo que se estaba editando vuelve con su «Deshacer» o, si la orden falla sin
cambiar nada, solo. Lo editado en una luz que desaparece se conserva en memoria y vuelve con ella; no cuenta como cambio pendiente para el reinicio,
porque una placa que no vuelve lo bloquearía toda la sesión.

**Lo que no es compatible se nombra** (`unsupported`): la placa, por lo que dice la BIOS, si ninguna interfaz es de una admitida, y la RAM si la placa no es
AMD o si no contesta ningún módulo conocido. Sale en el lienzo vacío, en la tarjeta de la RAM y en Ajustes › Luces, sin abrir ni preguntar nada a ningún
aparato más. Mientras haya algo así no se dice «todo apagado».

Los nombres se guardan tras 0,8 s sin escribir, con Intro o al salir del campo; si ese guardado automático falla, Intro o salir lo repiten. Un aviso con
botón dura 6 s y se alarga mientras tiene el foco o el ratón se mueve por él; quieto no lo retiene. Con un tema de contraste de Windows, `lightkilla.css`
repone con los colores del sistema las muestras, los interruptores, los deslizadores y lo elegido.

De serie, estilo Anime y tema Sistema; quien ya eligió otros los conserva. Abrir Ajustes cierra los avisos que hubiera, para que no lo tapen.

**Actualizaciones y novedades**, también copiadas de Display00: el apartado «Actualizaciones» de Ajustes (versión instalada, última versión, cuándo se
comprobó, el interruptor, «Buscar actualizaciones» e «Instalar ahora»), la píldora «Nueva versión vX disponible», que aquí sale también cuando fallan las
automáticas, y las «Novedades»: el registro de cambios de `CHANGELOG.md`, que sale solo una vez tras actualizarse y siempre desde «Acerca de».

## Tecnología

Tauri 2, Rust edición 2024, React 19, TypeScript 6, Vite 8, pnpm 10: lo mismo que Display00. La placa va directamente con Windows. Los servicios, con
`windows-service`; la tarea programada, con la interfaz COM de Windows (paquete `windows`); la firma, con `minisign-verify` y `sha2`.

```
crates/lightkilla-core/      modelo, placa, detección, ajustes, cliente de los servicios, estado de las actualizaciones
crates/lightkilla-ram/       el bus de la RAM (biblioteca)
crates/lightkilla-service/   lightkilla-servicio.exe: los dos servicios, su registro y la tarea programada
src-tauri/                   ventana y órdenes
src/                         interfaz
```

Ajustes en `%APPDATA%\LightKilla\settings.json`: nombres, luces ocultas, último aspecto encendido, luces sin guardar, lo guardado en la placa y estado de la RAM. Antes de la primera escritura
en una placa se guarda una copia de sus 185 bytes en `%APPDATA%\LightKilla\copias\`. Instalador NSIS para todo el equipo.

## Cuándo está terminada

1. Detecta sola la placa y la RAM de este PC, y no enseña el teclado.
2. Cada luz obedece por separado al color, el brillo, el efecto y el apagado, visto por el usuario.
3. Con la app cerrada y tras apagar el PC del todo, las luces siguen como se dejaron, sin destello.
4. No queda ningún proceso `lightkilla*` al cerrar.
5. Pruebas, `clippy` y `tsc` en verde; interfaz vista a 375 px y en escritorio sin errores en consola.
6. Después de instalar, Windows no vuelve a pedir permiso: ni al aplicar cambios en la RAM ni al actualizar.
7. Una versión nueva publicada se instala sola con la app cerrada y con la app abierta.
8. Al desinstalar desaparecen los dos servicios, la tarea y la carpeta del programa.

Los puntos 2, 3 y 6 necesitan al usuario delante: ningún agente escribe en sus aparatos ni instala nada en su PC. Los puntos 7 y 8 se prueban en máquinas
de GitHub, donde sí hay permiso de administrador. Antes de publicar: instalar, actualizar con la app abierta, ejecutando el instalador como lo haría el
servicio, y desinstalar sin que quede nada; y, en otra máquina, poner la nueva encima de la última publicada, comprobar que descarga qué hay publicado y
acepta su firma, y desinstalarla. De la publicada no se usa el actualizador: si estuviera roto, no dejaría publicar la versión que lo arregla. Después de publicar, el 7 de verdad: la versión anterior tiene que ponerse sola la nueva. La primera vez no hay
anterior, y se comprueba en el PC del usuario.
