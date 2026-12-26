import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { confirm } from '@tauri-apps/plugin-dialog';
import {
  Search,
  Download,
  X,
  Loader2,
  RefreshCw,
  Layers,
  Trash2,
} from 'lucide-react';
import {
  Page,
  PageSection,
  SettingsPanel,
  Selector,
  VersionBadge,
  IconButton,
  Skeleton,
  EmptyState,
  useNotification,
  type SelectorOption,
} from '@/components/common';
import Popup from '@/components/Popup';
import type { DropDownOption } from '@/components/common/DropDown';
import { useGameStore } from '@/stores/gameStore';
import { invokeSearchModrinthProjects, invokeFetchModrinthIcon } from '@/api/modrinth';
import {
  invokeGetModrinthContentVersions,
  invokeInstallModrinthContent,
  invokeGetInstalledModrinthContent,
  invokeUninstallModrinthContent,
} from '@/api/modrinthContent';
import type {
  ModrinthSearchProject,
  ModrinthSearchResult,
  ModrinthSortIndex,
  ModrinthVersionInfo,
} from '@/api/types/modrinth';
import type {
  InstalledModrinthContent,
  ModrinthContentKind,
} from '@/api/types/modrinthContent';
import {
  formatModrinthDownloads,
  formatModrinthFileSize,
  pickBestModrinthVersion,
  versionTypeLabelKey,
} from '@/utils/modrinthUtils';
import { getErrorMessage } from '@/utils/errorUtils';

const PAGE_SIZE = 24;
const iconCache = new Map<string, string>();

const btnPrimaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-primary) text-white text-xs font-medium hover:bg-(--color-primary-hover) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const btnSecondaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-surface-active) text-(--color-text-primary) text-xs hover:bg-(--color-surface-hover) border border-(--color-border) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const inputClass =
  'px-3 py-1.5 bg-(--color-input) border border-(--color-border) rounded text-xs text-(--color-text-primary) placeholder:text-(--color-text-tertiary) focus:outline-none focus:ring-2 focus:ring-(--color-primary)';

const versionBadgeColorType = (type: string): string => {
  switch (versionTypeLabelKey(type)) {
    case 'release':
      return 'release';
    case 'beta':
      return 'snapshot';
    case 'alpha':
      return 'old_alpha';
    default:
      return 'snapshot';
  }
};

const ContentIcon: React.FC<{ url: string | null; title: string }> = ({ url, title }) => {
  const [src, setSrc] = useState<string | null>(url && iconCache.has(url) ? iconCache.get(url)! : null);

  useEffect(() => {
    let active = true;
    if (!url) {
      setSrc(null);
      return;
    }
    const cached = iconCache.get(url);
    if (cached) {
      setSrc(cached);
      return;
    }
    setSrc(null);
    invokeFetchModrinthIcon(url)
      .then((dataUri) => {
        if (iconCache.size > 300) iconCache.clear();
        iconCache.set(url, dataUri);
        if (active) setSrc(dataUri);
      })
      .catch(() => {
        if (active) setSrc(null);
      });
    return () => {
      active = false;
    };
  }, [url]);

  if (src) {
    return (
      <img
        src={src}
        alt={title}
        className="w-11 h-11 rounded-lg object-cover shrink-0 bg-(--color-surface-active)"
      />
    );
  }
  return (
    <div className="w-11 h-11 rounded-lg shrink-0 bg-(--color-primary-bg) text-(--color-primary) flex items-center justify-center text-base font-semibold">
      {title.slice(0, 1).toUpperCase()}
    </div>
  );
};

const DownloadResource: React.FC = () => {
  const { t } = useTranslation();
  const { success, error: notifyError } = useNotification();
  const [searchParams] = useSearchParams();

  const games = useGameStore((s) => s.games);
  const storeSelectedId = useGameStore((s) => s.selectedGameId);
  const setStoreSelectedGame = useGameStore((s) => s.setSelectedGame);
  const refreshGames = useGameStore((s) => s.refresh);

  const initialKind: ModrinthContentKind =
    searchParams.get('kind') === 'shader' ? 'shader' : 'resourcepack';
  const [kind, setKind] = useState<ModrinthContentKind>(initialKind);

  const [targetGameName, setTargetGameName] = useState<string>('');
  const [gameVersion, setGameVersion] = useState<string>('');
  const [shaderCategory, setShaderCategory] = useState<string>('all');

  const [searchInput, setSearchInput] = useState('');
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<ModrinthSortIndex>('downloads');
  const [result, setResult] = useState<ModrinthSearchResult | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);

  const [installed, setInstalled] = useState<InstalledModrinthContent[]>([]);
  const [installingKey, setInstallingKey] = useState<string | null>(null);
  const [uninstallingKey, setUninstallingKey] = useState<string | null>(null);
  const [quickInstalling, setQuickInstalling] = useState<Record<string, boolean>>({});
  const [modal, setModal] = useState<{
    project: ModrinthSearchProject;
    versions: ModrinthVersionInfo[];
    loading: boolean;
  } | null>(null);

  const initialAppliedRef = useRef(false);

  useEffect(() => {
    if (games.length === 0) {
      refreshGames().catch(() => {});
    }
  }, [games.length, refreshGames]);

  useEffect(() => {
    if (initialAppliedRef.current || games.length === 0) return;
    initialAppliedRef.current = true;
    const paramGame = searchParams.get('game');
    const byParam = paramGame
      ? games.find((g) => g.name === paramGame || g.id === paramGame)
      : undefined;
    const byStore = storeSelectedId ? games.find((g) => g.id === storeSelectedId) : undefined;
    const initial = byParam || byStore || games[0];
    setTargetGameName(initial.name);
    setGameVersion(initial.version_id);
  }, [games, searchParams, storeSelectedId]);

  const kindOptions: SelectorOption<ModrinthContentKind>[] = useMemo(
    () => [
      { value: 'resourcepack', label: t('modrinthContent.kindResourcepack') },
      { value: 'shader', label: t('modrinthContent.kindShader') },
    ],
    [t],
  );

  const shaderCategoryOptions: DropDownOption[] = useMemo(
    () => [
      { id: 'all', label: t('modrinth.loaderAll') },
      { id: 'iris', label: 'Iris' },
      { id: 'optifine', label: 'OptiFine' },
    ],
    [t],
  );

  const sortOptions: SelectorOption<ModrinthSortIndex>[] = useMemo(
    () => [
      { value: 'downloads', label: t('modrinth.sortDownloads') },
      { value: 'relevance', label: t('modrinth.sortRelevance') },
      { value: 'updated', label: t('modrinth.sortUpdated') },
      { value: 'newest', label: t('modrinth.sortNewest') },
    ],
    [t],
  );

  const instanceOptions: DropDownOption[] = useMemo(
    () => [
      { id: '', label: t('modrinth.noInstanceSelected') },
      ...games.map((g) => ({
        id: g.name,
        label: `${g.name} (${g.version_id} · ${g.loader_type})`,
      })),
    ],
    [games, t],
  );

  const effectiveLoader = kind === 'shader' ? shaderCategory : 'all';

  const handleSelectInstance = useCallback(
    (gameName: string) => {
      setTargetGameName(gameName);
      const g = games.find((x) => x.name === gameName);
      if (g) {
        setGameVersion(g.version_id);
        setStoreSelectedGame(g.id);
      }
    },
    [games, setStoreSelectedGame],
  );

  const refreshInstalled = useCallback(async () => {
    if (!targetGameName) {
      setInstalled([]);
      return;
    }
    try {
      setInstalled(await invokeGetInstalledModrinthContent(targetGameName));
    } catch {
      setInstalled([]);
    }
  }, [targetGameName]);

  useEffect(() => {
    void refreshInstalled();
  }, [refreshInstalled]);

  const installedKeySet = useMemo(() => {
    const set = new Set<string>();
    for (const item of installed) {
      set.add(`${item.kind}:${item.projectId}`);
    }
    return set;
  }, [installed]);

  const doSearch = useCallback(async () => {
    setSearching(true);
    setSearchError(null);
    try {
      const res = await invokeSearchModrinthProjects({
        query: query.trim() || undefined,
        gameVersion: gameVersion.trim() || undefined,
        loader: effectiveLoader,
        projectType: kind,
        sort,
        limit: PAGE_SIZE,
        offset: 0,
      });
      setResult(res);
    } catch (e) {
      setSearchError(getErrorMessage(e));
      setResult(null);
    } finally {
      setSearching(false);
    }
  }, [query, gameVersion, effectiveLoader, kind, sort]);

  useEffect(() => {
    doSearch();
  }, [doSearch]);

  const installVersion = useCallback(
    async (project: ModrinthSearchProject, version: ModrinthVersionInfo) => {
      if (!targetGameName) {
        notifyError(t('modrinth.selectInstanceFirst'));
        return;
      }
      const key = `${project.projectId}:${version.id}`;
      setInstallingKey(key);
      try {
        const entry = await invokeInstallModrinthContent({
          gameName: targetGameName,
          versionId: version.id,
          kind,
        });
        success(
          t('modrinthContent.installSuccess'),
          `${project.title} · ${version.versionNumber || entry.versionNumber}`,
        );
        setModal(null);
        await refreshInstalled();
      } catch (e) {
        notifyError(t('modrinthContent.installFailed'), getErrorMessage(e));
      } finally {
        setInstallingKey(null);
      }
    },
    [targetGameName, kind, notifyError, success, t, refreshInstalled],
  );

  const handleQuickInstall = useCallback(
    async (project: ModrinthSearchProject) => {
      if (!targetGameName) {
        notifyError(t('modrinth.selectInstanceFirst'));
        return;
      }
      setQuickInstalling((prev) => ({ ...prev, [project.projectId]: true }));
      try {
        const versions = await invokeGetModrinthContentVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          effectiveLoader,
        );
        const best = pickBestModrinthVersion(versions, gameVersion.trim() || undefined, undefined);
        if (!best) {
          notifyError(
            t('modrinth.noCompatibleVersion'),
            `${project.title} · ${gameVersion || t('modrinth.allGameVersions')}`,
          );
          return;
        }
        await installVersion(project, best);
      } catch (e) {
        notifyError(t('modrinthContent.loadVersionsFailed'), getErrorMessage(e));
      } finally {
        setQuickInstalling((prev) => ({ ...prev, [project.projectId]: false }));
      }
    },
    [targetGameName, gameVersion, effectiveLoader, installVersion, notifyError, t],
  );

  const handleOpenVersions = useCallback(
    async (project: ModrinthSearchProject) => {
      setModal({ project, versions: [], loading: true });
      try {
        const versions = await invokeGetModrinthContentVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          effectiveLoader,
        );
        setModal((prev) =>
          prev && prev.project.projectId === project.projectId
            ? { ...prev, versions, loading: false }
            : prev,
        );
      } catch (e) {
        setModal(null);
        notifyError(t('modrinthContent.loadVersionsFailed'), getErrorMessage(e));
      }
    },
    [gameVersion, effectiveLoader, notifyError, t],
  );

  const handleUninstall = useCallback(
    async (entry: InstalledModrinthContent) => {
      if (!targetGameName) return;
      const ok = await confirm(
        t('modrinthContent.uninstallConfirmMsg', { name: entry.name || entry.filename }),
        {
          title: t('modrinthContent.uninstallConfirmTitle'),
          kind: 'warning',
        },
      );
      if (!ok) return;
      const key = `${entry.kind}:${entry.projectId}`;
      setUninstallingKey(key);
      try {
        await invokeUninstallModrinthContent({
          gameName: targetGameName,
          kind: entry.kind,
          projectId: entry.projectId,
        });
        success(t('modrinthContent.uninstallSuccess'), entry.name || entry.filename);
        await refreshInstalled();
      } catch (e) {
        notifyError(t('modrinthContent.uninstallFailed'), getErrorMessage(e));
      } finally {
        setUninstallingKey(null);
      }
    },
    [targetGameName, notifyError, success, t, refreshInstalled],
  );

  const resultsLabel =
    result && !searchError
      ? `${t('modrinthContent.resultsPanelTitle')} (${result.totalHits})`
      : t('modrinthContent.resultsPanelTitle');

  const selectedKindLabel =
    kind === 'shader' ? t('modrinthContent.kindShader') : t('modrinthContent.kindResourcepack');

  return (
    <Page className="overflow-y-auto p-6 max-w-5xl mx-auto">
      <PageSection className="flex flex-wrap items-start justify-between gap-4 mb-5">
        <div>
          <h1 className="text-xl font-semibold text-(--color-text-primary)">
            {t('modrinthContent.pageTitle')}
          </h1>
          <p className="text-xs text-(--color-text-secondary) mt-1">
            {t('modrinthContent.pageSubtitle')}
          </p>
        </div>
        <div className="flex items-center gap-2 text-xs text-(--color-text-tertiary)">
          <span>{t('modrinthContent.installedCount', { total: installed.length })}</span>
          <IconButton
            icon={RefreshCw}
            variant="ghost"
            size="sm"
            iconSize={16}
            label={t('common.refresh', '刷新')}
            onClick={() => {
              void refreshInstalled();
              void doSearch();
            }}
          />
        </div>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinthContent.configPanelTitle')} gap={4}>
          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.DropDown
                label={t('modrinth.targetInstance')}
                options={instanceOptions}
                value={instanceOptions.find((o) => o.id === targetGameName) ?? instanceOptions[0]}
                onSelect={(opt) => handleSelectInstance(opt.id)}
                showSearch
                searchPlaceholder={t('modrinth.targetInstance')}
              />
            </SettingsPanel.Item>
          </PageSection>

          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row label={t('modrinthContent.kindLabel')}>
                <Selector
                  options={kindOptions}
                  value={kind}
                  onChange={(v) => setKind(v)}
                  className="w-full max-w-xs"
                />
              </SettingsPanel.Row>
            </SettingsPanel.Item>
          </PageSection>

          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Input
                label={t('modrinth.mcVersion')}
                value={gameVersion}
                onChange={setGameVersion}
                placeholder="1.20.1"
              />
            </SettingsPanel.Item>
          </PageSection>

          {kind === 'shader' && (
            <PageSection>
              <SettingsPanel.Item>
                <SettingsPanel.DropDown
                  label={t('modrinthContent.shaderLoaderLabel')}
                  options={shaderCategoryOptions}
                  value={shaderCategoryOptions.find((o) => o.id === shaderCategory)}
                  onSelect={(opt) => setShaderCategory(opt.id)}
                />
              </SettingsPanel.Item>
            </PageSection>
          )}
        </SettingsPanel>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinth.searchPanelTitle')} gap={4}>
          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row
                label={t('modrinth.searchLabel')}
                description={t('modrinthContent.searchHint')}
              >
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    setQuery(searchInput);
                  }}
                  className="flex items-center gap-2 flex-wrap justify-end"
                >
                  <input
                    type="text"
                    value={searchInput}
                    onChange={(e) => setSearchInput(e.target.value)}
                    placeholder={
                      kind === 'shader'
                        ? t('modrinthContent.shaderSearchPlaceholder')
                        : t('modrinthContent.resourcepackSearchPlaceholder')
                    }
                    className={`${inputClass} w-72 max-w-full`}
                  />
                  {searchInput && (
                    <IconButton
                      icon={X}
                      variant="ghost"
                      size="sm"
                      iconSize={14}
                      label={t('modrinth.clearSearch')}
                      onClick={() => {
                        setSearchInput('');
                        setQuery('');
                      }}
                    />
                  )}
                  <button type="submit" disabled={searching} className={btnPrimaryClass}>
                    {searching ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <Search className="w-3.5 h-3.5" />
                    )}
                    {t('modrinth.searchButton')}
                  </button>
                </form>
              </SettingsPanel.Row>
            </SettingsPanel.Item>
          </PageSection>

          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row label={t('modrinth.sortLabel')}>
                <Selector
                  options={sortOptions}
                  value={sort}
                  onChange={setSort}
                  className="w-full max-w-md"
                />
              </SettingsPanel.Row>
            </SettingsPanel.Item>
          </PageSection>
        </SettingsPanel>
      </PageSection>

      {targetGameName && installed.length > 0 && (
        <PageSection>
          <SettingsPanel label={t('modrinthContent.installedPanelTitle', { total: installed.length })} overflowHidden={false}>
            <div className="divide-y divide-(--color-border)">
              {installed.map((entry) => {
                const key = `${entry.kind}:${entry.projectId}`;
                const isBusy = uninstallingKey === key;
                return (
                  <PageSection key={key}>
                    <SettingsPanel.Item hoverable className="py-3">
                      <div className="flex items-center gap-3">
                        <VersionBadge
                          type={entry.kind === 'shader' ? 'snapshot' : 'release'}
                          label={
                            entry.kind === 'shader'
                              ? t('modrinthContent.kindShader')
                              : t('modrinthContent.kindResourcepack')
                          }
                          size="sm"
                        />
                        <div className="flex-1 min-w-0">
                          <div className="text-sm text-(--color-text-primary) truncate">
                            {entry.name || entry.filename}
                          </div>
                          <div className="text-xs text-(--color-text-tertiary) truncate">
                            {entry.filename}
                            {entry.versionNumber ? ` · ${entry.versionNumber}` : ''}
                          </div>
                        </div>
                        <button
                          type="button"
                          disabled={isBusy}
                          onClick={() => handleUninstall(entry)}
                          className={btnSecondaryClass}
                        >
                          {isBusy ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Trash2 className="w-3.5 h-3.5" />
                          )}
                          {t('modrinthContent.uninstallBtn')}
                        </button>
                      </div>
                    </SettingsPanel.Item>
                  </PageSection>
                );
              })}
            </div>
          </SettingsPanel>
        </PageSection>
      )}

      <PageSection>
        <SettingsPanel label={resultsLabel} overflowHidden={false}>
          {searchError ? (
            <SettingsPanel.Item>
              <EmptyState
                icon="error"
                title={t('modrinth.searchFailedTitle')}
                description={searchError}
                action={{ label: t('common.retry', '重试'), onClick: () => doSearch() }}
              />
            </SettingsPanel.Item>
          ) : searching && !result ? (
            <SettingsPanel.Item className="py-5">
              <Skeleton.Card count={4} />
            </SettingsPanel.Item>
          ) : result && result.hits.length === 0 ? (
            <SettingsPanel.Item>
              <EmptyState
                icon="search"
                title={t('modrinthContent.noResultsTitle', { kind: selectedKindLabel })}
                description={t('modrinth.noResultsDesc')}
              />
            </SettingsPanel.Item>
          ) : (
            <div className="divide-y divide-(--color-border)">
              {result?.hits.map((project) => {
                const busy = Boolean(quickInstalling[project.projectId]);
                const installedEntry = installedKeySet.has(`${kind}:${project.projectId}`);
                const tags = project.categories
                  .filter((c) => !['minecraft', 'mod'].includes(c.toLowerCase()))
                  .slice(0, 3);
                return (
                  <PageSection key={project.projectId}>
                    <SettingsPanel.Item hoverable className="py-3.5">
                      <div className="flex items-center gap-4">
                        <ContentIcon url={project.iconUrl} title={project.title} />
                        <div className="flex-1 min-w-0 space-y-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-sm font-medium text-(--color-text-primary) truncate">
                              {project.title}
                            </span>
                            {installedEntry && (
                              <VersionBadge
                                type="release"
                                label={t('modrinth.installedBadge')}
                                size="sm"
                              />
                            )}
                            {tags.map((tag) => (
                              <VersionBadge key={tag} type="snapshot" label={tag} size="sm" />
                            ))}
                          </div>
                          <p className="text-xs text-(--color-text-secondary) line-clamp-2">
                            {project.description}
                          </p>
                          <div className="text-xs text-(--color-text-tertiary) flex items-center gap-3 flex-wrap">
                            <span>{t('modrinth.byAuthor', { author: project.author })}</span>
                            <span>
                              {t('modrinthContent.downloadsCount', {
                                count: formatModrinthDownloads(project.downloads),
                              })}
                            </span>
                          </div>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            type="button"
                            disabled={busy || Boolean(installingKey)}
                            onClick={() => handleOpenVersions(project)}
                            className={btnSecondaryClass}
                          >
                            <Layers className="w-3.5 h-3.5" />
                            {t('modrinth.chooseVersion')}
                          </button>
                          <button
                            type="button"
                            disabled={busy || Boolean(installingKey)}
                            onClick={() => handleQuickInstall(project)}
                            className={btnPrimaryClass}
                          >
                            {busy ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : installedEntry ? (
                              <RefreshCw className="w-3.5 h-3.5" />
                            ) : (
                              <Download className="w-3.5 h-3.5" />
                            )}
                            {installedEntry ? t('modrinth.reinstallOrChange') : t('modrinth.installNow')}
                          </button>
                        </div>
                      </div>
                    </SettingsPanel.Item>
                  </PageSection>
                );
              })}
            </div>
          )}
        </SettingsPanel>
      </PageSection>

      <Popup
        isOpen={modal !== null}
        onClose={() => setModal(null)}
        title={modal ? `${modal.project.title} · ${t('modrinth.chooseVersion')}` : ''}
        size="lg"
      >
        {modal?.loading ? (
          <div className="py-4">
            <Skeleton.List count={4} />
          </div>
        ) : modal && modal.versions.length === 0 ? (
          <EmptyState
            icon="search"
            title={t('modrinthContent.noVersionsTitle')}
            description={t('modrinth.noCompatibleVersion')}
            className="py-8"
          />
        ) : (
          <div className="divide-y divide-(--color-border) max-h-[60vh] overflow-y-auto">
            {modal?.versions.map((v) => {
              const installing = installingKey === `${modal.project.projectId}:${v.id}`;
              return (
                <div key={v.id} className="py-3 flex items-center gap-3">
                  <div className="flex-1 min-w-0 space-y-1">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="text-sm font-medium text-(--color-text-primary)">
                        {v.name || v.versionNumber}
                      </span>
                      <VersionBadge
                        type={versionBadgeColorType(v.versionType)}
                        label={t(`modrinth.versionType.${versionTypeLabelKey(v.versionType)}`, v.versionType)}
                        size="sm"
                      />
                      {v.loaders.slice(0, 3).map((l) => (
                        <VersionBadge key={l} type="snapshot" label={l} size="sm" />
                      ))}
                    </div>
                    <div className="text-xs text-(--color-text-tertiary) flex items-center gap-3 flex-wrap">
                      <span>
                        MC: {v.gameVersions.slice(0, 4).join(', ') || '-'}
                        {v.gameVersions.length > 4 ? ' …' : ''}
                      </span>
                      {v.file && <span>{formatModrinthFileSize(v.file.size) || '-'}</span>}
                      <span>{v.versionNumber}</span>
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={!v.file || Boolean(installingKey)}
                    onClick={() => installVersion(modal.project, v)}
                    className={btnPrimaryClass}
                  >
                    {installing ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <Download className="w-3.5 h-3.5" />
                    )}
                    {t('modrinth.installVersionBtn')}
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </Popup>
    </Page>
  );
};

export default DownloadResource;
