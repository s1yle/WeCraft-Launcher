import type { ModrinthInstallStatus } from './modrinth';

export interface PackVersionFileInfo {
  url: string;
  filename: string;
  size: number;
  sha1: string | null;
  sha512: string | null;
}

export interface ModrinthPackVersion {
  id: string;
  projectId: string;
  name: string;
  versionNumber: string;
  versionType: string;
  gameVersions: string[];
  loaders: string[];
  datePublished: string;
  file: PackVersionFileInfo | null;
}

export interface LocalPackSummary {
  suggestedName: string;
  packName: string;
  packVersionId: string;
  mcVersion: string;
  loader: string;
  loaderVersion: string | null;
  fileCount: number;
  totalDownloadBytes: number;
  overridesBytes: number;
}

export type ModrinthPackInstallStatus = ModrinthInstallStatus;

export interface ModrinthPackProgress {
  taskId: string;
  gameName: string;
  packName: string;
  status: ModrinthPackInstallStatus;
  percent: number;
  stage: string;
  currentFile: string | null;
  currentIndex: number;
  totalCount: number;
  message: string;
}
