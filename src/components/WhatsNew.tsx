import { Fragment, useRef, useState, type ReactNode } from "react";
import type { ChangelogEntry } from "../lib/changelog";
import { useDialog } from "../lib/useDialog";
import "./dialogs.css";
import "./whatsnew.css";

/** Comillas rectas del CHANGELOG ("Anime") → españolas («Anime»). El código se deja tal cual. */
const quotes = (t: string) => t.replace(/"([^"\n]+)"/g, "«$1»");

/** Renderiza `código` y **negrita** como elementos React (sin HTML crudo). */
export function renderInline(text: string): ReactNode[] {
  return text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g).map((part, i) => {
    if (part.length > 2 && part.startsWith("`") && part.endsWith("`")) return <code key={i}>{part.slice(1, -1)}</code>;
    if (part.length > 4 && part.startsWith("**") && part.endsWith("**")) return <strong key={i}>{quotes(part.slice(2, -2))}</strong>;
    return <Fragment key={i}>{quotes(part)}</Fragment>;
  });
}

const KIND: Record<string, string> = { Novedades: "new", Mejoras: "improved", Correcciones: "fixed" };

const fmtDate = (d: string | null) => {
  if (!d) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(d);
  if (!m) return d;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).toLocaleDateString("es-ES", {
    day: "numeric", month: "long", year: "numeric",
  });
};

export function WhatsNew({ entries: recent, all, mode: initial, onClose }: {
  entries: ChangelogEntry[];
  /** Historial completo, para "Ver historial completo" desde el aviso de actualización. */
  all?: ChangelogEntry[];
  mode: "update" | "history";
  onClose: () => void;
}) {
  const [mode, setMode] = useState(initial);
  const ref = useDialog<HTMLDivElement>(onClose);
  const body = useRef<HTMLDivElement>(null);
  const update = mode === "update";
  const entries = update ? recent : (all ?? recent);

  return (
    <div className="dlg-backdrop stack" onClick={(e) => { e.stopPropagation(); onClose(); }}>
      <div
        ref={ref}
        className="dlg wn dlg-md"
        role="dialog"
        aria-modal="true"
        aria-labelledby="wn-title"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="dlg-head">
          <div>
            <h2 id="wn-title">Novedades de LightKilla</h2>
            {update && recent[0] && <p>Se ha actualizado a la versión {recent[0].version}</p>}
            {!update && <p>Historial de versiones</p>}
          </div>
        </div>
        {/* Enfocable: con teclado es la única forma de desplazar el historial. */}
        <div ref={body} className="dlg-body wn-body" tabIndex={0} role="region" aria-labelledby="wn-title">
          {entries.length === 0 && <p className="dlg-note">No hay novedades que mostrar.</p>}
          {entries.map((e) => (
            <article key={e.version} className="wn-entry" aria-labelledby={`wn-v-${e.version}`}>
              <h3 id={`wn-v-${e.version}`} className="wn-version">
                <span className="wn-chip">v{e.version}</span>
                {e.date && <time dateTime={e.date}>{fmtDate(e.date)}</time>}
              </h3>
              {e.sections.map((s) => (
                <section key={s.title} className="wn-section">
                  <h4 className={`wn-label wn-${KIND[s.title] ?? "other"}`}>{s.title}</h4>
                  <ul>
                    {s.items.map((it, i) => <li key={i}>{renderInline(it)}</li>)}
                  </ul>
                </section>
              ))}
            </article>
          ))}
        </div>
        <div className="dlg-foot">
          {update ? (
            <button
              type="button"
              className="ghost wn-link"
              onClick={() => {
                setMode("history");
                // El botón desaparece: el foco pasa al historial, que es lo que se va a leer.
                body.current?.focus();
              }}
            >
              Ver historial completo
            </button>
          ) : <span />}
          <button type="button" className="primary" onClick={onClose}>
            {update ? "Entendido" : "Cerrar"}
          </button>
        </div>
      </div>
    </div>
  );
}
