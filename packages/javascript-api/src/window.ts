import { invoke } from "./bridge.js";

/**
 * Window management commands.
 */

export interface CreateWindowOptions {
  label: string;
  html: string;
  title?: string;
  width?: number;
  height?: number;
}

export interface CreateWindowResult {
  queued: boolean;
  label: string;
}

/**
 * Queue a new window for creation by the host event loop. Resolves as
 * soon as the request is queued — not when the window exists. Creation
 * failures are reported to the host's stderr.
 */
export function create(options: CreateWindowOptions): Promise<CreateWindowResult> {
  return invoke<CreateWindowResult>("window:create", options);
}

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
