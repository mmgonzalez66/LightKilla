// Lectura del CHANGELOG.md y lógica de "Novedades". Sin dependencias de React.
export interface ChangelogSection {
  title: "Novedades" | "Mejoras" | "Correcciones" | string;
  items: string[];
}
export interface ChangelogEntry {
  version: string;
  date: string | null;
  sections: ChangelogSection[];
}

export const LAST_SEEN_KEY = "lightkilla.lastSeenVersion";

const VERSION_RE = /^##\s+\[?v?(\d+\.\d+\.\d+)\]?(?:\s+-\s+(\S+))?\s*$/;

export function parseChangelog(md: string): ChangelogEntry[] {
  const entries: ChangelogEntry[] = [];
  let entry: ChangelogEntry | null = null;
  let section: ChangelogSection | null = null;
  let last: string[] | null = null;
  for (const raw of String(md ?? "").split(/\r?\n/)) {
    const line = raw.trimEnd();
    const v = VERSION_RE.exec(line);
    if (v) {
      entry = { version: v[1], date: v[2] ?? null, sections: [] };
      entries.push(entry);
      section = null;
      last = null;
    } else if (/^##\s/.test(line)) {
      entry = null; // otra sección de nivel 2 (p. ej. [Sin publicar])
      section = null;
    } else if (entry && /^###\s+/.test(line)) {
      section = { title: line.replace(/^###\s+/, "").trim(), items: [] };
      entry.sections.push(section);
      last = null;
    } else if (entry && section) {
      const b = /^\s*[-*]\s+(.*\S)\s*$/.exec(line);
      if (b) {
        section.items.push(b[1]);
        last = section.items;
      } else if (last && /^\s+\S/.test(line)) {
        last[last.length - 1] += " " + line.trim(); // continuación de un punto
      } else {
        last = null;
      }
    }
  }
  return entries
    .map((e) => ({ ...e, sections: e.sections.filter((s) => s.items.length > 0) }))
    .sort((a, b) => compareVersions(b.version, a.version));
}

function parts(v: string): number[] {
  const m = /^v?(\d+)(?:\.(\d+))?(?:\.(\d+))?/.exec(String(v ?? "").trim());
  return m ? [Number(m[1]), Number(m[2] ?? 0), Number(m[3] ?? 0)] : [0, 0, 0];
}

export function compareVersions(a: string, b: string): number {
  const pa = parts(a);
  const pb = parts(b);
  for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] < pb[i] ? -1 : 1;
  return 0;
}

export function entriesSince(entries: ChangelogEntry[], lastSeen: string | null, current: string): ChangelogEntry[] {
  if (!lastSeen) return [];
  return entries.filter((e) => compareVersions(e.version, lastSeen) > 0 && compareVersions(e.version, current) <= 0);
}

type Store = Pick<Storage, "getItem" | "setItem">;

export function markSeen(storage: Store, current: string): void {
  try {
    storage.setItem(LAST_SEEN_KEY, current);
  } catch {
    /* almacenamiento no disponible */
  }
}

/** ¿Hay una versión instalada sin ver? Se pregunta antes de cargar CHANGELOG.md, que va en un
 *  fragmento aparte. Como whatsNewToShow, una instalación nueva queda marcada como vista. */
export function hasUnseenVersion(storage: Store, current: string): boolean {
  let stored: string | null = null;
  try {
    stored = storage.getItem(LAST_SEEN_KEY);
  } catch {
    return false;
  }
  if (!stored) {
    markSeen(storage, current); // instalación nueva: no hay cambios que contar
    return false;
  }
  return compareVersions(stored, current) < 0;
}

/** Entradas a mostrar al arrancar. El llamador debe llamar a markSeen al cerrar. */
export function whatsNewToShow(storage: Store, entries: ChangelogEntry[], current: string): ChangelogEntry[] {
  let stored: string | null = null;
  try {
    stored = storage.getItem(LAST_SEEN_KEY);
  } catch {
    return [];
  }
  if (!stored) {
    markSeen(storage, current); // instalación nueva: no hay cambios que contar
    return [];
  }
  return compareVersions(stored, current) < 0 ? entriesSince(entries, stored, current) : [];
}

/** La 0.1.0 no anotaba la versión vista: quien viene de ella parecería una instalación nueva y no vería
 *  las novedades. Se la reconoce por la marca que deja `storedTheme` (theme.ts) al arrancar, así que hay
 *  que llamar a esto antes. */
export function markFrom010(storage: Store): void {
  try {
    if (!storage.getItem(LAST_SEEN_KEY) && storage.getItem("lightkilla.themeMigrated")) markSeen(storage, "0.1.0");
  } catch {
    /* almacenamiento no disponible */
  }
}
