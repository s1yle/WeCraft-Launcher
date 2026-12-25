import { InvokeOptions } from '@tauri-apps/api/core';
import { invokeRust } from './client';
import type {
  ContentImportSummary,
  ModEntry,
  ResourcePackEntry,
  WorldBackupInfo,
  WorldEntry,
} from './types/content';

export const invokeListGameMods = async (
  gameName: string,
  options?: InvokeOptions,
): Promise<ModEntry[]> => {
  return invokeRust('list_game_mods', { gameName }, options);
};

export const invokeSetGameModEnabled = async (
  gameName: string,
  fileName: string,
  enabled: boolean,
  options?: InvokeOptions,
): Promise<ModEntry[]> => {
  return invokeRust('set_game_mod_enabled', { gameName, fileName, enabled }, options);
};

export const invokeImportGameMods = async (
  gameName: string,
  sourcePaths: string[],
  options?: InvokeOptions,
): Promise<ContentImportSummary> => {
  return invokeRust('import_game_mods', { gameName, sourcePaths }, options);
};

export const invokeDeleteGameMod = async (
  gameName: string,
  fileName: string,
  options?: InvokeOptions,
): Promise<ModEntry[]> => {
  return invokeRust('delete_game_mod', { gameName, fileName }, options);
};

export const invokeListResourcePacks = async (
  gameName: string,
  options?: InvokeOptions,
): Promise<ResourcePackEntry[]> => {
  return invokeRust('list_resource_packs', { gameName }, options);
};

export const invokeSetResourcePackEnabled = async (
  gameName: string,
  fileName: string,
  enabled: boolean,
  options?: InvokeOptions,
): Promise<ResourcePackEntry[]> => {
  return invokeRust('set_resource_pack_enabled', { gameName, fileName, enabled }, options);
};

export const invokeImportResourcePacks = async (
  gameName: string,
  sourcePaths: string[],
  options?: InvokeOptions,
): Promise<ContentImportSummary> => {
  return invokeRust('import_resource_packs', { gameName, sourcePaths }, options);
};

export const invokeDeleteResourcePack = async (
  gameName: string,
  fileName: string,
  options?: InvokeOptions,
): Promise<ResourcePackEntry[]> => {
  return invokeRust('delete_resource_pack', { gameName, fileName }, options);
};

export const invokeListGameWorlds = async (
  gameName: string,
  options?: InvokeOptions,
): Promise<WorldEntry[]> => {
  return invokeRust('list_game_worlds', { gameName }, options);
};

export const invokeBackupGameWorld = async (
  gameName: string,
  folderName: string,
  options?: InvokeOptions,
): Promise<WorldBackupInfo> => {
  return invokeRust('backup_game_world', { gameName, folderName }, options);
};

export const invokeDeleteGameWorld = async (
  gameName: string,
  folderName: string,
  options?: InvokeOptions,
): Promise<WorldEntry[]> => {
  return invokeRust('delete_game_world', { gameName, folderName }, options);
};
