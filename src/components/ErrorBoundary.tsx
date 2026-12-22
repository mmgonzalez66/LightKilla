import { Component, type ErrorInfo, type ReactNode } from "react";

/** Versión de package.json, que pone Vite (`define` en vite.config.ts). */
declare const __APP_VERSION__: string;

interface State {
  error: Error | null;
  stack: string;
  copied: boolean | null;
}

/** Último recurso si falla el render: en vez de una ventana en blanco (React 19 desmonta toda
 *  la raíz ante un error sin capturar), una pantalla que lo explica y deja recargar o copiar
 *  el error. Solo usa estilos de App.css y los tokens del tema. */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, stack: "", copied: null };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("LightKilla: error de la interfaz", error, info.componentStack);
    const e = error instanceof Error ? error : new Error(String(error));
    this.setState({ stack: `${e.stack ?? `${e.name}: ${e.message}`}\n\nComponentes:${info.componentStack ?? " (desconocido)"}` });
  }

  private copy = () => {
    const { error, stack } = this.state;
    const text = `LightKilla ${__APP_VERSION__}\n${navigator.userAgent}\n\n${stack || String(error)}`;
    try {
      navigator.clipboard.writeText(text).then(
        () => this.setState({ copied: true }),
        () => this.setState({ copied: false }),
      );
    } catch {
      this.setState({ copied: false }); // sin API de portapapeles: que se diga, no que no pase nada
    }
  };

  render() {
    const { error, stack, copied } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="app">
        <main className="crash" role="alert" aria-labelledby="crash-title">
          <div className="crash-card">
            <h1 id="crash-title">Algo ha fallado en la ventana de LightKilla</h1>
            <p>
              El fallo es solo de la ventana. Recárgala para seguir (lo que no habías aplicado se pierde);
              si vuelve a pasar, copia el error.
            </p>
            <div className="crash-actions">
              <button className="primary" autoFocus onClick={() => location.reload()}>
                Recargar
              </button>
              <button onClick={this.copy}>Copiar el error</button>
            </div>
            <p className="crash-status" role="status">
              {copied === true ? "Error copiado al portapapeles" : copied === false ? "No se pudo copiar: selecciónalo abajo" : ""}
            </p>
            <details className="crash-details">
              <summary>Detalles técnicos</summary>
              <pre>{stack || `${error.name}: ${error.message}`}</pre>
            </details>
          </div>
        </main>
      </div>
    );
  }
}

/** Límite de un diálogo diferido (ver `Deferred` en App.tsx): si falla al cargar su fragmento o
 *  al pintarse, avisa con `onFail` y no pinta nada; el resto de la ventana sigue. */
export class DialogBoundary extends Component<{ children: ReactNode; onFail: (e: unknown) => void }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("LightKilla: error en un diálogo", error, info.componentStack);
    this.props.onFail(error);
  }

  render() {
    return this.state.failed ? null : this.props.children;
  }
}
