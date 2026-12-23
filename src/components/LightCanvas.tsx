import { type CSSProperties, memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { selectsTile } from "../lib/keys";
import { BusyButton } from "./BusyButton";
import { IconKind } from "./icons";
import { currentEffect, deviceLabels, type Led, ledOf, placeLights, RAINBOW, tileInfo } from "../lib/lights";
import type { Light, RamState } from "../lib/types";

/** Tarjeta de la RAM mientras no se sabe qué luces tiene. No choca con ninguna luz: las suyas son
 *  "ram/71", "ram/73"… */
export const RAM_CARD = "ram";
export const RAM_NAME = "Memoria RAM";
export const ramCardInfo = (ram: RamState, reading: boolean) =>
  ram === "driverMissing" ? "Falta PawnIO" : reading ? "Buscando luces…" : "Sin leer";

interface Props {
  /** Luces visibles. */
  lights: Light[];
  /** Lo que dice la tarjeta de la RAM, si la tiene. */
  ramCard: string | null;
  selected: string | null;
  onSelect: (id: string) => void;
  onToggle: (id: string) => void;
  /** Lo que se dice cuando no hay nada que dibujar. */
  empty: { text: string; seen?: string[]; busy?: boolean; action?: { label: string; run: () => void; busy?: boolean } };
}

const RESIZE_SETTLE_MS = 150;
/** Por debajo de este ancho, el nombre ocupa todo el cristal (lightkilla.css). */
const COMPACT_W = 134;

interface TileProps {
  id: string;
  /** Sin luz, es la tarjeta de la RAM. */
  light?: Light;
  info: string;
  x: number;
  y: number;
  w: number;
  h: number;
  selected: boolean;
  /** La que entra en el orden de Tab (la seleccionada, o la primera sin selección). */
  tabbable: boolean;
  onSelect: (id: string) => void;
  onToggle: (id: string) => void;
}

const BAND = `linear-gradient(100deg, ${RAINBOW.join(", ")})`;
/** Con prefijo propio: `--light` y `--glint` ya son del tema (vision.css). */
const ledVars = (led: Led) => ({
  "--led": led.color,
  "--led-2": led.color2,
  "--led-fg": led.ink,
  "--led-level": led.level,
  "--led-band": led.rainbow ? BAND : `linear-gradient(${led.color} 0 0)`,
});

/** Una luz del lienzo. Memoizada: solo se repinta si cambia algo suyo. */
const Tile = memo(function Tile({ id, light, info, x, y, w, h, selected, tabbable, onSelect, onToggle }: TileProps) {
  const led = light && ledOf(light);
  const name = light?.name ?? RAM_NAME;
  const level = light && currentEffect(light)?.brightness ? `${light.look.brightness} %` : null;
  return (
    <div
      className={["monitor", selected && "selected", led ? "lit" : "disabled", w < COMPACT_W && "compact"].filter(Boolean).join(" ")}
      style={{ transform: `translate3d(${x}px, ${y}px, 0)`, width: w, height: h, ...(led && ledVars(led)) } as CSSProperties}
      // Solo la seleccionada entra en el orden de Tab: así el siguiente Tab llega a su panel.
      // Las demás se eligen con las flechas, con clic o con las pestañas de arriba.
      tabIndex={tabbable ? 0 : -1}
      role="button"
      aria-pressed={selected}
      // Sin aria-label: su nombre es su propio texto, que siempre coincide con lo que se ve.
      title={light ? `${name} (${light.device}, ${light.port}) · ${info}` : `${name} · ${info}`}
      onKeyDown={(e) => {
        if (!selectsTile(e)) return;
        e.preventDefault();
        if (e.repeat) return;
        if (selected && e.key === " ") onToggle(id);
        else onSelect(id);
      }}
      onPointerDown={() => onSelect(id)}
      onClick={() => onSelect(id)} // lectores de pantalla: activan con un clic, sin puntero
      onDoubleClick={() => onToggle(id)}
    >
      <div className="monitor-screen">
        {light && (
          <span className="monitor-port" aria-hidden={light.port === name || undefined}>
            {light.port}
          </span>
        )}
        <span className="monitor-icon" aria-hidden="true">
          <IconKind kind={light?.kind ?? "ram"} />
        </span>
        <span className="monitor-name">{name}</span>
        <span className="monitor-info">
          <span>{info}</span>
        </span>
        {level && (
          <span className="monitor-pos" aria-hidden="true">
            {level}
          </span>
        )}
        {light && (
          <span className="sr-only">
            {level && `brillo ${level}, `}
            {light.device}
          </span>
        )}
      </div>
    </div>
  );
});

export const LightCanvas = memo(function LightCanvas({ lights, ramCard, selected, onSelect, onToggle, empty }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 800, h: 500 });
  // Los deslizamientos se activan tras la primera medida real (el cuadro inicial es provisional)
  // y se suspenden mientras se redimensiona la ventana.
  const [ready, setReady] = useState(false);
  const [resizing, setResizing] = useState(false);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    let raf = 0;
    let timer = 0;
    let first = true;
    // Primera medida antes de pintar: con el cuadro provisional, las tarjetas se pintarían en
    // un sitio y saltarían al siguiente fotograma, cuando responde el ResizeObserver.
    let w = el.clientWidth;
    let h = el.clientHeight;
    setBox({ w, h });
    const ro = new ResizeObserver(([e]) => {
      const nw = e.contentRect.width;
      const nh = e.contentRect.height;
      const wasFirst = first;
      if (first) {
        first = false;
        raf = requestAnimationFrame(() => setReady(true));
      }
      if (Math.abs(nw - w) < 1 && Math.abs(nh - h) < 1) return;
      w = nw;
      h = nh;
      setBox({ w: nw, h: nh });
      if (!wasFirst) {
        setResizing(true);
        clearTimeout(timer);
        timer = window.setTimeout(() => setResizing(false), RESIZE_SETTLE_MS);
      }
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(raf);
      clearTimeout(timer);
    };
  }, []);

  // La colocación solo depende de qué luces hay, no de cómo están: editar una no la recalcula.
  const sig = lights.map((l) => `${l.id}\u0000${l.deviceId}\u0000${l.device}`).join("\u0001");
  const hasRamCard = ramCard !== null;
  const { places, labels } = useMemo(() => {
    const places = placeLights(hasRamCard ? [...lights, { id: RAM_CARD, deviceId: RAM_CARD }] : lights, box.w, box.h);
    return { places, labels: deviceLabels(lights, places) };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sig, hasRamCard, box]);

  const ids = lights.map((l) => l.id);
  if (hasRamCard) ids.push(RAM_CARD);
  const tabbable = selected !== null && ids.includes(selected) ? selected : ids[0];
  const tile = (id: string, info: string, light?: Light) => (
    <Tile
      key={id}
      id={id}
      light={light}
      info={info}
      {...places.get(id)!}
      selected={id === selected}
      tabbable={id === tabbable}
      onSelect={onSelect}
      onToggle={onToggle}
    />
  );

  return (
    <div ref={ref} className={`canvas${ready && !resizing ? " animate" : ""}`}>
      <div className="canvas-grid" />
      {ids.length === 0 ? (
        <div className="canvas-empty">
          {empty.busy ? (
            <p className="busy-text">
              <span className="spinner" aria-hidden="true" />
              {empty.text}
            </p>
          ) : (
            <p>{empty.text}</p>
          )}
          {empty.seen?.map((text) => <p key={text} className="seen">{text}</p>)}
          {empty.action && (
            <BusyButton
              onClick={empty.action.run}
              working={!!empty.action.busy}
              doing="Buscando…"
              style={{ pointerEvents: "auto" }}
            >
              {empty.action.label}
            </BusyButton>
          )}
        </div>
      ) : (
        <p className="canvas-hint">
          Elige una luz. Con doble clic o <kbd>Espacio</kbd> la enciendes o la apagas.
        </p>
      )}
      {/* Cada tarjeta ya dice de qué aparato es a los lectores de pantalla. */}
      <div aria-hidden="true">
        {labels.map((g) => (
          <span key={g.deviceId} className="led-group" style={{ transform: `translate3d(${g.x}px, ${g.y}px, 0)`, width: g.w }}>
            <span>{g.device}</span>
          </span>
        ))}
      </div>
      {lights.map((l) => tile(l.id, tileInfo(l), l))}
      {hasRamCard && tile(RAM_CARD, ramCard)}
    </div>
  );
});
