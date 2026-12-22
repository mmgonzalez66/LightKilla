export type SettingsSectionId = "apariencia" | "luces" | "actualizaciones" | "acerca";
export interface SettingsSection { id: SettingsSectionId; label: string; description: string }

export const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  { id: "apariencia", label: "Apariencia", description: "Tema y aspecto de la aplicación" },
  { id: "luces", label: "Luces", description: "Luces ocultas y memoria RAM" },
  { id: "actualizaciones", label: "Actualizaciones", description: "Versión y actualizaciones automáticas" },
  { id: "acerca", label: "Acerca de", description: "Versión, novedades, autor y dónde se guarda cada cosa" },
];

export const DEFAULT_SECTION: SettingsSectionId = "apariencia";
export const SECTION_STORAGE_KEY = "lightkilla.settingsSection";

/** Convierte cualquier valor en un id de sección válido. */
export function normalizeSection(v: unknown): SettingsSectionId {
  if (typeof v !== "string") return DEFAULT_SECTION;
  const s = v.trim().toLowerCase();
  return SETTINGS_SECTIONS.find((x) => x.id === s)?.id ?? DEFAULT_SECTION;
}

/** Sección siguiente/anterior, con vuelta en los extremos. */
export function stepSection(current: SettingsSectionId, dir: 1 | -1): SettingsSectionId {
  const n = SETTINGS_SECTIONS.length;
  const i = SETTINGS_SECTIONS.findIndex((x) => x.id === normalizeSection(current));
  return SETTINGS_SECTIONS[(i + dir + n) % n].id;
}
