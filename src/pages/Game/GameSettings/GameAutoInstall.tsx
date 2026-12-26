import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Check, Download, Loader2, Puzzle, RefreshCw, Sparkles } from 'lucide-react';
import { Page, PageSection, ProgressBar, useNotification } from '@/components/common';
import BlockIcon from '@/components/common/BlockIcon';
import { getLoaderBlockIcon } from '@/utils/iconFactory';
import { useRouteParams } from '@/router/routeParams';
import { useSafeNavigate } from '@/router/navigation';
import { useGameStore } from '@/stores/gameStore';
import { useDownloadStore } from '@/stores/downloadStore';
import { refreshAll } from '@/stores/refreshStore';
import {
  download,
  getFabricVersions,
  ModLoaderType,
  type ModLoaderVersionItem,
} from '@/helper/rustInvoke';
import { pickDefaultLoaderVersion } from '@/utils/loaderVersion';
import { getErrorMessage } from '@/utils/errorUtils';

type AutoInstallMode = 'fabric' | 'vanilla';

const GameAutoInstall: React.FC = () => {
  const { t } = useTranslation();
  const { gameId } = useRouteParams();
  const safeNavigate = useSafeNavigate();
  const { success, error: notifyError } = useNotification();

  const games = useGameStore(s => s.games);
  const game = useMemo(
    () => games.find(g => g.id === gameId || g.name === gameId) ?? null,
    [games, gameId],
  );

  const [resolvedOnce, setResolvedOnce] = useState(false);
  const [missing, setMissing] = useState(false);
  const [mode, setMode] = useState<AutoInstallMode>('fabric');
  const [versions, setVersions] = useState<ModLoaderVersionItem[]>([]);
  const [versionsLoading, setVersionsLoading] = useState(false);
  const [versionsError, setVersionsError] = useState<string | null>(null);
  const [selectedVersion, setSelectedVersion] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);

  const progressEntry = useDownloadStore(s => s.downloadingVersions.get(game?.version_id ?? ''));
  const startDownloadProgress = useDownloadStore(s => s.startDownloadProgress);
  const errorDownloadProgress = useDownloadStore(s => s.errorDownloadProgress);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        if (!useGameStore.getState().games.length) {
          await useGameStore.getState().init();
        }
      } catch {
        // 保留现有 store 状态继续判断
      }
      if (cancelled) return;
      const target = useGameStore.getState().games.find(g => g.id === gameId || g.name === gameId) ?? null;
      if (target) {
        useGameStore.getState().setSelectedGame(target.id);
        setMissing(false);
      } else {
        setMissing(true);
      }
      setResolvedOnce(true);
    })();
    return () => {
      cancelled = true;
    };
  }, [gameId]);

  useEffect(() => {
    if (resolvedOnce && missing) {
      safeNavigate('/game-list');
    }
  }, [resolvedOnce, missing, safeNavigate]);

  const loadFabricVersions = useCallback(async (mcVersion: string, preferred?: string | null) => {
    setVersionsLoading(true);
    setVersionsError(null);
    try {
      const list = (await getFabricVersions(mcVersion)).versions;
      setVersions(list);
      setSelectedVersion(prev => pickDefaultLoaderVersion(list, prev ?? preferred));
    } catch (e) {
      setVersions([]);
      setVersionsError(getErrorMessage(e));
    } finally {
      setVersionsLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!game?.version_id) return;
    void loadFabricVersions(
      game.version_id,
      game.loader_type === ModLoaderType.Fabric ? game.loader_version : null,
    );
  }, [game?.version_id, game?.loader_type, game?.loader_version, loadFabricVersions]);

  const handleApply = useCallback(async () => {
    if (!game || installing) return;
    if (!game.version_id) {
      notifyError(
        t('gameManage.autoInstallFailed', '应用加载器失败'),
        t('gameManage.autoInstallMissingVersion', '该实例尚未记录 Minecraft 版本，请先在下载页安装游戏版本'),
      );
      return;
    }
    if (mode === 'fabric' && !selectedVersion) return;

    setInstalling(true);
    startDownloadProgress(game.version_id);
    try {
      await download({
        game_name: game.name,
        version_id: game.version_id,
        loader_type: mode === 'fabric' ? ModLoaderType.Fabric : ModLoaderType.Vanilla,
        loader_version: mode === 'fabric' ? selectedVersion : null,
        target_existing_game: game.name,
      });
      await refreshAll();
      success(t('gameManage.autoInstallSuccess', '加载器配置已应用'));
    } catch (e) {
      const msg = getErrorMessage(e);
      errorDownloadProgress(game.version_id, msg);
      notifyError(t('gameManage.autoInstallFailed', '应用加载器失败'), msg);
    } finally {
      setInstalling(false);
    }
  }, [game, installing, mode, selectedVersion, startDownloadProgress, errorDownloadProgress, success, notifyError, t]);

  if (!game) {
    return (
      <Page className="flex-1 flex items-center justify-center">
        <Loader2 className="w-6 h-6 animate-spin text-[var(--color-text-tertiary)]" />
      </Page>
    );
  }

  const currentLoaderLabel = game.loader_type === ModLoaderType.Fabric
    ? `Fabric ${game.loader_version ?? ''}`.trim()
    : game.loader_type;
  const applyDisabled =
    installing ||
    !game.version_id ||
    (mode === 'fabric' && (!selectedVersion || versionsLoading));

  const progressStatus = progressEntry?.status === 'error'
    ? 'error'
    : progressEntry?.status === 'completed'
      ? 'completed'
      : 'active';

  return (
    <Page className="flex-1 overflow-y-auto">
      <div className="max-w-3xl mx-auto px-6 py-6 space-y-5">
        <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-5">
          <div className="flex items-center gap-4">
            <div className="w-12 h-12 rounded-lg bg-[var(--color-surface-active)] flex items-center justify-center overflow-hidden">
              <BlockIcon src={getLoaderBlockIcon(game.loader_type)} w={8} h={8} />
            </div>
            <div className="flex-1 min-w-0">
              <h2 className="text-base font-semibold text-[var(--color-text-primary)] truncate">{game.name}</h2>
              <p className="text-xs text-[var(--color-text-tertiary)] mt-1">
                {t('gameManage.autoInstallCurrentLoader', '当前加载器')}: {currentLoaderLabel} · MC {game.version_id || '-'}
              </p>
            </div>
          </div>
          <p className="mt-4 text-xs text-[var(--color-text-tertiary)]">
            {t('gameManage.autoInstallDesc', '为当前实例安装或更新加载器，不会删除世界存档与模组文件')}
          </p>
        </PageSection>

        <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] overflow-hidden">
          <div className="p-5 pb-3 flex items-center gap-2">
            <Sparkles className="w-5 h-5 text-[var(--color-primary)]" />
            <h3 className="text-sm font-semibold text-[var(--color-text-primary)]">
              {t('download.install.modLoaders', '模组加载器')}
            </h3>
          </div>

          <div className="px-5 pb-4 grid grid-cols-1 sm:grid-cols-2 gap-3">
            <button
              type="button"
              onClick={() => setMode('fabric')}
              className={`text-left rounded-xl border p-4 transition-colors cursor-pointer ${
                mode === 'fabric'
                  ? 'border-[var(--color-primary)] bg-[var(--color-primary-bg)]'
                  : 'border-[var(--color-border)] bg-[var(--color-surface-hover)] hover:bg-[var(--color-surface-active)]'
              }`}
            >
              <div className="flex items-center gap-2 text-sm font-medium text-[var(--color-text-primary)]">
                <Puzzle className="w-4 h-4 text-[var(--color-primary)]" />
                Fabric
              </div>
              <p className="mt-1.5 text-xs text-[var(--color-text-tertiary)]">
                {t('gameManage.autoInstallFabricDesc', '安装或更新 Fabric 加载器（Knot Client）')}
              </p>
            </button>

            <button
              type="button"
              onClick={() => setMode('vanilla')}
              className={`text-left rounded-xl border p-4 transition-colors cursor-pointer ${
                mode === 'vanilla'
                  ? 'border-[var(--color-primary)] bg-[var(--color-primary-bg)]'
                  : 'border-[var(--color-border)] bg-[var(--color-surface-hover)] hover:bg-[var(--color-surface-active)]'
              }`}
            >
              <div className="flex items-center gap-2 text-sm font-medium text-[var(--color-text-primary)]">
                <Download className="w-4 h-4 text-[var(--color-primary)]" />
                {t('download.install.loaderVanilla', '原版')}
              </div>
              <p className="mt-1.5 text-xs text-[var(--color-text-tertiary)]">
                {t('gameManage.autoInstallVanillaDesc', '切回纯净原版启动，不删除 mods 目录中的文件')}
              </p>
            </button>
          </div>

          {mode === 'fabric' && (
            <div className="border-t border-[var(--color-border)] p-5 space-y-3">
              <div className="flex items-center justify-between">
                <span className="text-sm font-medium text-[var(--color-text-primary)]">
                  {t('gameManage.autoInstallSelectVersion', '选择 Fabric 版本')}
                </span>
                <button
                  type="button"
                  onClick={() => game.version_id && void loadFabricVersions(game.version_id, game.loader_version)}
                  disabled={versionsLoading || installing}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50 cursor-pointer"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${versionsLoading ? 'animate-spin' : ''}`} />
                  {t('games.refresh', '刷新')}
                </button>
              </div>

              {versionsLoading && versions.length === 0 ? (
                <div className="py-6 flex items-center justify-center gap-2 text-sm text-[var(--color-text-tertiary)]">
                  <Loader2 className="w-4 h-4 animate-spin" />
                  {t('loading.loading', '加载中...')}
                </div>
              ) : versionsError ? (
                <div className="py-3 flex items-center justify-between gap-3 text-xs text-[var(--color-error)]">
                  <span className="truncate">{versionsError}</span>
                  <button
                    type="button"
                    onClick={() => game.version_id && void loadFabricVersions(game.version_id, game.loader_version)}
                    className="px-2.5 py-1 rounded-md bg-[var(--color-surface-hover)] text-[var(--color-text-primary)] flex-shrink-0 cursor-pointer"
                  >
                    {t('download.retry', '重试')}
                  </button>
                </div>
              ) : versions.length === 0 ? (
                <p className="py-4 text-xs text-[var(--color-text-tertiary)]">
                  {t('download.install.loaderUnsupported', { loader: 'Fabric' })}
                </p>
              ) : (
                <div className="max-h-64 overflow-y-auto space-y-1 pr-1">
                  {versions.map(item => {
                    const active = selectedVersion === item.version;
                    return (
                      <button
                        key={item.version}
                        type="button"
                        disabled={installing}
                        onClick={() => setSelectedVersion(item.version)}
                        className={`w-full flex items-center justify-between px-3 py-2 rounded-lg text-sm border transition-colors cursor-pointer ${
                          active
                            ? 'border-[var(--color-primary)] bg-[var(--color-primary-bg)] text-[var(--color-primary)]'
                            : 'border-transparent bg-[var(--color-surface-hover)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-active)]'
                        }`}
                      >
                        <span className="font-mono">{item.version}</span>
                        <span className="flex items-center gap-2">
                          {item.stable && (
                            <span className="px-1.5 py-0.5 rounded-full text-[10px] bg-[var(--color-success-bg)] text-[var(--color-success)]">
                              {t('download.install.compatibility.testCompatible', '稳定')}
                            </span>
                          )}
                          {active && <Check className="w-4 h-4" />}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}
        </PageSection>

        {installing && progressEntry && (
          <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-5">
            <ProgressBar
              progress={progressEntry.progress}
              status={progressStatus}
              label={t('gameManage.autoInstallApplying', '正在应用...')}
              sublabel={progressEntry.step}
              size="md"
            />
          </PageSection>
        )}

        <button
          type="button"
          onClick={() => void handleApply()}
          disabled={applyDisabled}
          className="w-full py-3 rounded-xl flex items-center justify-center gap-2 text-sm font-medium bg-[var(--color-primary-bg)] text-[var(--color-primary)] hover:bg-[var(--color-primary-hover)] hover:text-white transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
        >
          {installing ? <Loader2 className="w-4 h-4 animate-spin" /> : <Download className="w-4 h-4" />}
          {installing
            ? t('gameManage.autoInstallApplying', '正在应用...')
            : t('gameManage.autoInstallApply', '应用到当前游戏')}
        </button>
      </div>
    </Page>
  );
};

export default GameAutoInstall;
