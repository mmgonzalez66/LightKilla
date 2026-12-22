import React from "react";
import ReactDOM from "react-dom/client";
// CSS de diálogos que se cargan en diferido (React.lazy): aquí, antes que App.css y los estilos,
// para que la cascada sea la de Display00. Si llegaran con su fragmento, irían detrás de anime.css
// y le ganarían con la misma especificidad.
import "./components/themepicker.css";
import "./components/whatsnew.css";
import "./components/dialogs.css";
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import "@fontsource-variable/plus-jakarta-sans";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "@fontsource/m-plus-rounded-1c/latin-800.css";
import { markFrom010 } from "./lib/changelog";
import { trackInputMode } from "./lib/inputMode";
import { isTextField } from "./lib/keys";
import { applyTheme, storedTheme } from "./lib/theme";
import { applyUiStyle, storedUiStyle } from "./lib/uiStyle";
import "./styles/theme.css";
import "./styles/themes.css";
import "./styles/vision.css";
import "./styles/anime.css";
import "./styles/lightkilla.css"; // lo propio, siempre el último

// En el navegador no hay motor: se simula. `DEV` es falso al compilar y esto no llega a `dist`.
if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) (await import("./lib/mock")).installMock();

// Antes que el tema, que al leerse deja la marca por la que se reconoce a la 0.1.0.
markFrom010(localStorage);
// Antes del primer render, para que no haya un destello del otro tema.
applyTheme(storedTheme());
applyUiStyle(storedUiStyle());
// Teclado o puntero: con el teclado, seleccionar y cambiar de apartado no se anima (html.kbd-nav).
trackInputMode();
// El menú del botón derecho de WebView2 trae «Actualizar», que recarga la página y pierde los cambios
// sin aplicar. Donde se escribe sirve para copiar y pegar; en desarrollo, para inspeccionar.
if (!import.meta.env.DEV) {
  window.addEventListener("contextmenu", (e) => {
    if (!isTextField(e.target as HTMLElement)) e.preventDefault();
  });
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {/* Un fallo de render mostraría una ventana en blanco: mejor una pantalla de error útil. */}
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);

// Quita las transiciones del arranque (evita el fundido desde el tema por defecto).
requestAnimationFrame(() => requestAnimationFrame(() => document.documentElement.classList.remove("boot")));
