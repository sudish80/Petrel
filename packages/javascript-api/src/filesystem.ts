import { invoke } from "./bridge.js";

/**
 * Filesystem plugin commands.
 *
 * Payload/result shapes match `plugins/filesystem/src/lib.rs`. All paths are
 * relative to the plugin's configured base directory and never escape it.
 */

export interface ReadTextFileResult {
  content: string;
}

export interface WriteTextFileResult {
  ok: boolean;
}

export interface ExistsResult {
  exists: boolean;
}

export interface MkdirResult {
  ok: boolean;
}

export interface ListDirResult {
  entries: string[];
}

export interface RemoveFileResult {
  ok: boolean;
}

/** Read a UTF-8 text file. `fs:read_text_file` */
export function readTextFile(path: string): Promise<ReadTextFileResult> {
  return invoke<ReadTextFileResult>("fs:read_text_file", { path });
}

/** Write a UTF-8 text file (creating parent directories as needed). `fs:write_text_file` */
export function writeTextFile(path: string, content: string): Promise<WriteTextFileResult> {
  return invoke<WriteTextFileResult>("fs:write_text_file", { path, content });
}

/** Check whether a path exists. `fs:exists` */
export function exists(path: string): Promise<ExistsResult> {
  return invoke<ExistsResult>("fs:exists", { path });
}

/** Recursively create a directory. `fs:mkdir` */
export function mkdir(path: string): Promise<MkdirResult> {
  return invoke<MkdirResult>("fs:mkdir", { path });
}

/** List directory entries (defaults to the base directory). `fs:list_dir` */
export function listDir(path?: string): Promise<ListDirResult> {
  return invoke<ListDirResult>("fs:list_dir", path !== undefined ? { path } : {});
}

/** Remove a file. `fs:remove_file` */
export function removeFile(path: string): Promise<RemoveFileResult> {
  return invoke<RemoveFileResult>("fs:remove_file", { path });
}
