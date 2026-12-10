import { invoke } from "./bridge.js";

/**
 * Shortcut plugin commands.
 *
 * Payload/result shapes match `plugins/shortcut/src/lib.rs`. This is an
 * application-local accelerator registry (validated and normalized by
 * the plugin); it does not register OS-global hotkeys. The plugin must
 * be registered and its permissions granted by the host app.
 */

export interface RegisterResult {
  ok: boolean;
  accelerator: string;
}

export interface UnregisterResult {
  ok: boolean;
  accelerator: string;
}

export interface Shortcut {
  accelerator: string;
  action: string;
}

export interface ListResult {
  shortcuts: Shortcut[];
}

/** Register an accelerator for an action id. `shortcut:register` */
export function register(accelerator: string, action: string): Promise<RegisterResult> {
  return invoke<RegisterResult>("shortcut:register", { accelerator, action });
}

/** Remove a registered accelerator. `shortcut:unregister` */
export function unregister(accelerator: string): Promise<UnregisterResult> {
  return invoke<UnregisterResult>("shortcut:unregister", { accelerator });
}

/** List current accelerator bindings. `shortcut:list` */
export function list(): Promise<ListResult> {
  return invoke<ListResult>("shortcut:list");
}
