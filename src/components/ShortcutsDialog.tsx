import { useDialog } from "../lib/useDialog";
import "./dialogs.css";

const KEYS: [string[], string][] = [
  [["←", "↑", "→", "↓"], "Cambiar de luz"],
  [["Espacio"], "Encender o apagar la luz elegida"],
  [["Ctrl", "Intro"], "Aplicar cambios (también Ctrl+S)"],
  [["Esc"], "Descartar cambios"],
  [["Ctrl", "Z"], "Deshacer"],
  [["F5"], "Volver a leer los componentes (también Ctrl+R)"],
  [["Tab"], "Cambiar entre luces y controles"],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const ref = useDialog<HTMLDivElement>(onClose);

  return (
    <div className="dlg-backdrop" onClick={onClose}>
      <div
        ref={ref}
        className="dlg"
        role="dialog"
        aria-modal="true"
        aria-labelledby="keys-title"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="dlg-body keys-body">
          <div>
            <h2 id="keys-title">Atajos de teclado</h2>
            <ul className="keys">
              {KEYS.map(([keys, text]) => (
                <li key={text}>
                  <span>
                    {keys.map((k) => (
                      <kbd key={k}>{k}</kbd>
                    ))}
                  </span>
                  <span>{text}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
        <div className="dlg-foot">
          <span className="spacer" />
          <button className="primary" autoFocus onClick={onClose}>
            Cerrar
          </button>
        </div>
      </div>
    </div>
  );
}
