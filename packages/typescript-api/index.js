// Re-export the runtime bridge implementation from @petrel/js so the typed
// surface declared in index.d.ts shares a single source of truth.
export { invoke, listen, app, events, system, filesystem, clipboard, dialog, notification, shortcut } from "@petrel/js";
export { windowApi as window } from "@petrel/js";
export { plugin as plugins } from "@petrel/js";
export { processApi as process } from "@petrel/js";
