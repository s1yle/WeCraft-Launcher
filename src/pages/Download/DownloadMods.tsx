import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import {
  Search,
  Download,
  X,
  Loader2,
  RefreshCw,
  Layers,
  AlertCircle,
  ArrowUpCircle,
} from 'lucide-react';
import {
  Page,
  PageSection,
  SettingsPanel,
  Selector,
  ProgressBar,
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
import {
  invokeSearchModrinthProjects,
  invokeGetModrinthProjectVersions,
  invokeFetchModrinthIcon,
  invokeGetInstalledModrinthMods,
  invokeInstallModrinthVersion,
  invokeCancelModrinthInstall,
  listenModrinthInstallProgress,
  invokeCheckModrinthModUpdates,
  invokeUpdateModrinthMods,
  listenModrinthUpdateProgress,
} from '@/api/modrinth';
import type {
  InstalledModrinthMod,
  ModrinthLoaderFilter,
  ModrinthSearchProject,
  ModrinthSearchResult,
  ModrinthSortIndex,
  ModrinthVersionInfo,
  ModrinthInstallProgress,
  ModrinthModUpdateCheckResult,
  ModrinthUpdateProgress,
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

const btnPrimaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-primary) text-white text-xs font-medium hover:bg-(--color-primary-hover) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const btnSecondaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-surface-active) text-(--color-text-primary) text-xs hover:bg-(--color-surface-hover) border border-(--color-border) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const inputClass =
  'px-3 py-1.5 bg-(--color-input) border border-(--color-border) rounded text-xs text-(--color-text-primary) placeholder:text-(--color-text-tertiary) focus:outline-none focus:ring-2 focus:ring-(--color-primary)';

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
  const [updateCheck, setUpdateCheck] = useState<ModrinthModUpdateCheckResult | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updateTasks, setUpdateTasks] = useState<Record<string, ModrinthUpdateProgress>>({});
  const [quickInstalling, setQuickInstalling] = useState<Record<string, boolean>>({});
  const [modal, setModal] = useState<{
    project: ModrinthSearchProject;
    versions: ModrinthVersionInfo[];
    loading: boolean;
  } | null>(null);

  const terminalHandledRef = useRef<Set<string>>(new Set());
  const updateTerminalHandledRef = useRef<Set<string>>(new Set());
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

  const loaderOptions: DropDownOption[] = useMemo(
    () =>
      (['fabric', 'forge', 'neoforge', 'quilt', 'all'] as ModrinthLoaderFilter[]).map((l) => ({
        id: l,
        label: loaderLabel(l, t),
      })),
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

  useEffect(() => {
    setUpdateCheck(null);
  }, [targetGameName]);

  const installedByProject = useMemo(() => {
    const map = new Map<string, InstalledModrinthMod>();
    for (const item of installed) {
      if (!map.has(item.projectId)) map.set(item.projectId, item);
    }
    return map;
  }, [installed]);

  const updateByProject = useMemo(() => {
    const map = new Map<string, string>();
    for (const u of updateCheck?.updates ?? []) {
      map.set(u.projectId, u.latestVersionNumber);
    }
    return map;
  }, [updateCheck]);

  const activeTasks = useMemo(
    () =>
      Object.values(tasks)
        .filter((p) => p.gameName === targetGameName || !targetGameName)
        .sort((a, b) => Number(b.status === 'running') - Number(a.status === 'running')),
    [tasks, targetGameName],
  );

  const activeUpdateTasks = useMemo(
    () =>
      Object.values(updateTasks)
        .filter((p) => p.gameName === targetGameName || !targetGameName)
        .sort((a, b) => Number(b.status === 'running') - Number(a.status === 'running')),
    [updateTasks, targetGameName],
  );

  const hasRunningUpdateTask = useMemo(
    () => Object.values(updateTasks).some((p) => p.status === 'running'),
    [updateTasks],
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

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listenModrinthUpdateProgress((p) => {
      setUpdateTasks((prev) => ({ ...prev, [p.taskId]: p }));
      if (p.status !== 'running' && !updateTerminalHandledRef.current.has(p.taskId)) {
        updateTerminalHandledRef.current.add(p.taskId);
        if (p.status === 'completed') {
          success(t('modrinth.updateSuccess'), p.message);
          refreshInstalled();
          setUpdateCheck((prev) => {
            if (!prev) return prev;
            const updatedSet = new Set(p.updatedProjects);
            const remaining = prev.updates.filter((u) => !updatedSet.has(u.projectId));
            const removed = prev.updates.length - remaining.length;
            return {
              ...prev,
              updates: remaining,
              upToDate: prev.upToDate + removed,
              failed: prev.failed + p.failedProjects.length,
            };
          });
        } else if (p.status === 'cancelled') {
          info(t('modrinth.updateCancelled'), p.message);
        } else {
          notifyError(t('modrinth.updateFailed'), p.message);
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

  const handleDismissUpdateTask = useCallback((taskId: string) => {
    setUpdateTasks((prev) => {
      const next = { ...prev };
      delete next[taskId];
      return next;
    });
  }, []);

  const handleCheckUpdates = useCallback(async () => {
    if (!targetGameName) {
      notifyError(t('modrinth.selectInstanceFirst'));
      return;
    }
    setCheckingUpdates(true);
    try {
      const res = await invokeCheckModrinthModUpdates({
        gameName: targetGameName,
        gameVersion: gameVersion.trim() || undefined,
        loader,
      });
      setUpdateCheck(res);
      if (res.updates.length === 0 && res.failed === 0) {
        info(t('modrinth.updatesAllUpToDate'), t('modrinth.updatesSummary', {
          checked: res.checked,
          upToDate: res.upToDate,
          failed: res.failed,
        }));
      }
    } catch (e) {
      notifyError(t('modrinth.checkUpdatesFailed'), getErrorMessage(e));
    } finally {
      setCheckingUpdates(false);
    }
  }, [targetGameName, gameVersion, loader, notifyError, info, t]);

  const handleUpdateMods = useCallback(
    async (projectIds: string[]) => {
      if (!targetGameName || projectIds.length === 0) return;
      try {
        const taskId = await invokeUpdateModrinthMods({
          gameName: targetGameName,
          projectIds,
          gameVersion: gameVersion.trim() || undefined,
          loader,
        });
        setUpdateTasks((prev) => ({
          ...prev,
          [taskId]: {
            taskId,
            gameName: targetGameName,
            status: 'running',
            percent: 2,
            stage: 'resolving',
            currentFile: null,
            currentIndex: 0,
            totalCount: projectIds.length,
            updatedProjects: [],
            failedProjects: [],
            message: t('modrinth.updatePreparing'),
          },
        }));
        success(t('modrinth.updateStarted'), t('modrinth.updateStartedHint'));
      } catch (e) {
        notifyError(t('modrinth.updateFailed'), getErrorMessage(e));
      }
    },
    [targetGameName, gameVersion, loader, notifyError, success, t],
  );

  const resultsLabel =
    result && !searchError
      ? `${t('modrinth.resultsPanelTitle')} (${result.totalHits})`
      : t('modrinth.resultsPanelTitle');

  return (
    <Page className="overflow-y-auto p-6 max-w-5xl mx-auto">
      <PageSection className="flex flex-wrap items-start justify-between gap-4 mb-5">
        <div>
          <h1 className="text-xl font-semibold text-(--color-text-primary)">{t('modrinth.pageTitle')}</h1>
          <p className="text-xs text-(--color-text-secondary) mt-1">{t('modrinth.pageSubtitle')}</p>
        </div>
        <div className="flex items-center gap-2 text-xs text-(--color-text-tertiary)">
          <span>{t('modrinth.installedViaModrinth', { total: installed.length })}</span>
          <IconButton
            icon={RefreshCw}
            variant="ghost"
            size="sm"
            iconSize={16}
            label={t('common.refresh', '刷新')}
            onClick={() => refreshInstalled()}
          />
        </div>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinth.configPanelTitle')} gap={4}>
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
              <SettingsPanel.DropDown
                label={t('modrinth.loaderFilter')}
                options={loaderOptions}
                value={loaderOptions.find((o) => o.id === loader)}
                onSelect={(opt) => setLoader(opt.id as ModrinthLoaderFilter)}
              />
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

          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.CheckSwitch
                checked={includeOptional}
                onChange={setIncludeOptional}
                label={t('modrinth.includeOptionalDeps')}
              />
            </SettingsPanel.Item>
          </PageSection>

          {selectedGame && normalizeModrinthLoader(selectedGame.loader_type) === 'all' && (
            <PageSection>
              <SettingsPanel.Item>
                <div className="flex items-center gap-2 text-xs text-(--color-text-secondary) py-1">
                  <AlertCircle className="w-4 h-4 shrink-0 text-(--color-primary)" />
                  <span>{t('modrinth.vanillaInstanceHint')}</span>
                </div>
              </SettingsPanel.Item>
            </PageSection>
          )}
        </SettingsPanel>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinth.updatesPanelTitle')} overflowHidden={false}>
          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row
                label={t('modrinth.updateCheckLabel')}
                description={t('modrinth.updateCheckHint')}
              >
                <div className="flex items-center gap-2 flex-wrap justify-end">
                  <button
                    type="button"
                    disabled={checkingUpdates || !targetGameName}
                    onClick={() => handleCheckUpdates()}
                    className={btnSecondaryClass}
                    title={!targetGameName ? t('modrinth.selectInstanceFirst') : undefined}
                  >
                    {checkingUpdates ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5" />
                    )}
                    {checkingUpdates ? t('modrinth.checkingUpdates') : t('modrinth.checkUpdatesBtn')}
                  </button>
                  {updateCheck && updateCheck.updates.length > 0 && (
                    <button
                      type="button"
                      disabled={hasRunningUpdateTask}
                      onClick={() => handleUpdateMods(updateCheck.updates.map((u) => u.projectId))}
                      className={btnPrimaryClass}
                    >
                      {hasRunningUpdateTask ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <ArrowUpCircle className="w-3.5 h-3.5" />
                      )}
                      {t('modrinth.updateAllBtn', { count: updateCheck.updates.length })}
                    </button>
                  )}
                </div>
              </SettingsPanel.Row>
            </SettingsPanel.Item>
          </PageSection>

          {updateCheck && (
            <PageSection>
              <SettingsPanel.Item>
                <div className="space-y-1 py-1">
                  <div className="text-xs text-(--color-text-secondary)">
                    {t('modrinth.updatesSummary', {
                      checked: updateCheck.checked,
                      upToDate: updateCheck.upToDate,
                      failed: updateCheck.failed,
                    })}
                  </div>
                  {updateCheck.errors.length > 0 && (
                    <div className="text-xs text-(--color-text-tertiary) flex items-start gap-1.5">
                      <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5 text-(--color-primary)" />
                      <span className="break-all">
                        {updateCheck.errors
                          .slice(0, 3)
                          .map((e) => `${e.filename || e.projectId}: ${e.message}`)
                          .join('；')}
                      </span>
                    </div>
                  )}
                </div>
              </SettingsPanel.Item>
            </PageSection>
          )}

          {updateCheck && updateCheck.updates.length > 0 && (
            <div className="divide-y divide-(--color-border)">
              {updateCheck.updates.map((u) => (
                <PageSection key={u.projectId}>
                  <SettingsPanel.Item hoverable className="py-3">
                    <div className="flex items-center gap-3">
                      <div className="flex-1 min-w-0 space-y-1">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-sm font-medium text-(--color-text-primary) truncate">
                            {u.currentName || u.currentFilename}
                          </span>
                          <VersionBadge
                            type={versionBadgeColorType(u.latestVersionType)}
                            label={t(`modrinth.versionType.${versionTypeLabelKey(u.latestVersionType)}`)}
                            size="sm"
                          />
                        </div>
                        <div className="text-xs text-(--color-text-tertiary) flex items-center gap-2 flex-wrap">
                          <span>
                            {t('modrinth.updateCurrentLabel', {
                              version: u.currentVersionNumber || u.currentVersionId,
                            })}
                          </span>
                          <span>→</span>
                          <span className="text-(--color-text-secondary)">
                            {t('modrinth.updateLatestLabel', { version: u.latestVersionNumber })}
                          </span>
                          <span className="truncate">{u.latestFilename}</span>
                          {u.latestFileSize > 0 && <span>{formatModrinthFileSize(u.latestFileSize)}</span>}
                        </div>
                      </div>
                      <button
                        type="button"
                        disabled={hasRunningUpdateTask}
                        onClick={() => handleUpdateMods([u.projectId])}
                        className={btnPrimaryClass}
                      >
                        <ArrowUpCircle className="w-3.5 h-3.5" />
                        {t('modrinth.updateBtn')}
                      </button>
                    </div>
                  </SettingsPanel.Item>
                </PageSection>
              ))}
            </div>
          )}
        </SettingsPanel>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinth.searchPanelTitle')} gap={4}>
          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row label={t('modrinth.searchLabel')} description={t('modrinth.searchHint')}>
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
                    placeholder={t('modrinth.searchPlaceholder')}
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

      {activeTasks.length > 0 && (
        <PageSection>
          <SettingsPanel label={t('modrinth.activeTasks')} gap={2}>
            {activeTasks.map((task) => (
              <PageSection key={task.taskId}>
                <SettingsPanel.Item>
                  <div className="flex items-center gap-3">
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
                        className={btnSecondaryClass}
                      >
                        {t('common.cancel', '取消')}
                      </button>
                    ) : (
                      <IconButton
                        icon={X}
                        variant="ghost"
                        size="sm"
                        iconSize={16}
                        label={t('modrinth.dismissTask')}
                        onClick={() => handleDismissTask(task.taskId)}
                      />
                    )}
                  </div>
                </SettingsPanel.Item>
              </PageSection>
            ))}
          </SettingsPanel>
        </PageSection>
      )}

      {activeUpdateTasks.length > 0 && (
        <PageSection>
          <SettingsPanel label={t('modrinth.updateTasksTitle')} gap={2}>
            {activeUpdateTasks.map((task) => (
              <PageSection key={task.taskId}>
                <SettingsPanel.Item>
                  <div className="flex items-center gap-3">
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
                        className={btnSecondaryClass}
                      >
                        {t('common.cancel', '取消')}
                      </button>
                    ) : (
                      <IconButton
                        icon={X}
                        variant="ghost"
                        size="sm"
                        iconSize={16}
                        label={t('modrinth.dismissTask')}
                        onClick={() => handleDismissUpdateTask(task.taskId)}
                      />
                    )}
                  </div>
                </SettingsPanel.Item>
              </PageSection>
            ))}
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
                title={t('modrinth.noResultsTitle')}
                description={t('modrinth.noResultsDesc')}
              />
            </SettingsPanel.Item>
          ) : (
            <div className="divide-y divide-(--color-border)">
              {result?.hits.map((project) => {
                const installedEntry = installedByProject.get(project.projectId);
                const busy = Boolean(quickInstalling[project.projectId]);
                const tags = project.categories
                  .filter((c) => !NON_LOADER_TAGS.has(c.toLowerCase()))
                  .slice(0, 3);
                return (
                  <PageSection key={project.projectId}>
                    <SettingsPanel.Item hoverable className="py-3.5">
                      <div className="flex items-center gap-4">
                        <ModIcon url={project.iconUrl} title={project.title} />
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
                            {installedEntry && updateByProject.has(project.projectId) && (
                              <VersionBadge
                                type="snapshot"
                                label={t('modrinth.updateAvailableBadge')}
                                size="sm"
                              />
                            )}
                          </div>
                          <div className="text-xs text-(--color-text-tertiary) flex items-center gap-3 flex-wrap">
                            <span>{t('modrinth.byAuthor', { author: project.author })}</span>
                            <span className="inline-flex items-center gap-1">
                              <Download className="w-3 h-3" />
                              {formatModrinthDownloads(project.downloads)}
                            </span>
                            {tags.length > 0 && <span className="truncate">{tags.join(' · ')}</span>}
                          </div>
                          <p className="text-xs text-(--color-text-secondary) line-clamp-1 leading-relaxed">
                            {project.description}
                          </p>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            type="button"
                            onClick={() => handleOpenVersions(project)}
                            className={btnSecondaryClass}
                          >
                            <Layers className="w-3.5 h-3.5" />
                            {installedEntry
                              ? t('modrinth.reinstallOrChange')
                              : t('modrinth.chooseVersion')}
                          </button>
                          <button
                            type="button"
                            disabled={busy || !targetGameName}
                            onClick={() => handleQuickInstall(project)}
                            className={btnPrimaryClass}
                            title={!targetGameName ? t('modrinth.selectInstanceFirst') : undefined}
                          >
                            {busy ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                              <Download className="w-3.5 h-3.5" />
                            )}
                            {installedEntry ? t('modrinth.reinstall') : t('modrinth.installNow')}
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
        title={
          modal
            ? `${modal.project.title} · ${gameVersion || t('modrinth.allGameVersions')} · ${loaderLabel(loader, t)}`
            : ''
        }
        size="lg"
        contentClassName="max-h-[60vh] overflow-y-auto"
        footer={
          <div className="flex justify-end">
            <button type="button" onClick={() => setModal(null)} className={btnSecondaryClass}>
              {t('common.close', '关闭')}
            </button>
          </div>
        }
      >
        {!modal || modal.loading ? (
          <div className="py-4">
            <Skeleton.List count={4} />
          </div>
        ) : modal.versions.length === 0 ? (
          <EmptyState icon="search" title={t('modrinth.noCompatibleVersion')} />
        ) : (
          <div className="space-y-2">
            {modal.versions.map((v) => (
              <div
                key={v.id}
                className="flex items-center justify-between gap-3 px-3 py-2.5 rounded-lg border border-(--color-border) bg-(--color-surface) hover:bg-(--color-surface-hover) transition-colors"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-sm font-medium text-(--color-text-primary)">
                      {v.versionNumber || v.name}
                    </span>
                    <VersionBadge
                      type={versionBadgeColorType(v.versionType)}
                      label={t(`modrinth.versionType.${versionTypeLabelKey(v.versionType)}`)}
                      size="sm"
                    />
                  </div>
                  <div className="text-xs text-(--color-text-tertiary) truncate">
                    {v.file?.filename}
                    {v.file ? ` · ${formatModrinthFileSize(v.file.size)}` : ''}
                    {v.datePublished ? ` · ${v.datePublished.slice(0, 10)}` : ''}
                  </div>
                  {v.dependencies.filter((d) => d.dependencyType === 'required').length > 0 && (
                    <div className="text-[11px] text-(--color-text-tertiary)">
                      {t('modrinth.depCount', {
                        total: v.dependencies.filter((d) => d.dependencyType === 'required').length,
                      })}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  disabled={!v.file || !targetGameName}
                  onClick={() =>
                    startInstallTask(v.id, v.projectId).catch((e) =>
                      notifyError(t('modrinth.installFailed'), getErrorMessage(e)),
                    )
                  }
                  className={btnPrimaryClass}
                >
                  <Download className="w-3.5 h-3.5" />
                  {t('modrinth.installVersionBtn')}
                </button>
              </div>
            ))}
          </div>
        )}
      </Popup>
    </Page>
  );
};

export default DownloadMods;
