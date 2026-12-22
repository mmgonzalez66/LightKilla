import type { ComponentProps } from "react";

/** Botón de algo que tarda. Mientras dura (`working`) lo enseña y no lo repite, pero no se desactiva
 *  (`disabled`): perdería el foco. */
export function BusyButton({ working, doing, onClick, children, ...rest }: ComponentProps<"button"> & { working: boolean; doing: string }) {
  return (
    <button {...rest} onClick={working ? undefined : onClick} aria-disabled={working} aria-busy={working}>
      {working && <span className="spinner" aria-hidden="true" />}
      {working ? doing : children}
    </button>
  );
}
