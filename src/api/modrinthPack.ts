import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { InvokeOptions } from '@tauri-apps/api/core';
import { invokeRust } from './client';
import type {
  LocalPackSummary,
  ModrinthPackProgress,
  ModrinthPackVersion,
} from './types/modrinthPack';

export const invokeGetModrinthPackVersions = async (
  projectId: string,
  gameVersion?: string,
  loader?: string,
  options?: InvokeOptions,
): Promise<ModrinthPackVersion[]> => {
  const normalizedLoader = (loader || '').trim().toLowerCase();
  return await invokeRust(
    'get_modrinth_pack_versions',
    {
      projectId,
      gameVersion: gameVersion?.trim() || null,
      loader:
        !normalizedLoader || normalizedLoader === 'all' ? null : normalizedLoader,
    },
    options,
  );
};

export const invokeInspectLocalModpack = async (
  filePath: string,
  options?: InvokeOptions,
): Promise<LocalPackSummary> => {
  return await invokeRust('inspect_local_modpack', { filePath }, options);
};

export const invokeInstallModrinthPackFromVersion = async (
  params: {
    versionId: string;
    gameName: string;
    loaderVersion?: string;
  },
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust(
    'install_modrinth_pack_from_version',
    {
      versionId: params.versionId,
      gameName: params.gameName,
      loaderVersion: params.loaderVersion?.trim() || null,
    },
    options,
  );
};

export const invokeInstallLocalModpack = async (
  params: {
    filePath: string;
    gameName: string;
    loaderVersion?: string;
  },
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust(
    'install_local_modpack',
    {
      filePath: params.filePath,
      gameName: params.gameName,
      loaderVersion: params.loaderVersion?.trim() || null,
    },
    options,
  );
};

export const invokeCancelModrinthPackInstall = async (
  taskId: string,
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust('cancel_modrinth_pack_install', { taskId }, options);
};

export const listenModrinthPackProgress = (
  handler: (progress: ModrinthPackProgress) => void,
): Promise<UnlistenFn> => {
  return listen<ModrinthPackProgress>('modrinth-pack-progress', (event) => {
    handler(event.payload);
  });
};
