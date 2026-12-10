import { invoke } from "./bridge.js";

export interface SystemInfo {
  os: string;
  arch: string;
  logicalCpus: number;
  totalRamBytes: number;
  availableRamBytes: number;
}

export function info(): Promise<SystemInfo> {
  return invoke<SystemInfo>("system:info");
}
