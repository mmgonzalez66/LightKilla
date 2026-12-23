# Registro de cambios

Todos los cambios relevantes de LightKilla se documentan en este archivo.
El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/).

## [0.2.2] - 2026-12-23

### Novedades

- **Apagar y encender todo con el mismo botón.** Cuando todas las luces que ves están apagadas, «Apagar todo» pasa a ser «Encender todo» y cada una vuelve con su último efecto y color.
- **Las versiones nuevas llegan en minutos.** LightKilla mira si hay una cada cinco minutos, al conectarse a internet y al abrirla; antes, cada seis horas. Si no hay nada nuevo es una sola pregunta de unos 10 KB.
- **LightKilla dice qué ha visto aunque no sea compatible.** Si no conoce tu placa o tu RAM, las nombra. Y si tu placa es de un modelo con los conectores sin comprobar, lo avisa en Ajustes › Luces.

### Mejoras

- **«Buscar actualizaciones» también instala lo que encuentra** si las automáticas están encendidas, aunque esa versión ya hubiera fallado antes.
- **Si una actualización falla, se repite antes.** Primero al cuarto de hora y después cada vez más espaciado, hasta una vez por semana.
- **Con LightKilla abierta, los avisos salen en el momento**: que hay una versión nueva, si tienes apagadas las automáticas, o que no se ha podido instalar.
- **Ya no se reinicia mientras la usas.** Tras actualizarse espera a que lleves tres segundos sin tocar nada, y a que se vaya el botón «Deshacer» si está a la vista.
- **La RAM se busca sola también después de abrir la app.** Si faltaba PawnIO o había un juego abierto, se lee al volver a la ventana en cuanto se puede.
- **Antes de pedirte PawnIO, avisa de que solo sirve si tu RAM tiene luces.**
- **Con Teamfight Tactics (su cliente propio) o 2XKO abiertos tampoco se toca la RAM**, para no molestar a su antitrampas.
- **JARGB 2 admite hasta 240 LED.** Y si un conector ya tenía puestos más de los que LightKilla ofrece, no se recortan al cambiar el color.
- **El nombre de una luz se guarda solo** al dejar de escribir.
- **Los temas de contraste de Windows** muestran los colores, qué interruptores están encendidos y qué luz está elegida.
- **Los textos de color se leen mejor** en los temas claros.
- **Los avisos con «Deshacer» esperan** mientras mueves el ratón por ellos o tienen el foco del teclado, y se alcanzan con el teclado aunque haya un diálogo abierto.

### Correcciones

- **«Apagar todo» guarda también las luces de la placa que otro programa había apagado sin guardar.** Antes podían volver al encender el PC.
- **«Apagar todo» ya no da por apagada una RAM que solo recuerda de otra vez.** Si no la ha leído desde que se abrió, se lo pide de verdad.
- **«Deshacer» después de «Apagar todo» devuelve también los cambios que tenías sin aplicar.** Y si la orden falla y no cambia ninguna luz, siguen ahí.
- **Si la placa deja de responder un momento, los cambios sin aplicar vuelven cuando responde.**
- **Si otro programa se había quedado con el control de la placa, sus luces ya no salen como apagadas.** LightKilla lo recupera al cambiarlas o con «Apagar todo».
- **Una luz con un efecto que no se puede poner ya no impide cambiar ni deshacer las demás.** El aviso dice cuál es.
- **Al encender una luz vuelve su último efecto conocido**, aunque después otro programa pusiera uno que LightKilla no sabe poner. Antes volvía en blanco.
- **Un módulo de RAM con varios colores ya no sale como si fuera de uno solo.**
- **Si cambias la memoria RAM por otra no compatible, los módulos de antes desaparecen de la lista** al volver a leer los componentes.
- **«Todo apagado» ya no sale si puede quedar alguna luz que LightKilla no ve.**
- **Al volver a leer los componentes, el aviso dice también si la placa no responde.**
- **Ctrl+Z deshace los cambios de una luz cada vez**, y «Deshacer» tras descartar ya no borra lo que hayas cambiado después.
- **«Otro color» enseña el color correcto** después de Esc o Ctrl+Z, y «Usar en todas las luces» avisa si las demás ya estaban igual.
- **Cerrar la ventana espera a que se guarde un nombre recién puesto.**
- **Si otro programa tiene abierto el archivo de ajustes un momento, LightKilla espera un poco.** Si no se puede guardar, el aviso dice qué archivo es y qué mirar.
- **Seleccionar texto en un diálogo y soltar el ratón fuera ya no lo cierra.**
- **El aviso «Nueva versión disponible» ya no sale torcido** en el estilo Anime.
- **Un antivirus que revisa lo recién descargado ya no hace fallar la actualización**, si lo suelta en unos segundos.
- **Si una actualización se deshace, la tarea de Windows vuelve a quedar puesta**, para que LightKilla siga actualizándose sola.
- **Publicar una versión justo mientras se mira ya no da un aviso falso de firma**, y si no se encuentra la última versión en GitHub, lo dice.
- **Al desinstalar no quedan restos de versiones anteriores**, y si eliges una carpeta que LightKilla no admite, el instalador ya no la deja creada y vacía.

## [0.2.1] - 2026-12-23

### Cambios

- **Una versión pequeña para estrenar las actualizaciones automáticas.** La app funciona igual que la 0.2.0. Si lees esto sin haber instalado nada a mano, es que LightKilla se ha actualizado sola.

## [0.2.0] - 2026-12-22

### Novedades

- **Sin permisos de administrador.** Windows los pide una sola vez, al instalar. Después, ni cambiar las luces de la RAM ni actualizar vuelve a abrir ese aviso.
- **Actualizaciones automáticas.** LightKilla busca versiones nuevas cada seis horas y las instala en segundo plano, aunque no la abras. Se pueden apagar en Ajustes › Actualizaciones, y ahí mismo buscar e instalar cuando quieras. Si una falla, al abrir LightKilla un aviso arriba te lleva al motivo.
- **Si se actualiza con la ventana abierta, se reinicia sola** en cuanto no haya cambios sin aplicar ni nada a medias.
- **Novedades de cada versión.** Salen una vez después de actualizar, y el historial completo está siempre en Ajustes › Acerca de.

### Mejoras

- **La memoria RAM se lee sola al abrir la app.** Ya no hace falta pulsar «Buscar luces», y mientras se lee puedes cambiar las demás.
- **F5 y Ctrl+R vuelven a leer los componentes**, también la RAM. Antes recargaban la ventana y se perdían los cambios sin aplicar.
- **Abrir Ajustes cierra los avisos que hubiera**, para que no lo tapen.
- **En ventanas estrechas, los avisos ya no tapan el final del panel.**

### Cambios

- **LightKilla ya no configura teclados.** Se dedica a lo que va dentro del PC: la placa base, los ventiladores y las tiras conectados a ella, y la memoria RAM. Tu teclado conserva las luces que tuviera guardadas.
- **Ahora deja en el PC dos servicios de Windows y una tarea programada.** Con ellos cambia las luces de la RAM y se actualiza sin pedir permisos. Se abren solo cuando hacen falta, se cierran al acabar y se quitan al desinstalar.
- **Se conecta a GitHub para actualizarse**, que es donde se publica. No tiene telemetría propia. WebView2, la pieza de Microsoft que dibuja la ventana, se conecta además con Microsoft mientras está abierta, igual que en la 0.1.0.
- **El estilo de serie es Anime.** Si ya habías elegido otro, se conserva; si no, puedes volver a Vision en Ajustes › Apariencia.

## [0.1.0] - 2026-12-22

### Novedades

- **Las luces del PC en una sola ventana.** LightKilla encuentra los componentes compatibles y deja cambiar el efecto, el color, el brillo y la velocidad de cada luz.
- **Guardadas en cada componente**, para que sigan ahí con la app cerrada y al encender el PC, sin nada funcionando en segundo plano.
- **Apagar o encender todas las luces de una vez**, y deshacer un cambio.
- **Placas base MSI con Mystic Light, memoria RAM DDR5 con controlador ENE y teclados con VIA.**
- **17 temas y tres estilos de interfaz**: Vision, Anime y Clásico.
