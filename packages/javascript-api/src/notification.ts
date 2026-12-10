import { invoke } from "./bridge.js";

/**
 * Notification plugin commands.
 *
 * Payload/result shapes match `plugins/notification/src/lib.rs`. The
 * plugin must be registered and its permission granted by the host app.
 */

export interface SendResult {
  ok: boolean;
}

export interface SendOptions {
  title?: string;
  body: string;
}

/** Show a desktop notification. `notification:send` */
export function send(options: SendOptions): Promise<SendResult> {
  return invoke<SendResult>("notification:send", options);
}
