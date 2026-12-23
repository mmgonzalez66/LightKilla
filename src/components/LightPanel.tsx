import { type CSSProperties, memo, type ReactNode, useEffect, useEffectEvent, useId, useRef, useState } from "react";
import { onRadioKey } from "../lib/keys";
import { currentEffect, isOff, maxOf, SWATCHES, vivid } from "../lib/lights";
import type { Kind, Light, Look, RamState } from "../lib/types";
import { BusyButton } from "./BusyButton";
import { RAM_NAME, ramCardInfo } from "./LightCanvas";

const SAVED_IN: Record<Kind, string> = {
  board: "En la memoria de la placa",
  ram: "En la memoria del módulo",
};

/** Marca de «modificado» para lectores de pantalla; a la vista es el punto de `.field.changed`. */
const Changed = ({ on }: { on: boolean }) => (on ? <span className="sr-only"> (modificado)</span> : null);

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="panel-section">
      <h3 className="section-title">{title}</h3>
      {children}
    </section>
  );
}

function Switch({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="toggle">
      <span className="toggle-text">
        <strong>{label}</strong>
        {hint && <small>{hint}</small>}
      </span>
      <input type="checkbox" name={label} checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span className="toggle-track" />
    </label>
  );
}

/** Deslizador con su valor a la vista. */
function Slider({ label, name, value, min, max, step, changed, onChange }: {
  label: string;
  name: string;
  value: number;
  min: number;
  max: number;
  step: number;
  changed: boolean;
  onChange: (v: number) => void;
}) {
  const id = useId();
  const fill = max > min ? ((value - min) / (max - min)) * 100 : 100;
  return (
    <div className={`field ${changed ? "changed" : ""}`}>
      <span id={id}>
        {label}
        <Changed on={changed} />
      </span>
      <div className="slider">
        <input
          type="range"
          name={name}
          min={min}
          max={max}
          step={step}
          value={value}
          aria-labelledby={id}
          aria-valuetext={`${value} %`}
          style={{ "--fill": `${fill}%` } as CSSProperties}
          onChange={(e) => onChange(e.target.valueAsNumber)}
        />
        <output aria-hidden="true">{value} %</output>
      </div>
    </div>
  );
}

function ColorField({ value, changed, onChange }: { value: string; changed: boolean; onChange: (color: string) => void }) {
  const id = useId();
  // Mientras se elige en la paleta del sistema se le deja su valor: el nuestro va a plena
  // intensidad y devolvérselo movería la paleta bajo el puntero. Si el color cambia por otro lado
  // (Esc, Ctrl+Z), ya no vale.
  const [picking, setPicking] = useState<string | null>(null);
  const index = SWATCHES.findIndex((s) => s.color === value);
  const other = index < 0;
  return (
    <div className={`field color-field ${changed ? "changed" : ""}`}>
      <span id={id}>
        Color
        <Changed on={changed} />
      </span>
      <div
        className="swatches"
        role="radiogroup"
        aria-labelledby={id}
        onKeyDown={(e) => onRadioKey(e, other ? 0 : index, SWATCHES.map(() => true), (i) => onChange(SWATCHES[i].color))}
      >
        {SWATCHES.map((s, i) => (
          <button
            key={s.color}
            type="button"
            role="radio"
            className="swatch"
            aria-checked={i === index}
            aria-label={s.name}
            title={s.name}
            tabIndex={i === (other ? 0 : index) ? 0 : -1}
            style={{ "--led": s.color } as CSSProperties}
            onClick={() => onChange(s.color)}
          />
        ))}
      </div>
      <label className={`other-color${other ? " active" : ""}`} title="Se guarda a plena intensidad: para atenuarlo usa el brillo">
        <span>
          Otro color
          {other && <span className="sr-only"> (elegido)</span>}
        </span>
        <input
          type="color"
          name="color"
          value={picking !== null && vivid(picking) === value ? picking : value}
          onChange={(e) => {
            setPicking(e.target.value);
            onChange(e.target.value);
          }}
          onBlur={() => setPicking(null)}
        />
      </label>
    </div>
  );
}

/** Número de LED: no propaga lo que no vale, lo explica, y al salir enseña el valor de verdad. */
function LengthField({ value, max, changed, onChange }: { value: number; max: number; changed: boolean; onChange: (n: number) => void }) {
  const [text, setText] = useState<string | null>(null);
  const errId = useId();
  const valid = (s: string) => /^\d+$/.test(s.trim()) && +s >= 1 && +s <= max;
  const invalid = text !== null && !valid(text);
  return (
    <>
      <label className={`field ${changed ? "changed" : ""}`}>
        <span>
          Número de LED
          <Changed on={changed} />
        </span>
        <input
          type="text"
          name="length"
          inputMode="numeric"
          className={invalid ? "invalid" : ""}
          aria-invalid={invalid}
          aria-describedby={errId}
          value={text ?? String(value)}
          onChange={(e) => {
            setText(e.target.value);
            if (valid(e.target.value)) onChange(+e.target.value);
          }}
          onBlur={() => setText(null)}
        />
      </label>
      {/* Siempre montado (región viva): así se anuncia al aparecer el texto. */}
      <small id={errId} className="field-error" aria-live="polite">
        {invalid ? `Escribe un número de 1 a ${max}: al salir vuelve a ${value}` : ""}
      </small>
    </>
  );
}

/** Lo que se espera sin escribir para guardar un nombre. */
const NAME_PAUSE_MS = 800;

/** Se guarda con Intro, al salir o tras una pausa, porque al cerrar la ventana el campo no se entera. Esc
 *  lo deja como estaba al empezar a escribir. */
function NameField({ light: l, onRename, onNaming }: Pick<Props, "light" | "onRename" | "onNaming">) {
  const [text, setText] = useState<string | null>(null);
  // Lo escrito y sin guardar. En un ref: se vacía en el acto y no se guarda dos veces.
  const pending = useRef<string | null>(null);
  // Desde que se empezó a escribir: el nombre que había y el último que se ha mandado guardar.
  const start = useRef(l.name);
  const sent = useRef<string | null>(null);
  const write = (v: string | null) => {
    if (text === null) {
      start.current = l.name;
      sent.current = null;
    }
    pending.current = v;
    setText(v);
    onNaming(v !== null && v.trim() !== (sent.current ?? l.name));
  };
  const save = async (name: string) => {
    if (name === (sent.current ?? l.name)) return;
    sent.current = name;
    if ((await onRename(l.id, name)) || sent.current !== name) return;
    sent.current = null; // no se ha guardado: con Intro o al salir se vuelve a intentar
    if (pending.current?.trim() === name) onNaming(true);
  };
  const commit = () => {
    const name = pending.current?.trim();
    write(null);
    if (name !== undefined) void save(name);
  };
  const cancel = () => {
    const wrote = pending.current !== null;
    write(null);
    if (wrote) void save(start.current);
  };
  const pause = useEffectEvent(() => {
    const name = pending.current?.trim();
    if (!name) return; // vacío, puede que se vaya a escribir otro: se guarda al salir
    void save(name);
    onNaming(false);
  });
  useEffect(() => {
    if (text === null) return;
    const t = setTimeout(() => pause(), NAME_PAUSE_MS);
    return () => clearTimeout(t);
  }, [text]);
  // Pulsar otra tarjeta la elige antes de que el campo pierda el foco: el panel se va entero, sin
  // `onBlur`. Lo pendiente se guarda al desmontar.
  const leave = useEffectEvent(commit);
  useEffect(() => () => leave(), []);
  return (
    <input
      type="text"
      name="name"
      className="name-input"
      aria-label="Nombre de la luz"
      title="Se guarda solo. Vacío, vuelve el de serie"
      placeholder="Nombre de serie"
      maxLength={40}
      spellCheck={false}
      value={text ?? l.name}
      onChange={(e) => write(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        else if (e.key === "Escape") cancel();
      }}
    />
  );
}

interface Props {
  light: Light;
  /** La luz como está de verdad, para marcar lo modificado. */
  original: Light;
  /** Hay otras luces a la vista a las que copiar el aspecto. */
  others: boolean;
  /** Hay un cambio en curso: no se puede tocar nada. */
  busy: boolean;
  /** Se está leyendo la RAM. */
  reading: boolean;
  onChange: (patch: Partial<Look>) => void;
  onToggle: () => void;
  onCopy: () => void;
  /** Con la luz que se estaba editando: puede que ya no sea la elegida. Da `false` si no se ha guardado. */
  onRename: (id: string, name: string) => Promise<boolean>;
  /** Hay un nombre escrito y sin guardar, o ya no. */
  onNaming: (pending: boolean) => void;
  onHide: () => void;
  /** La luz está sin guardar: aplicarla otra vez, aunque no haya cambiado nada. */
  onReapply: () => void;
  onReadRam: () => void;
}

export const LightPanel = memo(function LightPanel({
  light: l, original: o, others, busy, reading, onChange, onToggle, onCopy, onRename, onNaming, onHide, onReapply, onReadRam,
}: Props) {
  const off = isOff(l);
  // Apagada, se enseña lo que volverá al encenderla.
  const look = off ? l.lastOn : l.look;
  const was = isOff(o) ? o.lastOn : o.look;
  const effect = currentEffect({ ...l, look });
  const ch = (k: keyof Look) => was[k] !== look[k];
  const [noted, setNoted] = useState(l.remembered); // ha llevado la nota del final
  if (l.remembered && !noted) setNoted(true);

  return (
    <aside className="panel" aria-label="Luz elegida" inert={busy}>
      <header className="panel-head">
        <div className="panel-title">
          {/* Recortado con puntos suspensivos: el nombre completo, en el title. */}
          <h2 title={l.name}>{l.name}</h2>
          <span className={`chip ${off ? "chip-off" : ""}`}>{off ? "Apagada" : "Encendida"}</span>
        </div>
        <p className="panel-sub">
          <code>{l.port}</code>
          <span>{l.device}</span>
        </p>
      </header>

      <Switch label="Encender esta luz" checked={!off} onChange={onToggle} />

      {l.unsaved && (
        <div className="panel-note">
          <p className="warn">Sin guardar: el último cambio ha fallado y se puede perder al apagar el PC.</p>
          <button onClick={onReapply}>Volver a aplicar</button>
        </div>
      )}

      <div className="panel-body">
        <fieldset className="panel-section plain" disabled={off}>
          <h3 className="section-title">Luz</h3>
          <label className={`field ${ch("effect") ? "changed" : ""}`}>
            <span>
              Efecto
              <Changed on={ch("effect")} />
            </span>
            <select name="effect" value={look.effect} onChange={(e) => onChange({ effect: e.target.value })}>
              {!effect && <option value={look.effect}>Otro efecto</option>}
              {l.effects.map((e) => (
                <option key={e.id} value={e.id}>
                  {e.name}
                </option>
              ))}
            </select>
          </label>
          {effect?.color && <ColorField value={look.color} changed={ch("color")} onChange={(color) => onChange({ color })} />}
          {effect?.brightness && (
            <Slider
              label="Brillo"
              name="brightness"
              value={look.brightness}
              min={l.brightnessStep}
              max={maxOf(l.brightnessStep)}
              step={l.brightnessStep}
              changed={ch("brightness")}
              onChange={(brightness) => onChange({ brightness })}
            />
          )}
          {effect?.speed && (
            <Slider
              label="Velocidad"
              name="speed"
              value={look.speed}
              min={0}
              max={maxOf(l.speedStep)}
              step={l.speedStep}
              changed={ch("speed")}
              onChange={(speed) => onChange({ speed })}
            />
          )}
          {effect?.brightness && l.maxLength > 0 && (
            <LengthField value={look.length} max={l.maxLength} changed={ch("length")} onChange={(length) => onChange({ length })} />
          )}
          {!off && others && (
            <button type="button" onClick={onCopy}>
              Usar en todas las luces
            </button>
          )}
        </fieldset>

        <Section title="Nombre">
          <NameField light={l} onRename={onRename} onNaming={onNaming} />
          {l.kind === "board" && (
            <Switch label="Ocultar: no hay nada conectado" checked={false} onChange={onHide} />
          )}
        </Section>
      </div>

      <details className="meta-details">
        <summary>Información del componente</summary>
        <dl className="meta">
          <dt>Componente</dt>
          <dd>{l.device}</dd>
          <dt>Conector</dt>
          <dd>{l.port}</dd>
          <dt>Se guarda</dt>
          <dd>{SAVED_IN[l.kind]}</dd>
        </dl>
      </details>

      {/* Se va sola al acabar la lectura, sin mover ningún control: está al final y deja su hueco, que
          sin él podría irse la barra de desplazamiento. */}
      {noted && (
        <div className="panel-note" style={l.remembered ? undefined : { visibility: "hidden" }}>
          <p className="hint">Según lo último que se leyó o cambió.</p>
          <BusyButton onClick={onReadRam} working={reading} doing="Leyendo…">
            Volver a leer
          </BusyButton>
        </div>
      )}
    </aside>
  );
});

interface RamProps {
  ram: RamState;
  /** Se está leyendo la RAM. */
  reading: boolean;
  /** Hay un cambio en curso. */
  busy?: boolean;
  onReadRam: () => void;
  onDriverSite: () => void;
}

/** Panel de la tarjeta «Memoria RAM», mientras no se sabe qué luces tiene. */
export function RamPanel({ busy, unsupported, ...access }: RamProps & { unsupported: string[] }) {
  const { ram, reading } = access;
  return (
    <aside className="panel" aria-label={RAM_NAME} inert={busy}>
      <header className="panel-head">
        <div className="panel-title">
          <h2>{RAM_NAME}</h2>
          <span className={`chip ${reading && ram !== "driverMissing" ? "chip-off" : "chip-warn"}`}>{ramCardInfo(ram, reading)}</span>
        </div>
      </header>
      <div className="panel-body">
        <RamAccess {...access} />
        {unsupported.length > 0 && (
          <section className="panel-section">
            <Unsupported list={unsupported} />
          </section>
        )}
      </div>
    </aside>
  );
}

/** Lo que hay en el PC y no se puede configurar, o no del todo. */
export const Unsupported = ({ list }: { list: string[] }) => list.map((text) => <p key={text} className="hint">{text}</p>);

/** Lo que se puede hacer con la RAM según lo que se sabe de ella. También está en Ajustes. */
export function RamAccess({ ram, reading, busy = false, onReadRam, onDriverSite }: RamProps) {
  if (ram === "none") return null;
  if (ram === "reading") {
    return (
      <section className="panel-section">
        <p className="hint busy-text">
          <span className="spinner" aria-hidden="true" />
          Se están buscando sus luces. Mientras tanto puedes usar todo lo demás.
        </p>
      </section>
    );
  }
  if (ram === "driverMissing") {
    return (
      <section className="panel-section">
        <p className="warn">
          Si tu memoria RAM tiene luces, hace falta PawnIO para saber si LightKilla las conoce: es el controlador con el
          que Windows deja hablar con ella. Descárgalo de su página e instálalo; al volver a esta ventana se comprobará solo.
        </p>
        <p className="hint">Si tu RAM no tiene luces, no lo instales: no cambiaría nada.</p>
        <button className="primary" onClick={onDriverSite}>
          Abrir pawnio.eu
        </button>
      </section>
    );
  }
  return (
    <section className="panel-section">
      <p className="hint">
        {ram === "ready"
          ? "Se enseña lo último que se leyó o cambió. Si otro programa ha tocado las luces, vuelve a leerlas."
          : ram === "empty"
            ? "No se ha encontrado ninguna luz en la memoria RAM. Si has cambiado los módulos, vuelve a buscar."
            : "Todavía no se sabe qué luces tiene la memoria RAM."}
      </p>
      <BusyButton
        className={ram === "unread" ? "primary" : undefined}
        disabled={busy}
        onClick={onReadRam}
        working={reading}
        doing={ram === "ready" ? "Leyendo…" : "Buscando…"}
      >
        {ram === "ready" ? "Volver a leer" : "Buscar luces"}
      </BusyButton>
    </section>
  );
}
