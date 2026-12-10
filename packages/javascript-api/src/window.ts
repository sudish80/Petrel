import { invoke } from "./bridge.js";

/**
 * Window management commands.
 *
 * NOTE: creating windows from the frontend (`window:create`) is NOT
 * implemented in the runtime — windows are created host-side via
 * `Runtime::create_window` in Rust. A frontend `window:create` command is
 * planned but not yet available, so no wrapper is declared for it.
 */

export function close(label: string): Promise<void> {
  return invoke<void>("window:close", { label });
}

export function minimize(label: string): Promise<void> {
  return invoke<void>("window:minimize", { label });
}

export function maximize(label: string): Promise<void> {
  return invoke<void>("window:maximize", { label });
}

export function setTitle(label: string, title: string): Promise<void> {
  return invoke<void>("window:set_title", { label, title });
}

export function isMaximized(label: string): Promise<boolean> {
  return invoke<boolean>("window:is_maximized", { label });
}
