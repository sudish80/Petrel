import { invoke } from "./bridge.js";

/**
 * Process plugin commands.
 *
 * Payload/result shapes match `plugins/process/src/lib.rs`. Execution is
 * permission-gated twice: the host app must grant `process:*`, and the
 * plugin only runs programs on its configured allowlist (deny-all by
 * default). The plugin must be registered by the host app.
 */

export interface RunResult {
  exitCode: number | null;
  stdout: string;
  stderr: string;
}

export interface SpawnResult {
  id: number;
}

export interface KillResult {
  ok: boolean;
}

/** Run a program to completion, capturing output. `process:run` */
export function run(program: string, args?: string[]): Promise<RunResult> {
  return invoke<RunResult>("process:run", args !== undefined ? { program, args } : { program });
}

/** Spawn a managed child process. `process:spawn` */
export function spawn(program: string, args?: string[]): Promise<SpawnResult> {
  return invoke<SpawnResult>("process:spawn", args !== undefined ? { program, args } : { program });
}

/** Terminate a spawned process. `process:kill` */
export function kill(id: number): Promise<KillResult> {
  return invoke<KillResult>("process:kill", { id });
}
