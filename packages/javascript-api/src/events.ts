import { listen } from "./bridge.js";

export type EventHandler<T = unknown> = (detail: T) => void;

/**
 * Subscribe to an event emitted by the runtime.
 *
 * Events are runtime → frontend only; there is no frontend-to-runtime
 * `emit` command in the current bridge.
 */
export function on<T = unknown>(name: string, handler: EventHandler<T>): void {
  listen(name, (detail) => handler(detail as T));
}
