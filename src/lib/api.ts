import { invoke } from "@tauri-apps/api/core";
import type { ApplyResult, Change, State, UpdateInfo } from "./types";

export const getState = () => invoke<State>("get_state");

/** Escribe en los aparatos y devuelve cómo han quedado: puede haber errores de unos y no de otros. */
export const applyLooks = (changes: Change[]) => invoke<ApplyResult>("apply_looks", { changes });

/** Puede tardar: espera a que la RAM esté libre. Mientras tanto se puede pedir cualquier otra cosa. */
export const readRam = () => invoke<ApplyResult>("read_ram");

/** Sin nombre, vuelve el de serie. */
export const renameLight = (id: string, name: string) => invoke<State>("rename_light", { id, name });

export const hideLight = (id: string, hidden: boolean) => invoke<State>("hide_light", { id, hidden });

/** Abre https://pawnio.eu en el navegador. */
export const openDriverSite = () => invoke<void>("open_driver_site");

/* Actualizaciones: las hace un servicio de Windows y aquí solo se piden. Lo que salga mal en él
   llega en `error`; se rechaza si no ha podido empezar o no se sabe cómo ha acabado. */
export const getUpdate = () => invoke<UpdateInfo>("get_update");
/** Lo mismo que la tarea de Windows: mira y, con las automáticas, instala. */
export const refreshUpdate = () => invoke<UpdateInfo>("refresh_update");
export const checkUpdate = () => invoke<UpdateInfo>("check_update");
export const installUpdate = () => invoke<UpdateInfo>("install_update");
export const setAutoUpdate = (on: boolean) => invoke<UpdateInfo>("set_auto_update", { on });

/** Cierra la app y abre la versión recién instalada. */
export const restartApp = () => invoke<void>("restart_app");
