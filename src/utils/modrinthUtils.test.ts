import { describe, expect, it } from 'vitest';
import type { ModrinthVersionInfo } from '@/api/types/modrinth';
import {
  formatModrinthDownloads,
  formatModrinthFileSize,
  normalizeModrinthLoader,
  pickBestModrinthVersion,
  versionTypeLabelKey,
} from './modrinthUtils';

const makeVersion = (
  id: string,
  versionType: string,
  datePublished: string,
  gameVersions: string[] = ['1.20.1'],
  loaders: string[] = ['fabric'],
  hasFile = true,
): ModrinthVersionInfo => ({
  id,
  projectId: 'P1',
  name: id,
  versionNumber: id,
  versionType,
  gameVersions,
  loaders,
  datePublished,
  file: hasFile
    ? { url: 'https://cdn.modrinth.com/x.jar', filename: `${id}.jar`, primary: true, size: 100, sha1: null, sha512: null }
    : null,
  dependencies: [],
});

describe('modrinthUtils', () => {
  it('normalizes PascalCase and lowercase loader types', () => {
    expect(normalizeModrinthLoader('Fabric')).toBe('fabric');
    expect(normalizeModrinthLoader('NeoForge')).toBe('neoforge');
    expect(normalizeModrinthLoader('forge')).toBe('forge');
    expect(normalizeModrinthLoader('Vanilla')).toBe('all');
    expect(normalizeModrinthLoader(null)).toBe('all');
  });

  it('formats download counts and file sizes compactly', () => {
    expect(formatModrinthDownloads(532)).toBe('532');
    expect(formatModrinthDownloads(12500)).toBe('12.5K');
    expect(formatModrinthDownloads(340000000)).toBe('340M');
    expect(formatModrinthDownloads(1500000000)).toBe('1.5B');
    expect(formatModrinthDownloads(-5)).toBe('0');
    expect(formatModrinthFileSize(2 * 1024 * 1024)).toBe('2.0 MB');
    expect(formatModrinthFileSize(512 * 1024)).toBe('512 KB');
    expect(formatModrinthFileSize(0)).toBe('');
  });

  it('picks release over newer prerelease and respects loader/game version', () => {
    const list = [
      makeVersion('alpha-new', 'alpha', '2026-05-01T00:00:00Z'),
      makeVersion('beta-mid', 'beta', '2026-04-01T00:00:00Z'),
      makeVersion('rel-old', 'release', '2025-01-01T00:00:00Z'),
      makeVersion('rel-new', 'release', '2025-06-01T00:00:00Z'),
      makeVersion('rel-other-loader', 'release', '2026-06-01T00:00:00Z', ['1.20.1'], ['forge']),
      makeVersion('rel-no-file', 'release', '2026-07-01T00:00:00Z', ['1.20.1'], ['fabric'], false),
    ];
    expect(pickBestModrinthVersion(list, '1.20.1', 'fabric')?.id).toBe('rel-new');
    expect(pickBestModrinthVersion(list, '1.20.1', 'forge')?.id).toBe('rel-other-loader');
    expect(pickBestModrinthVersion(list, '1.19.2', 'fabric')).toBeNull();
    expect(pickBestModrinthVersion([], '1.20.1', 'fabric')).toBeNull();
  });

  it('maps version types to label keys', () => {
    expect(versionTypeLabelKey('Release')).toBe('release');
    expect(versionTypeLabelKey('beta')).toBe('beta');
    expect(versionTypeLabelKey('alpha')).toBe('alpha');
    expect(versionTypeLabelKey('unknown')).toBe('other');
  });
});
