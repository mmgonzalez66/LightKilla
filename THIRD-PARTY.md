# Componentes de terceros

LightKilla se publica con licencia MIT (`LICENSE`). Incluye además lo siguiente, con su propia licencia.

## Bibliotecas de Rust y JavaScript

- Qué son: las piezas ya hechas con las que se construyen los programas y la interfaz (Tauri, React y otras), y la
  biblioteca estándar de Rust.
- Licencias: `LICENSES/DEPENDENCIAS.txt` da la versión, la licencia, el origen y el texto de cada una. Lo crea
  `scripts/licenses.mjs`.

## PawnIO.Modules 0.2.12

- Qué es: `crates/lightkilla-ram/assets/SmbusPIIX4.bin`, el módulo oficial de PawnIO para el bus de las placas AMD. Va
  dentro de `lightkilla-servicio.exe` sin modificar, y es PawnIO quien lo ejecuta.
- Autor: Steve-Tech, para PawnIO.Modules, de namazso.
- Licencia: LGPL-2.1 o posterior (`LICENSES/LGPL-2.1.txt`).
- Origen: <https://github.com/namazso/PawnIO.Modules/releases/download/0.2.12/release_0_2_12.zip>
- Código fuente: `LICENSES/PawnIO.Modules-0.2.12`, copiado sin cambios de la
  [versión 0.2.12](https://github.com/namazso/PawnIO.Modules/tree/0.2.12). Es `SmbusPIIX4.p` con los archivos que
  necesita: `sleepmode.inc` y los de `include`, estos últimos de namazso y con licencia 0BSD, que va al principio de cada uno.
- Cómo se compila: con Pawn 4.1.7152, `pawncc SmbusPIIX4.p -iinclude -C64 "-;+" "-(+" -p`, como hace el proyecto original. El
  `.bin` es el resultado, firmado por PawnIO.
- SHA-256: `91f9b4b1c39e3d399ce48477a89d8f6bd3e58a2241064a4daec3a1513dff56e5`

PawnIO, el controlador, no se incluye: se instala aparte desde <https://pawnio.eu>.

## Cargador de WebView2 1.0.3800.47

- Qué es: `WebView2LoaderStatic.lib`, el código de Microsoft que encuentra y abre WebView2, la pieza de Windows que dibuja la
  ventana. Va dentro de `lightkilla.exe` sin modificar, a través del crate `webview2-com-sys`.
- Autor: Microsoft Corporation.
- Licencia: BSD de 3 cláusulas (`LICENSES/BSD-3-Clause-WebView2.txt`).
- Origen: <https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47>

WebView2 no se incluye: lo trae Windows 11.

## NSIS 3.13

- Qué es: la herramienta que crea el instalador. Dentro de él quedan su programa de arranque, un dibujo y los complementos
  System, nsDialogs, nsExec, StartMenu y LangDLL; parte de todo eso va también en `uninstall.exe`.
- Autores: los colaboradores de NSIS. El módulo que descomprime los archivos (LZMA) es de Igor Pavlov y Amir Szekely.
- Licencia: zlib/libpng. La de ese módulo es la Common Public License 1.0, con una excepción que permite usarlo dentro de
  otros programas. Los textos están en `LICENSES/NSIS.txt`.
- Origen y código fuente: <https://sourceforge.net/projects/nsis/files/NSIS%203/3.13/>

## nsis_tauri_utils 0.6.1

- Qué es: el complemento de Tauri para NSIS. Va sin modificar dentro del instalador y de `uninstall.exe`.
- Autores: Tauri Programme within The Commons Conservancy. Usa las bibliotecas `nsis-plugin`, de Jan T. Sott, `semver` y
  `windows-sys`.
- Licencia: MIT o Apache-2.0, igual que esas bibliotecas (`LICENSES/MIT-nsis_tauri_utils.txt`; las dos últimas, en
  `LICENSES/DEPENDENCIAS.txt`).
- Origen: <https://github.com/tauri-apps/nsis-tauri-utils/releases/tag/nsis_tauri_utils-v0.6.1>

## Lucide

- Qué es: algunos iconos de la interfaz, entre ellos el engranaje de los ajustes, la luna y el sol
  (`src/components/icons.tsx`).
- Autores: Lucide Icons and Contributors; la luna viene de Feather, de Cole Bemis.
- Licencia: ISC, y MIT para lo que viene de Feather (`LICENSES/ISC-Lucide.txt`).
- Origen: <https://github.com/lucide-icons/lucide>

## Display00

- Qué es: la interfaz (estilos, temas, fondos y componentes).
- Autor: mmgonzalez66 (<https://github.com/mmgonzalez66>).
- Licencia: MIT, con el mismo texto que `LICENSE`.

## Tipografías

Van dentro de la interfaz. Todas con licencia SIL Open Font License 1.1 (`LICENSES/OFL-1.1.txt`), a través de los
paquetes de Fontsource.

| Tipografía | Copyright |
|---|---|
| Geist y Geist Mono | 2024 The Geist Project Authors (<https://github.com/vercel/geist-font>) |
| Plus Jakarta Sans | 2020 The Plus Jakarta Sans Project Authors (<https://github.com/tokotype/PlusJakartaSans>) |
| M PLUS Rounded 1c | 2016 The Rounded M+ Project Authors |
