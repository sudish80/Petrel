/**
 * Type definitions for the public Petrel JavaScript API.
 *
 * Only commands implemented by the runtime bridge are declared. Planned but
 * not-yet-implemented surfaces (database, updater) are intentionally
 * omitted; see the notes at the bottom of this file.
 */

export interface Bridge {
  invoke<T = unknown>(command: string, payload?: unknown): Promise<T>;
  listen(name: string, cb: (detail: unknown) => void): void;
}

declare global {
  interface Window {
    __petrel__?: Bridge;
    __petrel_resolve__?: (json: string) => void;
  }
}

/** Permission strings advertised by the runtime and its plugins. */
export type Permission =
  | "fs:read_text_file"
  | "fs:write_text_file"
  | "fs:exists"
  | "fs:mkdir"
  | "fs:list_dir"
  | "fs:remove_file"
  | "clipboard:read_text"
  | "clipboard:write_text"
  | "dialog:message"
  | "dialog:confirm"
  | "process:run"
  | "process:spawn"
  | "process:kill"
  | "notification:send"
  | "shortcut:register"
  | "shortcut:unregister"
  | "shortcut:list"
  | string;

export interface CapabilitySet {
  permissions: Permission[];
  scopes?: Array<{ type: "fs" | "exec"; allow: string[]; deny?: string[] }>;
  description?: string;
}

/** Invoke a runtime or plugin command. */
export function invoke<T = unknown>(command: string, payload?: unknown): Promise<T>;

/** Subscribe to an event emitted by the runtime. */
export function listen(name: string, cb: (detail: unknown) => void): void;

export namespace app {
  interface Manifest {
    name: string;
    version: string;
    identifier: string;
    description?: string;
    authors: string[];
  }
  function manifest(): Promise<Manifest>;
  function version(): Promise<string>;
  /** Exit the application with the given exit code. */
  function exit(code?: number): Promise<void>;
}

export namespace window {
  interface CreateOptions {
    label: string;
    html: string;
    title?: string;
    width?: number;
    height?: number;
  }
  interface CreateResult {
    queued: boolean;
    label: string;
  }

  /** Queue a new window; resolves when queued, not when created. */
  function create(options: CreateOptions): Promise<CreateResult>;
  function close(label: string): Promise<void>;
  function minimize(label: string): Promise<void>;
  function maximize(label: string): Promise<void>;
  function setTitle(label: string, title: string): Promise<void>;
  function isMaximized(label: string): Promise<boolean>;
}

export namespace filesystem {
  interface ReadTextFileResult { content: string }
  interface WriteTextFileResult { ok: boolean }
  interface ExistsResult { exists: boolean }
  interface MkdirResult { ok: boolean }
  interface ListDirResult { entries: string[] }
  interface RemoveFileResult { ok: boolean }

  function readTextFile(path: string): Promise<ReadTextFileResult>;
  function writeTextFile(path: string, content: string): Promise<WriteTextFileResult>;
  function exists(path: string): Promise<ExistsResult>;
  function mkdir(path: string): Promise<MkdirResult>;
  function listDir(path?: string): Promise<ListDirResult>;
  function removeFile(path: string): Promise<RemoveFileResult>;
}

export namespace clipboard {
  interface ReadTextResult { text: string }
  interface WriteTextResult { ok: boolean }

  function readText(): Promise<ReadTextResult>;
  function writeText(text: string): Promise<WriteTextResult>;
}

export namespace dialog {
  interface MessageResult { ok: boolean }
  interface ConfirmResult { confirmed: boolean }
  interface Options {
    title?: string;
    message: string;
  }

  function message(options: Options): Promise<MessageResult>;
  function confirm(options: Options): Promise<ConfirmResult>;
}

export namespace process {
  interface RunResult {
    exitCode: number | null;
    stdout: string;
    stderr: string;
  }
  interface SpawnResult { id: number }
  interface KillResult { ok: boolean }

  function run(program: string, args?: string[]): Promise<RunResult>;
  function spawn(program: string, args?: string[]): Promise<SpawnResult>;
  function kill(id: number): Promise<KillResult>;
}

export namespace notification {
  interface SendResult { ok: boolean }
  interface SendOptions {
    title?: string;
    body: string;
  }

  function send(options: SendOptions): Promise<SendResult>;
}

export namespace shortcut {
  interface RegisterResult {
    ok: boolean;
    accelerator: string;
  }
  interface UnregisterResult {
    ok: boolean;
    accelerator: string;
  }
  interface Shortcut {
    accelerator: string;
    action: string;
  }
  interface ListResult { shortcuts: Shortcut[] }

  function register(accelerator: string, action: string): Promise<RegisterResult>;
  function unregister(accelerator: string): Promise<UnregisterResult>;
  function list(): Promise<ListResult>;
}

export namespace system {
  interface Info {
    os: string;
    arch: string;
    logicalCpus: number;
    totalRamBytes: number;
    availableRamBytes: number;
  }
  function info(): Promise<Info>;
}

export namespace events {
  type Handler<T = unknown> = (detail: T) => void;
  function on<T = unknown>(name: string, handler: Handler<T>): void;
  // NOTE: `emit` is absent — events travel runtime → frontend only; there is
  // no frontend-to-runtime emit command in the current bridge.
}

export namespace plugins {
  interface Info { name: string; version: string; state: string }
  function list(): Promise<Info[]>;
}

/*
 * Planned-only surfaces — NOT implemented by the runtime bridge; declarations
 * are intentionally withheld until the commands exist:
 *  - database     (open / execute / query)
 *  - updater      (check / install — feed checking exists in the CLI only)
 */
