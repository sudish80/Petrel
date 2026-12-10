/**
 * Low-level bridge access to the Petrel runtime.
 *
 * The runtime injects `window.__petrel__` into every WebView. Keeping the
 * bridge plumbing here (instead of in `index.ts`) avoids circular imports
 * between the index module and the per-domain modules (app, window, ...).
 */

export interface Bridge {
  invoke(command: string, payload?: unknown): Promise<unknown>;
  listen(name: string, cb: (detail: unknown) => void): void;
}

function bridge(): Bridge {
  const b = (window as any).__petrel__;
  if (!b) {
    throw new Error("Petrel bridge not found: is this page running inside a Petrel WebView?");
  }
  return b as Bridge;
}

/** Invoke a runtime or plugin command. */
export function invoke<T = unknown>(command: string, payload?: unknown): Promise<T> {
  return bridge().invoke(command, payload) as Promise<T>;
}

/** Subscribe to an event emitted by the runtime. */
export function listen(name: string, cb: (detail: unknown) => void): void {
  bridge().listen(name, cb);
}
