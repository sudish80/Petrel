import { invoke } from "./bridge.js";

/**
 * Dialog plugin commands.
 *
 * Payload/result shapes match `plugins/dialog/src/lib.rs`. The plugin
 * must be registered and its permissions granted by the host app.
 */

export interface MessageResult {
  ok: boolean;
}

export interface ConfirmResult {
  confirmed: boolean;
}

export interface DialogOptions {
  title?: string;
  message: string;
}

/** Show an informational dialog. Resolves when dismissed. `dialog:message` */
export function message(options: DialogOptions): Promise<MessageResult> {
  return invoke<MessageResult>("dialog:message", options);
}

/** Show a yes/no confirmation dialog. `dialog:confirm` */
export function confirm(options: DialogOptions): Promise<ConfirmResult> {
  return invoke<ConfirmResult>("dialog:confirm", options);
}
