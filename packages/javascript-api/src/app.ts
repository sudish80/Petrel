import { invoke } from "./bridge.js";

export interface AppManifest {
  name: string;
  version: string;
  identifier: string;
  description?: string;
  authors: string[];
}

export function manifest(): Promise<AppManifest> {
  return invoke<AppManifest>("app:manifest");
}

/** Exit the application with the given exit code. */
export function exit(code = 0): Promise<void> {
  return invoke<void>("app:exit", { code });
}

export function version(): Promise<string> {
  return invoke<string>("app:version");
}
