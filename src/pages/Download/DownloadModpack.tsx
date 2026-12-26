import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Search,
  Download,
  X,
  Loader2,
  RefreshCw,
  FolderOpen,
  Layers,
  AlertCircle,
  ShieldCheck,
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
import { prompt } from '@/components/common/popup/InputDialogProvider';
import { useGameStore } from '@/stores/gameStore';
import { invokeSearchModrinthProjects, invokeFetchModrinthIcon } from '@/api/modrinth';
import {
  invokeGetModrinthPackVersions,
  invokeInspectLocalModpack,
  invokeInstallModrinthPackFromVersion,
  invokeInstallLocalModpack,
  invokeCancelModrinthPackInstall,
  listenModrinthPackProgress,
} from '@/api/modrinthPack';
import type {
  ModrinthLoaderFilter,
  ModrinthSearchProject,
  ModrinthSearchResult,
  ModrinthSortIndex,
} from '@/api/types/modrinth';
import type {
  ModrinthPackProgress,
  ModrinthPackVersion,
} from '@/api/types/modrinthPack';
import {
  formatModrinthDownloads,
  formatModrinthFileSize,
} from '@/utils/modrinthUtils';
import { getErrorMessage } from '@/utils/errorUtils';

const PAGE_SIZE = 20;
const iconCache = new Map<string, string>();

const btnPrimaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-primary) text-white text-xs font-medium hover:bg-(--color-primary-hover) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const btnSecondaryClass =
  'inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded bg-(--color-surface-active) text-(--color-text-primary) text-xs hover:bg-(--color-surface-hover) border border-(--color-border) transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0';

const inputClass =
  'px-3 py-1.5 bg-(--color-input) border border-(--color-border) rounded text-xs text-(--color-text-primary) placeholder:text-(--color-text-tertiary) focus:outline-none focus:ring-2 focus:ring-(--color-primary)';

const loaderFilterLabel = (l: ModrinthLoaderFilter, t: (k: string) => string): string => {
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
  switch (type.toLowerCase()) {
    case 'release':
      return 'release';
    case 'beta':
      return 'snapshot';
    default:
      return 'old_alpha';
  }
};

const sanitizeInstanceNameBase = (raw: string): string => {
  const cleaned = raw
    .replace(/[\\/:*?"<>|\u0000-\u001f]/g, '')
    .replace(/\.\./g, '')
    .trim()
    .replace(/^\.+/, '')
    .slice(0, 60)
    .trim();
  return cleaned || 'Modpack';
};

const validateInstanceNameInput = (
  value: string,
  existingNamesLower: Set<string>,
  t: (k: string, opts?: Record<string, unknown>) => string,
): string | null => {
  const v = value.trim();
  if (!v) return t('modrinthPack.nameEmpty');
  if (v !== value) return t('modrinthPack.nameNoOuterSpace');
  if (v.length > 80 || v.startsWith('.') || v.includes('..') || /[\\/:*?"<>|\u0000-\u001f]/.test(v)) {
    return t('modrinthPack.nameInvalid');
  }
  if (existingNamesLower.has(v.toLowerCase())) {
    return t('modrinthPack.nameExists');
  }
  return null;
};

const pickBestPackVersion = (
  versions: ModrinthPackVersion[],
  gameVersion?: string,
): ModrinthPackVersion | null => {
  const gv = (gameVersion || '').trim();
  const candidates = versions.filter(
    (v) => v.file && (!gv || v.gameVersions.length === 0 || v.gameVersions.includes(gv)),
  );
  if (candidates.length === 0) return null;
  const rank = (type: string) => (type === 'release' ? 3 : type === 'beta' ? 2 : 1);
  return [...candidates].sort((a, b) => {
    const diff = rank(b.versionType.toLowerCase()) - rank(a.versionType.toLowerCase());
    if (diff !== 0) return diff;
    return (Date.parse(b.datePublished) || 0) - (Date.parse(a.datePublished) || 0);
  })[0];
};

const PackIcon: React.FC<{ url: string | null; title: string }> = ({ url, title }) => {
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

const DownloadModpack: React.FC = () => {
  const { t } = useTranslation();
  const { success, error: notifyError, info } = useNotification();

  const games = useGameStore((s) => s.games);
  const refreshGames = useGameStore((s) => s.refresh);

  const [gameVersion, setGameVersion] = useState<string>('');
  const [loader, setLoader] = useState<ModrinthLoaderFilter>('all');
  const [searchInput, setSearchInput] = useState('');
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<ModrinthSortIndex>('downloads');

  const [result, setResult] = useState<ModrinthSearchResult | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);

  const [tasks, setTasks] = useState<Record<string, ModrinthPackProgress>>({});
  const [busyIds, setBusyIds] = useState<Record<string, boolean>>({});
  const [localBusy, setLocalBusy] = useState(false);
  const [modal, setModal] = useState<{
    project: ModrinthSearchProject;
    versions: ModrinthPackVersion[];
    loading: boolean;
  } | null>(null);

  const terminalHandledRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (games.length === 0) {
      refreshGames().catch(() => {});
    }
  }, [games.length, refreshGames]);

  const existingNamesLower = useMemo(
    () => new Set(games.map((g) => g.name.trim().toLowerCase())),
    [games],
  );

  const loaderOptions: DropDownOption[] = useMemo(
    () =>
      (['all', 'fabric', 'forge', 'neoforge', 'quilt'] as ModrinthLoaderFilter[]).map((l) => ({
        id: l,
        label: loaderFilterLabel(l, t),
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

  const activeTasks = useMemo(
    () =>
      Object.values(tasks).sort(
        (a, b) => Number(b.status === 'running') - Number(a.status === 'running'),
      ),
    [tasks],
  );

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listenModrinthPackProgress((p) => {
      setTasks((prev) => ({ ...prev, [p.taskId]: p }));
      if (p.status !== 'running' && !terminalHandledRef.current.has(p.taskId)) {
        terminalHandledRef.current.add(p.taskId);
        if (p.status === 'completed') {
          success(t('modrinthPack.installSuccess'), p.message);
          refreshGames().catch(() => {});
        } else if (p.status === 'cancelled') {
          info(t('modrinthPack.installCancelled'), p.message);
        } else {
          notifyError(t('modrinthPack.installFailed'), p.message);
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
  }, [success, info, notifyError, t, refreshGames]);

  const doSearch = useCallback(async () => {
    setSearching(true);
    setSearchError(null);
    try {
      const res = await invokeSearchModrinthProjects({
        query: query.trim() || undefined,
        gameVersion: gameVersion.trim() || undefined,
        loader,
        projectType: 'modpack',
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

  const registerNewTask = useCallback(
    (taskId: string, targetGame: string, packName: string) => {
      setTasks((prev) => ({
        ...prev,
        [taskId]: {
          taskId,
          gameName: targetGame,
          packName,
          status: 'running',
          percent: 1,
          stage: 'preparing',
          currentFile: null,
          currentIndex: 0,
          totalCount: 0,
          message: t('modrinthPack.preparing'),
        },
      }));
    },
    [t],
  );

  const askInstanceName = useCallback(
    async (defaultName: string, detailText: string): Promise<string | null> => {
      return await prompt({
        title: t('modrinthPack.newInstanceTitle'),
        message: detailText,
        initialValue: sanitizeInstanceNameBase(defaultName),
        confirmText: t('modrinth.installNow'),
        cancelText: t('common.cancel', '取消'),
        validate: (value) => validateInstanceNameInput(value, existingNamesLower, t),
      });
    },
    [existingNamesLower, t],
  );

  const installOnlineVersion = useCallback(
    async (project: ModrinthSearchProject, version: ModrinthPackVersion) => {
      const loaderSummary = version.loaders.length > 0 ? version.loaders.join(', ') : 'vanilla';
      const detail = `${project.title} · MC ${version.gameVersions.slice(0, 2).join('/') || version.versionNumber} · ${loaderSummary}`;
      const gameName = await askInstanceName(project.title, detail);
      if (!gameName) return;
      try {
        const taskId = await invokeInstallModrinthPackFromVersion({
          versionId: version.id,
          gameName,
        });
        registerNewTask(taskId, gameName, project.title);
        setModal(null);
        success(t('modrinthPack.installStarted'), t('modrinthPack.installStartedHint'));
      } catch (e) {
        notifyError(t('modrinthPack.installFailed'), getErrorMessage(e));
      }
    },
    [askInstanceName, registerNewTask, success, notifyError, t],
  );

  const handleQuickInstall = useCallback(
    async (project: ModrinthSearchProject) => {
      setBusyIds((prev) => ({ ...prev, [project.projectId]: true }));
      try {
        const versions = await invokeGetModrinthPackVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          loader,
        );
        const best = pickBestPackVersion(versions, gameVersion);
        if (!best) {
          notifyError(
            t('modrinthPack.noCompatibleVersion'),
            `${project.title} · ${gameVersion || t('modrinth.allGameVersions')} · ${loaderFilterLabel(loader, t)}`,
          );
          return;
        }
        await installOnlineVersion(project, best);
      } catch (e) {
        notifyError(t('modrinthPack.loadVersionsFailed'), getErrorMessage(e));
      } finally {
        setBusyIds((prev) => ({ ...prev, [project.projectId]: false }));
      }
    },
    [gameVersion, loader, installOnlineVersion, notifyError, t],
  );

  const handleOpenVersions = useCallback(
    async (project: ModrinthSearchProject) => {
      setModal({ project, versions: [], loading: true });
      try {
        const versions = await invokeGetModrinthPackVersions(
          project.projectId,
          gameVersion.trim() || undefined,
          loader,
        );
        setModal((prev) =>
          prev && prev.project.projectId === project.projectId
            ? { ...prev, versions, loading: false }
            : prev,
        );
      } catch (e) {
        setModal(null);
        notifyError(t('modrinthPack.loadVersionsFailed'), getErrorMessage(e));
      }
    },
    [gameVersion, loader, notifyError, t],
  );

  const handleImportLocal = useCallback(async () => {
    setLocalBusy(true);
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: t('modrinthPack.pickLocalTitle'),
        filters: [{ name: 'Modrinth Modpack', extensions: ['mrpack', 'zip'] }],
      });
      if (!selected || typeof selected !== 'string') return;

      const summary = await invokeInspectLocalModpack(selected);
      const loaderText =
        summary.loader === 'fabric'
          ? `Fabric${summary.loaderVersion ? ` ${summary.loaderVersion}` : ''}`
          : 'Vanilla';
      const detail = t('modrinthPack.localSummaryDetail', {
        name: summary.packName,
        mc: summary.mcVersion,
        loader: loaderText,
        files: summary.fileCount,
        size: formatModrinthFileSize(summary.totalDownloadBytes) || '0',
      });
      const gameName = await askInstanceName(summary.suggestedName, detail);
      if (!gameName) return;

      const taskId = await invokeInstallLocalModpack({
        filePath: selected,
        gameName,
      });
      registerNewTask(taskId, gameName, summary.packName);
      success(t('modrinthPack.installStarted'), t('modrinthPack.installStartedHint'));
    } catch (e) {
      notifyError(t('modrinthPack.localImportFailed'), getErrorMessage(e));
    } finally {
      setLocalBusy(false);
    }
  }, [askInstanceName, registerNewTask, success, notifyError, t]);

  const handleCancelTask = useCallback(
    async (taskId: string) => {
      try {
        await invokeCancelModrinthPackInstall(taskId);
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

  const resultsLabel =
    result && !searchError
      ? `${t('modrinthPack.resultsPanelTitle')} (${result.totalHits})`
      : t('modrinthPack.resultsPanelTitle');

  return (
    <Page className="overflow-y-auto p-6 max-w-5xl mx-auto">
      <PageSection className="flex flex-wrap items-start justify-between gap-4 mb-5">
        <div>
          <h1 className="text-xl font-semibold text-(--color-text-primary)">
            {t('modrinthPack.pageTitle')}
          </h1>
          <p className="text-xs text-(--color-text-secondary) mt-1">
            {t('modrinthPack.pageSubtitle')}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={localBusy}
            onClick={() => handleImportLocal()}
            className={btnPrimaryClass}
          >
            {localBusy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <FolderOpen className="w-3.5 h-3.5" />
            )}
            {t('modrinthPack.importLocalBtn')}
          </button>
          <IconButton
            icon={RefreshCw}
            variant="ghost"
            size="sm"
            iconSize={16}
            label={t('common.refresh', '刷新')}
            onClick={() => doSearch()}
          />
        </div>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinthPack.guidePanelTitle')} gap={2}>
          <PageSection>
            <SettingsPanel.Item>
              <div className="flex items-start gap-2.5 py-1 text-xs text-(--color-text-secondary)">
                <Layers className="w-4 h-4 shrink-0 text-(--color-primary) mt-0.5" />
                <span>{t('modrinthPack.guideIsolated')}</span>
              </div>
            </SettingsPanel.Item>
          </PageSection>
          <PageSection>
            <SettingsPanel.Item>
              <div className="flex items-start gap-2.5 py-1 text-xs text-(--color-text-secondary)">
                <ShieldCheck className="w-4 h-4 shrink-0 text-(--color-primary) mt-0.5" />
                <span>{t('modrinthPack.guideRollback')}</span>
              </div>
            </SettingsPanel.Item>
          </PageSection>
          <PageSection>
            <SettingsPanel.Item>
              <div className="flex items-start gap-2.5 py-1 text-xs text-(--color-text-secondary)">
                <AlertCircle className="w-4 h-4 shrink-0 text-(--color-primary) mt-0.5" />
                <span>{t('modrinthPack.guideLoaders')}</span>
              </div>
            </SettingsPanel.Item>
          </PageSection>
        </SettingsPanel>
      </PageSection>

      <PageSection>
        <SettingsPanel label={t('modrinth.searchPanelTitle')} gap={4}>
          <PageSection>
            <SettingsPanel.Item>
              <SettingsPanel.Row
                label={t('modrinth.searchLabel')}
                description={t('modrinthPack.searchHint')}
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
                    placeholder={t('modrinthPack.searchPlaceholder')}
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
                        sublabel={
                          task.status === 'running' && task.totalCount > 0
                            ? `${task.gameName} · ${task.currentIndex}/${task.totalCount}`
                            : task.gameName
                        }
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
                title={t('modrinthPack.noResultsTitle')}
                description={t('modrinthPack.noResultsDesc')}
              />
            </SettingsPanel.Item>
          ) : (
            <div className="divide-y divide-(--color-border)">
              {result?.hits.map((project) => {
                const busy = Boolean(busyIds[project.projectId]);
                const tags = project.categories
                  .filter((c) =>
                    ['fabric', 'forge', 'neoforge', 'quilt', 'vanilla'].includes(c.toLowerCase()),
                  )
                  .slice(0, 3);
                return (
                  <PageSection key={project.projectId}>
                    <SettingsPanel.Item hoverable className="py-3.5">
                      <div className="flex items-center gap-4">
                        <PackIcon url={project.iconUrl} title={project.title} />
                        <div className="flex-1 min-w-0 space-y-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-sm font-medium text-(--color-text-primary) truncate">
                              {project.title}
                            </span>
                            {tags.map((tag) => (
                              <VersionBadge
                                key={tag}
                                type="snapshot"
                                label={tag}
                                size="sm"
                                showDot={false}
                              />
                            ))}
                          </div>
                          <p className="text-xs text-(--color-text-secondary) line-clamp-2">
                            {project.description}
                          </p>
                          <div className="text-xs text-(--color-text-tertiary) flex items-center gap-3 flex-wrap">
                            <span>{t('modrinth.byAuthor', { author: project.author })}</span>
                            <span>
                              {t('modrinthPack.downloadsCount', {
                                count: formatModrinthDownloads(project.downloads),
                              })}
                            </span>
                          </div>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => handleOpenVersions(project)}
                            className={btnSecondaryClass}
                          >
                            <Layers className="w-3.5 h-3.5" />
                            {t('modrinth.chooseVersion')}
                          </button>
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => handleQuickInstall(project)}
                            className={btnPrimaryClass}
                          >
                            {busy ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                              <Download className="w-3.5 h-3.5" />
                            )}
                            {t('modrinth.installNow')}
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
            title={t('modrinthPack.noVersionsTitle')}
            description={t('modrinth.noCompatibleVersion')}
            className="py-8"
          />
        ) : (
          <div className="divide-y divide-(--color-border) max-h-[60vh] overflow-y-auto">
            {modal?.versions.map((v) => (
              <div key={v.id} className="py-3 flex items-center gap-3">
                <div className="flex-1 min-w-0 space-y-1">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-sm font-medium text-(--color-text-primary)">
                      {v.name || v.versionNumber}
                    </span>
                    <VersionBadge
                      type={versionBadgeColorType(v.versionType)}
                      label={t(`modrinth.versionType.${v.versionType}`, v.versionType)}
                      size="sm"
                    />
                    {v.loaders.map((l) => (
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
                  disabled={!v.file}
                  onClick={() => installOnlineVersion(modal.project, v)}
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

export default DownloadModpack;
