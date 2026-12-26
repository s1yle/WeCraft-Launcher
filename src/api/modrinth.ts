import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { InvokeOptions } from '@tauri-apps/api/core';
import { invokeRust } from './client';
import type {
  ModrinthInstallProgress,
  ModrinthLoaderFilter,
  ModrinthSearchResult,
  ModrinthSortIndex,
  ModrinthVersionInfo,
  InstalledModrinthMod,
  ModrinthModUpdateCheckResult,
  ModrinthUpdateProgress,
} from './types/modrinth';

const normalizeLoader = (loader?: ModrinthLoaderFilter | string | null): string | undefined => {
  const value = (loader || '').trim().toLowerCase();
  return !value || value === 'all' ? undefined : value;
};

export const invokeSearchModrinthProjects = async (
  params: {
    query?: string;
    gameVersion?: string;
    loader?: ModrinthLoaderFilter | string;
    projectType?: string;
    sort?: ModrinthSortIndex;
    limit?: number;
    offset?: number;
  },
  options?: InvokeOptions,
): Promise<ModrinthSearchResult> => {
  return await invokeRust(
    'search_modrinth_projects',
    {
      query: params.query ?? null,
      gameVersion: params.gameVersion || null,
      loader: normalizeLoader(params.loader) ?? null,
      projectType: params.projectType || 'mod',
      sort: params.sort || 'relevance',
      limit: params.limit ?? 24,
      offset: params.offset ?? 0,
    },
    options,
  );
};

export const invokeGetModrinthProjectVersions = async (
  projectId: string,
  gameVersion?: string,
  loader?: ModrinthLoaderFilter | string,
  options?: InvokeOptions,
): Promise<ModrinthVersionInfo[]> => {
  return await invokeRust(
    'get_modrinth_project_versions',
    {
      projectId,
      gameVersion: gameVersion || null,
      loader: normalizeLoader(loader) ?? null,
    },
    options,
  );
};

export const invokeFetchModrinthIcon = async (
  url: string,
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust('fetch_modrinth_icon', { url }, options);
};

export const invokeGetInstalledModrinthMods = async (
  gameName: string,
  options?: InvokeOptions,
): Promise<InstalledModrinthMod[]> => {
  return await invokeRust('get_installed_modrinth_mods', { gameName }, options);
};

export const invokeInstallModrinthVersion = async (
  params: {
    gameName: string;
    versionId: string;
    gameVersion?: string;
    loader?: ModrinthLoaderFilter | string;
    includeOptional?: boolean;
  },
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust(
    'install_modrinth_version',
    {
      gameName: params.gameName,
      versionId: params.versionId,
      gameVersion: params.gameVersion || null,
      loader: normalizeLoader(params.loader) ?? null,
      includeOptional: params.includeOptional ?? false,
    },
    options,
  );
};

export const invokeCancelModrinthInstall = async (
  taskId: string,
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust('cancel_modrinth_install', { taskId }, options);
};

export const listenModrinthInstallProgress = (
  handler: (progress: ModrinthInstallProgress) => void,
): Promise<UnlistenFn> => {
  return listen<ModrinthInstallProgress>('modrinth-install-progress', (event) => {
    handler(event.payload);
  });
};

export const invokeCheckModrinthModUpdates = async (
  params: {
    gameName: string;
    gameVersion?: string;
    loader?: ModrinthLoaderFilter | string;
  },
  options?: InvokeOptions,
): Promise<ModrinthModUpdateCheckResult> => {
  return await invokeRust(
    'check_modrinth_mod_updates',
    {
      gameName: params.gameName,
      gameVersion: params.gameVersion?.trim() || null,
      loader: normalizeLoader(params.loader) ?? null,
    },
    options,
  );
};

export const invokeUpdateModrinthMods = async (
  params: {
    gameName: string;
    projectIds: string[];
    gameVersion?: string;
    loader?: ModrinthLoaderFilter | string;
  },
  options?: InvokeOptions,
): Promise<string> => {
  return await invokeRust(
    'update_modrinth_mods',
    {
      gameName: params.gameName,
      projectIds: params.projectIds,
      gameVersion: params.gameVersion?.trim() || null,
      loader: normalizeLoader(params.loader) ?? null,
    },
    options,
  );
};

export const listenModrinthUpdateProgress = (
  handler: (progress: ModrinthUpdateProgress) => void,
): Promise<UnlistenFn> => {
  return listen<ModrinthUpdateProgress>('modrinth-update-progress', (event) => {
    handler(event.payload);
  });
};
