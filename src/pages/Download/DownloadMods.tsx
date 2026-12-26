import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import {
  Search,
  Download,
  X,
  Loader2,
  Check,
  RefreshCw,
  Layers,
  Package,
  AlertCircle,
  ChevronDown,
} from 'lucide-react';
import { Page, PageSection, ProgressBar, EmptyState, useNotification } from '@/components/common';
import { useGameStore } from '@/stores/gameStore';
import {
  invokeSearchModrinthProjects,
  invokeGetModrinthProjectVersions,
  invokeFetchModrinthIcon,
  invokeGetInstalledModrinthMods,
  invokeInstallModrinthVersion,
  invokeCancelModrinthInstall,
  listenModrinthInstallProgress,
} from '@/api/modrinth';
import type {
  InstalledModrinthMod,
  ModrinthLoaderFilter,
  ModrinthSearchProject,
  ModrinthSearchResult,
  ModrinthSortIndex,
  ModrinthVersionInfo,
  ModrinthInstallProgress,
} from '@/api/types/modrinth';
import {
  formatModrinthDownloads,
  formatModrinthFileSize,
  normalizeModrinthLoader,
  pickBestModrinthVersion,
  versionTypeLabelKey,
} from '@/utils/modrinthUtils';
import { getErrorMessage } from '@/utils/errorUtils';

const PAGE_SIZE = 24;
const iconCache = new Map<string, string>();
const NON_LOADER_TAGS = new Set([
  'fabric', 'forge', 'neoforge', 'quilt', 'optifine', 'iris', 'vanilla',
  'liteloader', 'rift', 'folia', 'bukkit', 'spigot', 'paper', 'purpur',
]);

const loaderLabel = (l: ModrinthLoaderFilter, t: (k: string) => string): string => {
  switch (l) {
    case 'fabric':
      return 'Fabric';
    case 'forge':
      return 'Forge';
    case 'neoforge':
      return 'NeoForge';
    case 'quilt':
      return 'Quilt';
    default:
      return t('modrinth.loaderAll');
  }
};

const ModIcon: React.FC<{ url: string | null; title: string }> = ({ url, title }) => {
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
    return <img src={src} alt={title} className="w-14 h-14 rounded-xl object-cover shrink-0 bg-(--color-surface-hover)" />;
  }
  return (
    <div className="w-14 h-14 rounded-xl shrink-0 bg-(--color-primary-bg) text-(--color-primary) flex items-center justify-center text-xl font-bold">
      {title.slice(0, 1).toUpperCase()}
    </div>
  );
};

const DownloadMods: React.FC = () => {
  const { t } = useTranslation();
  const { success, error: notifyError, info } = useNotification();
  const [searchParams] = useSearchParams();

  const games = useGameStore((s) => s.games);
  const storeSelectedId = useGameStore((s) => s.selectedGameId);
  const setStoreSelectedGame = useGameStore((s) => s.setSelectedGame);
  const refreshGames = useGameStore((s) => s.refresh);

  const [targetGameName, setTargetGameName] = useState<string>('');
  const [gameVersion, setGameVersion] = useState<string>('');
  const [loader, setLoader] = useState<ModrinthLoaderFilter>('fabric');
  const [includeOptional, setIncludeOptional] = useState<boolean>(false);

  const [searchInput, setSearchInput] = useState('');
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<ModrinthSortIndex>('downloads');
  const [result, setResult] = useState<ModrinthSearchResult | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);

  const [installed, setInstalled] = useState<InstalledModrinthMod[]>([]);
  const [tasks, setTasks] = useState<Record<string, ModrinthInstallProgress>>({});
  const [quickInstalling, setQuickInstalling] = useState<Record<string, boolean>>({});
  const [modal, setModal] = useState<{
    project: ModrinthSearchProject;
    versions: ModrinthVersionInfo[];
    loading: boolean;
  } | null>(null);

  const terminalHandledRef = useRef<Set<string>>(new Set());
  const initialAppliedRef = useRef(false);

  const selectedGame = useMemo(
    () => games.find((g) => g.name === targetGameName) || null,
    [games, targetGameName],
  );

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
    setLoader(normalizeModrinthLoader(initial.loader_type));
  }, [games, searchParams, storeSelectedId]);

  const handleSelectInstance = useCallback(
    (gameName: string) => {
      setTargetGameName(gameName);
      const g = games.find((x) => x.name === gameName);
      if (g) {
        setGameVersion(g.version_id);
        setLoader(normalizeModrinthLoader(g.loader_type));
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
      const list = await invokeGetInstalledModrinthMods(targetGameName);
      setInstalled(list);
    } catch {
      setInstalled([]);
    }
  }, [targetGameName]);

  useEffect(() => {
    refreshInstalled();
  }, [refreshInstalled]);

  const installedByProject = useMemo(() => {
    const map = new Map<string, InstalledModrinthMod>();
    for (const item of installed) {
      if (!map.has(item.projectId)) map.set(item.projectId, item);
    }
    return map;
  }, [installed]);

  const activeTasks = useMemo(
    () =>
      Object.values(tasks)
        .filter((p) => p.gameName === targetGameName || !targetGameName)
        .sort((a, b) => Number(b.status === 'running') - Number(a.status === 'running')),
    [tasks, targetGameName],
  );

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listenModrinthInstallProgress((p) => {
      setTasks((prev) => ({ ...prev, [p.taskId]: p }));
      if (p.status !== 'running' && !terminalHandledRef.current.has(p.taskId)) {
        terminalHandledRef.current.add(p.taskId);
        if (p.status === 'completed') {
          success(t('modrinth.installSuccess'), p.message);
          refreshInstalled();
        } else if (p.status === 'cancelled') {
          info(t('modrinth.installCancelled'), p.message);
        } else {
          notifyError(t('modrinth.installFailed'), p.message);
        }
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [success, info, notifyError, t, refreshInstalled]);

  const doSearch = useCallback(async () => {
    setSearching(true);
    setSearchError(null);
    try {
      const res = await invokeSearchModrinthProjects({
        query: query.trim() || undefined,
        gameVersion: gameVersion.trim() || undefined,
        loader,
        projectType: 'mod',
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
  }, [query, gameVersion, loader, sort]);

  useEffect(() => {
    doSearch();
  }, [doSearch]);

  const startInstallTask = useCallback(
    async (versionId: string, projectId?: string) => {
      if (!targetGameName) {
        notifyError(t('modrinth.selectInstanceFirst'));
        return;
      }
      const taskId = await invokeInstallModrinthVersion({
        gameName: targetGameName,
        versionId,
        gameVersion: gameVersion.trim() || undefined,
        loader,
        includeOptional,
      });
      setTasks((prev) => ({
        ...prev,
        [taskId]: {
          taskId,
          gameName: targetGameName,
          status: 'running',
          percent: 2,
          stage: 'resolving',
          currentFile: null,
          currentIndex: 0,
          totalCount: 0,
          installedCount: 0,
          skippedCount: 0,
          message: t('modrinth.resolvingDeps'),
          installedProjects: projectId ? [projectId] : [],
        },
      }));
      setModal(null);
      success(t('modrinth.installStarted'), t('modrinth.installStartedHint'));
    },
    [targetGameName, gameVersion, loader, includeOptional, notifyError, success, t],
  );

  const handleQuickInstall = useCallback(
    async (project: ModrinthSearchProject) => {
      if (!targetGameName) {
        notifyError(t('modrinth.selectInstanceFirst'));
        return;
      }
      setQuickInstalling((prev) => ({ ...prev, [project.projectId]: true }));
      try {
        const versions = await invokeGetModrinthProjectVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          loader,
        );
        const best = pickBestModrinthVersion(versions, gameVersion.trim() || undefined, loader);
        if (!best) {
          notifyError(
            t('modrinth.noCompatibleVersion'),
            `${project.title} · ${gameVersion || '?'} · ${loaderLabel(loader, t)}`,
          );
          return;
        }
        await startInstallTask(best.id, project.projectId);
      } catch (e) {
        notifyError(t('modrinth.installFailed'), getErrorMessage(e));
      } finally {
        setQuickInstalling((prev) => ({ ...prev, [project.projectId]: false }));
      }
    },
    [targetGameName, gameVersion, loader, startInstallTask, notifyError, t],
  );

  const handleOpenVersions = useCallback(
    async (project: ModrinthSearchProject) => {
      setModal({ project, versions: [], loading: true });
      try {
        const versions = await invokeGetModrinthProjectVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          loader,
        );
        setModal((prev) =>
          prev && prev.project.projectId === project.projectId ? { ...prev, versions, loading: false } : prev,
        );
      } catch (e) {
        setModal(null);
        notifyError(t('modrinth.loadVersionsFailed'), getErrorMessage(e));
      }
    },
    [gameVersion, loader, notifyError, t],
  );

  const handleCancelTask = useCallback(
    async (taskId: string) => {
      try {
        await invokeCancelModrinthInstall(taskId);
      } catch (e) {
        notifyError(t('modrinth.cancelFailed'), getErrorMessage(e));
      }
    },
    [notifyError, t],
  );

  const handleDismissTask = useCallback((taskId: string) => {
    setTasks((prev) => {
      const next = { ...prev };
      delete next[taskId];
      return next;
    });
  }, []);

  return (
    <Page className="p-6 space-y-5">
      <PageSection>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div>
            <h1 className="text-2xl font-bold text-(--color-text-primary)">{t('modrinth.pageTitle')}</h1>
            <p className="text-sm text-(--color-text-secondary) mt-1">{t('modrinth.pageSubtitle')}</p>
          </div>
          <div className="flex items-center gap-2 text-xs text-(--color-text-tertiary)">
            <span>{t('modrinth.installedViaModrinth', { total: installed.length })}</span>
            <button
              type="button"
              onClick={() => refreshInstalled()}
              className="p-1.5 rounded-lg hover:bg-(--color-surface-hover) transition-colors cursor-pointer"
              title={t('common.refresh', '刷新')}
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <div className="mt-4 grid grid-cols-1 md:grid-cols-12 gap-3">
          <div className="md:col-span-5">
            <label className="block text-xs font-medium text-(--color-text-secondary) mb-1.5">
              {t('modrinth.targetInstance')}
            </label>
            <select
              value={targetGameName}
              onChange={(e) => handleSelectInstance(e.target.value)}
              className="w-full px-3 py-2 rounded-lg bg-(--color-surface) border border-(--color-border) text-sm text-(--color-text-primary) outline-none focus:border-(--color-primary)"
            >
              <option value="">{t('modrinth.noInstanceSelected')}</option>
              {games.map((g) => (
                <option key={g.id} value={g.name}>
                  {g.name} ({g.version_id} · {g.loader_type})
                </option>
              ))}
            </select>
          </div>
          <div className="md:col-span-4">
            <label className="block text-xs font-medium text-(--color-text-secondary) mb-1.5">
              {t('modrinth.mcVersion')}
            </label>
            <input
              type="text"
              value={gameVersion}
              onChange={(e) => setGameVersion(e.target.value)}
              placeholder="1.20.1"
              className="w-full px-3 py-2 rounded-lg bg-(--color-surface) border border-(--color-border) text-sm text-(--color-text-primary) outline-none focus:border-(--color-primary)"
            />
          </div>
          <div className="md:col-span-3">
            <label className="block text-xs font-medium text-(--color-text-secondary) mb-1.5">
              {t('modrinth.loaderFilter')}
            </label>
            <div className="relative">
              <select
                value={loader}
                onChange={(e) => setLoader(e.target.value as ModrinthLoaderFilter)}
                className="w-full appearance-none px-3 py-2 pr-8 rounded-lg bg-(--color-surface) border border-(--color-border) text-sm text-(--color-text-primary) outline-none focus:border-(--color-primary)"
              >
                {(['fabric', 'forge', 'neoforge', 'quilt', 'all'] as ModrinthLoaderFilter[]).map((l) => (
                  <option key={l} value={l}>
                    {loaderLabel(l, t)}
                  </option>
                ))}
              </select>
              <ChevronDown className="w-4 h-4 absolute right-2.5 top-1/2 -translate-y-1/2 pointer-events-none text-(--color-text-tertiary)" />
            </div>
          </div>
        </div>

        <form
          onSubmit={(e) => {
            e.preventDefault();
            setQuery(searchInput);
          }}
          className="mt-3 flex flex-wrap items-center gap-3"
        >
          <div className="relative flex-1 min-w-[220px]">
            <Search className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 text-(--color-text-tertiary)" />
            <input
              type="text"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
              placeholder={t('modrinth.searchPlaceholder')}
              className="w-full pl-9 pr-3 py-2.5 rounded-xl bg-(--color-surface) border border-(--color-border) text-sm text-(--color-text-primary) outline-none focus:border-(--color-primary)"
            />
          </div>
          <select
            value={sort}
            onChange={(e) => setSort(e.target.value as ModrinthSortIndex)}
            className="px-3 py-2.5 rounded-xl bg-(--color-surface) border border-(--color-border) text-sm text-(--color-text-primary) outline-none"
          >
            <option value="downloads">{t('modrinth.sortDownloads')}</option>
            <option value="relevance">{t('modrinth.sortRelevance')}</option>
            <option value="updated">{t('modrinth.sortUpdated')}</option>
            <option value="newest">{t('modrinth.sortNewest')}</option>
          </select>
          <label className="flex items-center gap-2 text-xs text-(--color-text-secondary) cursor-pointer select-none">
            <input
              type="checkbox"
              checked={includeOptional}
              onChange={(e) => setIncludeOptional(e.target.checked)}
              className="accent-(--color-primary)"
            />
            {t('modrinth.includeOptionalDeps')}
          </label>
          <button
            type="submit"
            disabled={searching}
            className="px-5 py-2.5 rounded-xl bg-(--color-primary) hover:bg-(--color-primary-hover) text-white text-sm font-medium transition-colors cursor-pointer disabled:opacity-60 flex items-center gap-2"
          >
            {searching ? <Loader2 className="w-4 h-4 animate-spin" /> : <Search className="w-4 h-4" />}
            {t('modrinth.searchButton')}
          </button>
        </form>

        {selectedGame && normalizeModrinthLoader(selectedGame.loader_type) === 'all' && (
          <div className="mt-3 flex items-start gap-2 text-xs px-3 py-2 rounded-lg bg-(--color-primary-bg) text-(--color-text-secondary)">
            <AlertCircle className="w-4 h-4 shrink-0 text-(--color-primary)" />
            <span>{t('modrinth.vanillaInstanceHint')}</span>
          </div>
        )}
      </PageSection>

      {activeTasks.length > 0 && (
        <PageSection className="space-y-3">
          <div className="text-sm font-semibold text-(--color-text-primary) flex items-center gap-2">
            <Download className="w-4 h-4" />
            {t('modrinth.activeTasks')}
          </div>
          <div className="space-y-3">
            {activeTasks.map((task) => (
              <div
                key={task.taskId}
                className="p-3 rounded-xl border border-(--color-border) bg-(--color-surface) flex items-center gap-3"
              >
                <div className="flex-1 min-w-0">
                  <ProgressBar
                    progress={task.percent}
                    size="sm"
                    status={
                      task.status === 'completed'
                        ? 'completed'
                        : task.status === 'error'
                          ? 'error'
                          : task.status === 'cancelled'
                            ? 'idle'
                            : 'active'
                    }
                    label={task.message}
                    sublabel={`${task.gameName} · ${task.currentIndex}/${task.totalCount || '?'}`}
                  />
                </div>
                {task.status === 'running' ? (
                  <button
                    type="button"
                    onClick={() => handleCancelTask(task.taskId)}
                    className="px-3 py-1.5 rounded-lg text-xs border border-(--color-border) hover:bg-(--color-surface-hover) text-(--color-text-primary) cursor-pointer shrink-0"
                  >
                    {t('common.cancel', '取消')}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => handleDismissTask(task.taskId)}
                    className="p-1.5 rounded-lg hover:bg-(--color-surface-hover) text-(--color-text-tertiary) cursor-pointer shrink-0"
                  >
                    <X className="w-4 h-4" />
                  </button>
                )}
              </div>
            ))}
          </div>
        </PageSection>
      )}

      <PageSection>
        {searchError ? (
          <EmptyState
            icon="error"
            title={t('modrinth.searchFailedTitle')}
            description={searchError}
            action={{ label: t('common.retry', '重试'), onClick: () => doSearch() }}
          />
        ) : searching && !result ? (
          <div className="py-20 flex flex-col items-center justify-center gap-3 text-(--color-text-secondary)">
            <Loader2 className="w-8 h-8 animate-spin text-(--color-primary)" />
            <span className="text-sm">{t('modrinth.searching')}</span>
          </div>
        ) : result && result.hits.length === 0 ? (
          <EmptyState
            icon="search"
            title={t('modrinth.noResultsTitle')}
            description={t('modrinth.noResultsDesc')}
          />
        ) : (
          <>
            <div className="flex items-center justify-between text-xs text-(--color-text-tertiary) mb-3">
              <span>{t('modrinth.resultCount', { total: result?.totalHits ?? 0 })}</span>
              <span>Modrinth API</span>
            </div>
            <div className="grid grid-cols-1 xl:grid-cols-2 gap-4">
              {result?.hits.map((project) => {
                const installedEntry = installedByProject.get(project.projectId);
                const busy = Boolean(quickInstalling[project.projectId]);
                const tags = project.categories.filter((c) => !NON_LOADER_TAGS.has(c.toLowerCase())).slice(0, 4);
                return (
                  <div
                    key={project.projectId}
                    className="p-4 rounded-2xl border border-(--color-border) bg-(--color-surface) hover:border-(--color-primary) transition-colors flex flex-col gap-3"
                  >
                    <div className="flex items-start gap-3.5">
                      <ModIcon url={project.iconUrl} title={project.title} />
                      <div className="flex-1 min-w-0">
                        <div className="flex items-center gap-2 flex-wrap">
                          <h3 className="font-semibold text-(--color-text-primary) truncate">{project.title}</h3>
                          {installedEntry && (
                            <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] bg-(--color-success-bg) text-(--color-success)">
                              <Check className="w-3 h-3" />
                              {t('modrinth.installedBadge')}
                            </span>
                          )}
                        </div>
                        <div className="text-xs text-(--color-text-tertiary) mt-0.5 flex items-center gap-3">
                          <span>{t('modrinth.byAuthor', { author: project.author })}</span>
                          <span className="inline-flex items-center gap-1">
                            <Download className="w-3 h-3" />
                            {formatModrinthDownloads(project.downloads)}
                          </span>
                        </div>
                      </div>
                    </div>

                    <p className="text-xs text-(--color-text-secondary) line-clamp-2 leading-relaxed min-h-[2rem]">
                      {project.description}
                    </p>

                    {tags.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {tags.map((tag) => (
                          <span
                            key={tag}
                            className="px-2 py-0.5 rounded-md text-[11px] bg-(--color-surface-hover) text-(--color-text-tertiary)"
                          >
                            {tag}
                          </span>
                        ))}
                      </div>
                    )}

                    <div className="flex items-center justify-between pt-2 border-t border-(--color-border) mt-auto gap-2">
                      <button
                        type="button"
                        onClick={() => handleOpenVersions(project)}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs text-(--color-text-secondary) hover:bg-(--color-surface-hover) transition-colors cursor-pointer"
                      >
                        <Layers className="w-3.5 h-3.5" />
                        {installedEntry ? t('modrinth.reinstallOrChange') : t('modrinth.chooseVersion')}
                      </button>
                      <button
                        type="button"
                        disabled={busy || !targetGameName}
                        onClick={() => handleQuickInstall(project)}
                        className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg text-xs font-medium bg-(--color-primary) hover:bg-(--color-primary-hover) text-white transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                        title={!targetGameName ? t('modrinth.selectInstanceFirst') : undefined}
                      >
                        {busy ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Download className="w-3.5 h-3.5" />}
                        {installedEntry ? t('modrinth.reinstall') : t('modrinth.installNow')}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          </>
        )}
      </PageSection>

      {modal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
          onClick={() => setModal(null)}
        >
          <div
            className="w-full max-w-2xl max-h-[80vh] rounded-2xl bg-(--color-bg-primary) border border-(--color-border) shadow-2xl flex flex-col overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between px-5 py-4 border-b border-(--color-border)">
              <div>
                <h3 className="font-semibold text-(--color-text-primary)">{modal.project.title}</h3>
                <p className="text-xs text-(--color-text-tertiary) mt-0.5">
                  {gameVersion || t('modrinth.allGameVersions')} · {loaderLabel(loader, t)}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setModal(null)}
                className="p-1.5 rounded-lg hover:bg-(--color-surface-hover) text-(--color-text-secondary) cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-4 space-y-2">
              {modal.loading ? (
                <div className="py-12 flex items-center justify-center gap-2 text-(--color-text-secondary) text-sm">
                  <Loader2 className="w-4 h-4 animate-spin" />
                  {t('modrinth.loadingVersions')}
                </div>
              ) : modal.versions.length === 0 ? (
                <div className="py-12 text-center text-sm text-(--color-text-secondary) space-y-2">
                  <Package className="w-8 h-8 mx-auto text-(--color-text-tertiary)" />
                  <p>{t('modrinth.noCompatibleVersion')}</p>
                </div>
              ) : (
                modal.versions.map((v) => (
                  <div
                    key={v.id}
                    className="p-3 rounded-xl border border-(--color-border) bg-(--color-surface) flex items-center justify-between gap-3"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="font-medium text-sm text-(--color-text-primary)">
                          {v.versionNumber || v.name}
                        </span>
                        <span
                          className={`px-2 py-0.5 rounded-full text-[10px] font-medium ${
                            versionTypeLabelKey(v.versionType) === 'release'
                              ? 'bg-(--color-success-bg) text-(--color-success)'
                              : 'bg-(--color-primary-bg) text-(--color-primary)'
                          }`}
                        >
                          {t(`modrinth.versionType.${versionTypeLabelKey(v.versionType)}`)}
                        </span>
                        {v.dependencies.filter((d) => d.dependencyType === 'required').length > 0 && (
                          <span className="text-[11px] text-(--color-text-tertiary)">
                            {t('modrinth.depCount', {
                              total: v.dependencies.filter((d) => d.dependencyType === 'required').length,
                            })}
                          </span>
                        )}
                      </div>
                      <div className="text-xs text-(--color-text-tertiary) mt-1 truncate">
                        {v.file?.filename}
                        {v.file ? ` · ${formatModrinthFileSize(v.file.size)}` : ''}
                        {v.datePublished ? ` · ${v.datePublished.slice(0, 10)}` : ''}
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={!v.file || !targetGameName}
                      onClick={() => startInstallTask(v.id, v.projectId).catch((e) => notifyError(t('modrinth.installFailed'), getErrorMessage(e)))}
                      className="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-(--color-primary) hover:bg-(--color-primary-hover) text-white transition-colors cursor-pointer disabled:opacity-50 shrink-0"
                    >
                      {t('modrinth.installVersionBtn')}
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      )}
    </Page>
  );
};

export default DownloadMods;
