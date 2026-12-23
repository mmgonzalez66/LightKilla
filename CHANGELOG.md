# Registro de cambios

Todos los cambios relevantes de LightKilla se documentan en este archivo.
El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/).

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
