import type { InvokeOptions } from '@tauri-apps/api/core';
import { invokeRust } from './client';
import type { ModrinthVersionInfo } from './types/modrinth';
import type {
  InstalledModrinthContent,
  ModrinthContentKind,
} from './types/modrinthContent';

export const invokeGetModrinthContentVersions = async (
  projectId: string,
  gameVersion?: string,
  loader?: string,
  options?: InvokeOptions,
): Promise<ModrinthVersionInfo[]> => {
  const normalizedLoader = (loader || '').trim().toLowerCase();
  return await invokeRust(
    'get_modrinth_content_versions',
    {
      projectId,
      gameVersion: gameVersion?.trim() || null,
      loader:
        !normalizedLoader || normalizedLoader === 'all' ? null : normalizedLoader,
    },
    options,
  );
};

export const invokeInstallModrinthContent = async (
  params: {
    gameName: string;
    versionId: string;
    kind: ModrinthContentKind;
  },
  options?: InvokeOptions,
): Promise<InstalledModrinthContent> => {
  return await invokeRust(
    'install_modrinth_content',
    {
      gameName: params.gameName,
      versionId: params.versionId,
      kind: params.kind,
    },
    options,
  );
};

export const invokeGetInstalledModrinthContent = async (
  gameName: string,
  options?: InvokeOptions,
): Promise<InstalledModrinthContent[]> => {
  return await invokeRust('get_installed_modrinth_content', { gameName }, options);
};

export const invokeUninstallModrinthContent = async (
  params: {
    gameName: string;
    kind: ModrinthContentKind;
    projectId: string;
  },
  options?: InvokeOptions,
): Promise<void> => {
  await invokeRust(
    'uninstall_modrinth_content',
    {
      gameName: params.gameName,
      kind: params.kind,
      projectId: params.projectId,
    },
    options,
  );
};
