import { invoke } from "./bridge.js";

export interface PluginInfo {
  name: string;
  version: string;
  state: string;
}

export function list(): Promise<PluginInfo[]> {
  return invoke<PluginInfo[]>("plugin:list");
}
