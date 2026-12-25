export interface LoaderVersionLike {
  version: string;
  stable: boolean;
}

export function pickDefaultLoaderVersion<T extends LoaderVersionLike>(
  versions: readonly T[],
  currentVersion?: string | null,
): string | null {
  if (versions.length === 0) return null;
  if (currentVersion && versions.some((v) => v.version === currentVersion)) {
    return currentVersion;
  }
  return (versions.find((v) => v.stable) ?? versions[0]).version;
}

export function isAutoInstallSupportedLoader(type: string | null | undefined): boolean {
  return type === null || type === undefined || type === 'Vanilla' || type === 'Fabric';
}
