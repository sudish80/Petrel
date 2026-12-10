import { invoke } from "./bridge.js";

/**
 * Clipboard plugin commands.
 *
 * Payload/result shapes match `plugins/clipboard/src/lib.rs`. The plugin
 * must be registered and its permissions granted by the host app.
 */

export interface ReadTextResult {
  text: string;
}

export interface WriteTextResult {
  ok: boolean;
}

/** Read the system clipboard as text. `clipboard:read_text` */
export function readText(): Promise<ReadTextResult> {
  return invoke<ReadTextResult>("clipboard:read_text");
}

/** Replace the system clipboard contents with text. `clipboard:write_text` */
export function writeText(text: string): Promise<WriteTextResult> {
  return invoke<WriteTextResult>("clipboard:write_text", { text });
}
