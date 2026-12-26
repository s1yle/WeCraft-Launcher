import type { ModrinthLoaderFilter, ModrinthVersionInfo } from '@/api/types/modrinth';

export const normalizeModrinthLoader = (loaderType?: string | null): ModrinthLoaderFilter => {
  const value = (loaderType || '').trim().toLowerCase();
  switch (value) {
    case 'fabric':
      return 'fabric';
    case 'forge':
      return 'forge';
    case 'neoforge':
      return 'neoforge';
    case 'quilt':
      return 'quilt';
    default:
      return 'all';
  }
};

export const formatModrinthDownloads = (downloads: number): string => {
  if (!Number.isFinite(downloads) || downloads < 0) return '0';
  const trimZero = (s: string) => s.replace(/\.0$/, '');
  if (downloads >= 1_000_000_000) return `${trimZero((downloads / 1_000_000_000).toFixed(1))}B`;
  if (downloads >= 1_000_000) return `${trimZero((downloads / 1_000_000).toFixed(1))}M`;
  if (downloads >= 1_000) return `${trimZero((downloads / 1_000).toFixed(downloads >= 100_000 ? 0 : 1))}K`;
  return String(Math.floor(downloads));
};

export const formatModrinthFileSize = (size: number): string => {
  if (!Number.isFinite(size) || size <= 0) return '';
  if (size >= 1024 * 1024) return `${(size / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(size / 1024))} KB`;
};

const versionTypeRank = (type: string): number => {
  switch (type.toLowerCase()) {
    case 'release':
      return 3;
    case 'beta':
      return 2;
    case 'alpha':
      return 1;
    default:
      return 0;
  }
};

const timestampOf = (iso: string): number => {
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? 0 : ms;
};

const matchesGameAndLoader = (
  v: ModrinthVersionInfo,
  gameVersion?: string,
  loader?: ModrinthLoaderFilter | string,
): boolean => {
  if (!v.file) return false;
  const gv = (gameVersion || '').trim();
  if (gv && v.gameVersions.length > 0 && !v.gameVersions.includes(gv)) return false;
  const l = normalizeModrinthLoader(loader === 'all' ? '' : loader);
  if (l !== 'all' && v.loaders.length > 0 && !v.loaders.map((x) => x.toLowerCase()).includes(l)) {
    return false;
  }
  return true;
};

export const pickBestModrinthVersion = (
  versions: ModrinthVersionInfo[],
  gameVersion?: string,
  loader?: ModrinthLoaderFilter | string,
): ModrinthVersionInfo | null => {
  const candidates = versions.filter((v) => matchesGameAndLoader(v, gameVersion, loader));
  if (candidates.length === 0) return null;
  return [...candidates].sort((a, b) => {
    const rankDiff = versionTypeRank(b.versionType) - versionTypeRank(a.versionType);
    if (rankDiff !== 0) return rankDiff;
    return timestampOf(b.datePublished) - timestampOf(a.datePublished);
  })[0];
};

export const versionTypeLabelKey = (type: string): string => {
  switch (type.toLowerCase()) {
    case 'release':
      return 'release';
    case 'beta':
      return 'beta';
    case 'alpha':
      return 'alpha';
    default:
      return 'other';
  }
};
