import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import type { ChangelogEntry } from "../lib/changelog";
import type { Light, RamState } from "../lib/types";
import "./dialogs.css";
import { IconBulb, IconKind } from "./icons";
import { RamAccess, Unsupported } from "./LightPanel";
import { ThemeGallery } from "./ThemePicker";
import { WhatsNew } from "./WhatsNew";
import { useBackdrop, useDialog } from "../lib/useDialog";
import { useSlidingIndicator } from "../lib/useSlidingIndicator";
import { useTheme } from "../lib/theme";
import { UI_STYLES, useUiStyle } from "../lib/uiStyle";
import { canInstall, latestText, type Updates } from "../lib/updates";
import { onRadioKey } from "../lib/keys";
import {
  SECTION_STORAGE_KEY,
  SETTINGS_SECTIONS,
  normalizeSection,
  stepSection,
  type SettingsSectionId,
} from "../lib/settingsSections";

/** Versión de package.json, que pone Vite (`define` en vite.config.ts). */
declare const __APP_VERSION__: string;

interface Props {
  onClose: () => void;
  /** Luces que no se ven en la ventana principal. */
  hidden: Light[];
  ram: RamState;
  unsupported: string[];
  /** Hay un cambio en curso: los botones esperan. */
  busy: boolean;
  /** Se está leyendo la RAM. */
  reading: boolean;
  onShow: (id: string) => void;
  onReadRam: () => void;
  onDriverSite: () => void;
  updates: Updates;
  /** Carga el historial de cambios; solo se llama al pulsar «Novedades». */
  loadChangelog: () => Promise<ChangelogEntry[]>;
  onError: (text: string) => void;
  /** Apartado que se muestra al abrir. */
  initialSection?: SettingsSectionId;
}

const IconClose = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
    <path d="M18 6 6 18M6 6l12 12" />
  </svg>
);

function UpdatesSection({ updates: { info, error, working, ready, check, install, setAuto } }: { updates: Updates }) {
  const checkBtn = useRef<HTMLButtonElement>(null);
  const installable = !!info && canInstall(info);
  const wasInstallable = useRef(installable);
  useEffect(() => {
    // «Instalar ahora» se ha ido con el foco: que no se quede fuera del diálogo.
    if (wasInstallable.current && !installable && document.activeElement === document.body) checkBtn.current?.focus();
    wasInstallable.current = installable;
  }, [installable]);

  if (!info && !error) return <div className="mem-empty"><span className="spinner" aria-hidden="true" />Cargando…</div>;
  // Al volver a intentarlo se quita el fallo anterior: si se repite, se ve y se anuncia otra vez.
  const failure = working === "check" || working === "install" ? null : (error ?? info?.error);

  return (
    <section className="dlg-section">
      {installable && (
        <div className="dlg-section-head">
          <span className="dlg-count">Nueva versión disponible</span>
        </div>
      )}
      <div className="dlg-card">
        {info && (
          <>
            <dl className="about-list about-words">
              <dt>Versión actual</dt>
              <dd>v{info.current}</dd>
              <dt>Última versión</dt>
              <dd>{latestText(info)}</dd>
            </dl>
            <label className={`toggle ${working ? "busy" : ""}`}>
              <span className="toggle-text">
                <strong>Actualizar automáticamente</strong>
                <small>LightKilla se actualiza sola en segundo plano.</small>
              </span>
              <input
                type="checkbox"
                checked={info.automatic}
                aria-disabled={!!working}
                onChange={(e) => void setAuto(e.target.checked)}
              />
              <span className="toggle-track" />
            </label>
          </>
        )}
        {/* Ocupados, no se desactivan (`disabled`): perderían el foco. La orden no se repite. */}
        <div className="upd-actions">
          <button ref={checkBtn} onClick={() => void check()} aria-disabled={!!working} aria-busy={working === "check"}>
            {working === "check" && <span className="spinner" aria-hidden="true" />}
            {working === "check" ? "Buscando…" : "Buscar actualizaciones"}
          </button>
          {installable && (
            <button className="primary" onClick={() => void install()} aria-disabled={!!working} aria-busy={working === "install"}>
              {working === "install" && <span className="spinner" aria-hidden="true" />}
              {working === "install" ? "Instalando…" : "Instalar ahora"}
            </button>
          )}
        </div>
        {info?.installed && (
          <small className="upd-note">
            La versión {info.installed} ya está instalada: {ready ? "LightKilla se reiniciará sola." : "cierra LightKilla y ábrela de nuevo."}
          </small>
        )}
        {failure && (
          <p className="dlg-error" role="alert">
            {failure}
          </p>
        )}
      </div>
    </section>
  );
}

export function SettingsDialog({
  onClose, hidden, ram, unsupported, busy, reading, onShow, onReadRam, onDriverSite, updates, loadChangelog, onError, initialSection,
}: Props) {
  const [theme, setTheme] = useTheme();
  const [uiStyle, setUiStyle] = useUiStyle();
  const [changelog, setChangelog] = useState<ChangelogEntry[] | null>(null);

  const ref = useDialog<HTMLDivElement>(onClose);

  const [section, setSection] = useState<SettingsSectionId>(() => {
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(SECTION_STORAGE_KEY);
    } catch {
      /* sin almacenamiento */
    }
    return normalizeSection(initialSection ?? saved);
  });
  // Entrada del apartado: escalonada al abrir; al cambiar, un fundido corto; y si el cambio
  // llega antes de que acabe el anterior, ninguna (reiniciarla dejaba el panel en blanco).
  const [entry, setEntry] = useState<"" | "switch" | "quick">("");
  const lastSwitch = useRef(-Infinity);
  const panelRef = useRef<HTMLDivElement>(null);
  const tabRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const navRef = useRef<HTMLDivElement>(null);
  const navInd = useSlidingIndicator<HTMLSpanElement>(navRef, section);

  const select = (id: SettingsSectionId, focus = false) => {
    if (id === section) return;
    const now = performance.now();
    setEntry(now - lastSwitch.current < 400 ? "quick" : "switch");
    lastSwitch.current = now;
    setSection(id);
    try {
      localStorage.setItem(SECTION_STORAGE_KEY, id);
    } catch {
      /* ignorar */
    }
    if (focus) tabRefs.current[id]?.focus();
  };

  useEffect(() => {
    if (panelRef.current) panelRef.current.scrollTop = 0;
  }, [section]);

  const onNavKey = (e: KeyboardEvent) => {
    let next: SettingsSectionId | null = null;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") next = stepSection(section, 1);
    else if (e.key === "ArrowUp" || e.key === "ArrowLeft") next = stepSection(section, -1);
    else if (e.key === "Home") next = SETTINGS_SECTIONS[0].id;
    else if (e.key === "End") next = SETTINGS_SECTIONS[SETTINGS_SECTIONS.length - 1].id;
    if (!next) return;
    e.preventDefault();
    select(next, true);
  };

  const active = SETTINGS_SECTIONS.find((s) => s.id === section) ?? SETTINGS_SECTIONS[0];

  return (
    <div className="dlg-backdrop" {...useBackdrop(onClose)}>
      <div
        ref={ref}
        className="dlg dlg-settings"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
      >
        <div className="dlg-head">
          <div>
            <h2 id="settings-title">Ajustes</h2>
            <p>Preferencias de LightKilla</p>
          </div>
          <button className="dlg-close" onClick={onClose} aria-label="Cerrar" title="Cerrar (Esc)">
            <IconClose />
          </button>
        </div>

        <div className="settings-layout">
          <div ref={navRef} className="settings-nav" role="tablist" aria-orientation="vertical" aria-label="Apartados de ajustes" onKeyDown={onNavKey}>
            <span ref={navInd} className="settings-ind" aria-hidden="true" />
            {SETTINGS_SECTIONS.map((s) => (
              <button
                key={s.id}
                ref={(el) => { tabRefs.current[s.id] = el; }}
                id={`settings-tab-${s.id}`}
                role="tab"
                type="button"
                className="settings-tab"
                aria-selected={section === s.id}
                aria-controls="settings-panel"
                tabIndex={section === s.id ? 0 : -1}
                onClick={() => select(s.id)}
              >
                {s.label}
              </button>
            ))}
          </div>

          <div
            ref={panelRef}
            key={section}
            className={`settings-panel ${entry}`}
            id="settings-panel"
            role="tabpanel"
            tabIndex={0}
            aria-labelledby={`settings-tab-${section}`}
          >
            <div className="settings-panel-head">
              <h3>{active.label}</h3>
              <p>{active.description}</p>
            </div>

            {section === "apariencia" && (
              <>
                <section className="dlg-section">
                  <div className="dlg-section-head">
                    <h3>Estilo de interfaz</h3>
                  </div>
                  <div
                    className="segmented"
                    role="radiogroup"
                    aria-label="Estilo de interfaz"
                    style={{ "--seg-n": UI_STYLES.length, "--seg-i": UI_STYLES.findIndex((s) => s.id === uiStyle) } as React.CSSProperties}
                    onKeyDown={(e) =>
                      onRadioKey(
                        e,
                        UI_STYLES.findIndex((s) => s.id === uiStyle),
                        UI_STYLES.map(() => true),
                        (i) => setUiStyle(UI_STYLES[i].id),
                      )
                    }
                  >
                    {UI_STYLES.map((s) => (
                      <button
                        key={s.id}
                        type="button"
                        role="radio"
                        aria-checked={uiStyle === s.id}
                        tabIndex={uiStyle === s.id ? 0 : -1}
                        className={uiStyle === s.id ? "active" : ""}
                        title={s.description}
                        onClick={() => setUiStyle(s.id)}
                      >
                        {s.name}
                      </button>
                    ))}
                  </div>
                </section>
                <ThemeGallery value={theme} onChange={setTheme} />
              </>
            )}

            {section === "luces" && (
              <>
                <section className="dlg-section">
                  <div className="dlg-section-head">
                    <h3>Luces ocultas</h3>
                    {hidden.length > 0 && <span className="dlg-count">{hidden.length}</span>}
                  </div>
                  {hidden.length === 0 ? (
                    <div className="mem-empty">
                      <IconBulb />
                      No hay ninguna. Puedes ocultar los conectores de la placa en los que no hay nada.
                    </div>
                  ) : (
                    <ul className="mem-list">
                      {hidden.map((l) => (
                        <li key={l.id} className="mem-item offline">
                          <span className="mem-icon">
                            <IconKind kind={l.kind} />
                          </span>
                          <div className="mem-main">
                            <div className="mem-title">
                              <strong title={l.name}>{l.name}</strong>
                            </div>
                            <div className="mem-chips">
                              <span className="mem-chip">{l.device}</span>
                              {l.port !== l.name && <span className="mem-chip">{l.port}</span>}
                            </div>
                          </div>
                          <button disabled={busy} onClick={() => onShow(l.id)} aria-label={`Mostrar ${l.name}`}>
                            Mostrar
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
                {unsupported.length > 0 && (
                  <section className="dlg-section">
                    <div className="dlg-section-head">
                      <h3>Compatibilidad</h3>
                    </div>
                    <div className="dlg-card">
                      <Unsupported list={unsupported} />
                    </div>
                  </section>
                )}
                {ram !== "none" && (
                  <section className="dlg-section">
                    <div className="dlg-section-head">
                      <h3>Memoria RAM</h3>
                    </div>
                    <div className="dlg-card">
                      <RamAccess ram={ram} busy={busy} reading={reading} onReadRam={onReadRam} onDriverSite={onDriverSite} />
                    </div>
                  </section>
                )}
              </>
            )}

            {section === "actualizaciones" && <UpdatesSection updates={updates} />}

            {section === "acerca" && (
              <section className="dlg-section">
                <div className="dlg-card">
                  <dl className="about-list about-words">
                    <dt>LightKilla</dt>
                    <dd>
                      v{__APP_VERSION__}
                      {" · "}
                      <button
                        className="ghost"
                        onClick={() => loadChangelog().then(setChangelog, (e) => onError(`No se pudo leer el historial: ${e}`))}
                      >
                        Novedades
                      </button>
                    </dd>
                    <dt>Autor</dt>
                    <dd>mmgonzalez66</dd>
                    <dt>Licencia</dt>
                    <dd>MIT</dd>
                    <dt>Colores y efectos</dt>
                    <dd>En la memoria de cada componente, para que sigan ahí con la app cerrada y al encender el PC</dd>
                    <dt>Ajustes de la app</dt>
                    <dd className="mono">%APPDATA%\LightKilla</dd>
                    <dt>Tema y estilo</dt>
                    <dd className="mono">%LOCALAPPDATA%\net.apfutura.lightkilla</dd>
                  </dl>
                </div>
              </section>
            )}
          </div>
        </div>

        <div className="dlg-foot">
          <span className="dlg-hint">
            Se guarda al momento · <kbd>Esc</kbd> para cerrar
          </span>
          <button className="primary" onClick={onClose}>
            Listo
          </button>
        </div>
      </div>
      {changelog && <WhatsNew mode="history" entries={changelog} onClose={() => setChangelog(null)} />}
    </div>
  );
}
