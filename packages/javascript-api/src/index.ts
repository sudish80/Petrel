/**
 * @petrel/js — the Petrel frontend bridge.
 *
 * Talks to the Rust runtime through the `window.__petrel__` bridge
 * injected by the runtime. In non-Petrel contexts the bridge is absent
 * and functions reject with a clear error.
 */

export { invoke, listen } from "./bridge.js";
export type { Bridge } from "./bridge.js";

export * as app from "./app.js";
export * as windowApi from "./window.js";
export * as events from "./events.js";
export * as system from "./system.js";
export * as plugin from "./plugins.js";
export * as filesystem from "./filesystem.js";
export * as clipboard from "./clipboard.js";
export * as dialog from "./dialog.js";
export * as processApi from "./process.js";
export * as notification from "./notification.js";
export * as shortcut from "./shortcut.js";
