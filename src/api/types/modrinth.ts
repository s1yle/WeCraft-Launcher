export type ModrinthSortIndex = 'relevance' | 'downloads' | 'newest' | 'updated';

export type ModrinthLoaderFilter = 'fabric' | 'forge' | 'neoforge' | 'quilt' | 'all';

export interface ModrinthSearchProject {
  projectId: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  categories: string[];
  clientSide: string;
  serverSide: string;
  dateModified: string;
}

export interface ModrinthSearchResult {
  totalHits: number;
  limit: number;
  offset: number;
  hits: ModrinthSearchProject[];
}

export interface ModrinthFileInfo {
  url: string;
  filename: string;
  primary: boolean;
  size: number;
  sha1: string | null;
  sha512: string | null;
}

export interface ModrinthDependencyInfo {
  projectId: string | null;
  versionId: string | null;
  dependencyType: string;
}

export interface ModrinthVersionInfo {
  id: string;
  projectId: string;
  name: string;
  versionNumber: string;
  versionType: string;
  gameVersions: string[];
  loaders: string[];
  datePublished: string;
  file: ModrinthFileInfo | null;
  dependencies: ModrinthDependencyInfo[];
}

export interface InstalledModrinthMod {
  projectId: string;
  versionId: string;
  filename: string;
  sha512: string | null;
  name: string | null;
  installedAt: number;
  versionNumber?: string | null;
  versionType?: string | null;
  datePublished?: string | null;
}

export interface ModrinthModUpdateInfo {
  projectId: string;
  currentVersionId: string;
  currentFilename: string;
  currentName: string | null;
  currentVersionNumber: string | null;
  latestVersionId: string;
  latestVersionNumber: string;
  latestVersionType: string;
  latestName: string;
  latestFilename: string;
  latestFileSize: number;
  latestDatePublished: string;
}

export interface ModrinthModUpdateFailure {
  projectId: string;
  filename: string;
  message: string;
}

export interface ModrinthModUpdateCheckResult {
  checked: number;
  upToDate: number;
  failed: number;
  updates: ModrinthModUpdateInfo[];
  errors: ModrinthModUpdateFailure[];
}

export interface ModrinthUpdateProgress {
  taskId: string;
  gameName: string;
  status: ModrinthInstallStatus;
  percent: number;
  stage: string;
  currentFile: string | null;
  currentIndex: number;
  totalCount: number;
  updatedProjects: string[];
  failedProjects: string[];
  message: string;
}

export type ModrinthInstallStatus = 'running' | 'completed' | 'error' | 'cancelled';

export interface ModrinthInstallProgress {
  taskId: string;
  gameName: string;
  status: ModrinthInstallStatus;
  percent: number;
  stage: string;
  currentFile: string | null;
  currentIndex: number;
  totalCount: number;
  installedCount: number;
  skippedCount: number;
  message: string;
  installedProjects: string[];
}
