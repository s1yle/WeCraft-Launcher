import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { confirm, open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, Loader2, Puzzle, Trash2, Upload } from 'lucide-react';
import { Page, PageSection, useNotification } from '@/components/common';
import { useRouteParams } from '@/router/routeParams';
import { useManagedGame } from '@/hooks/useManagedGame';
import {
  deleteGameMod,
  importGameMods,
  listGameMods,
  openFolder,
  setGameModEnabled,
} from '@/helper/rustInvoke';
import type { ModEntry } from '@/api/types/content';
import { formatFileSize } from '@/utils/format';
import { filterByQuery, joinFsPath, summarizeEnabled } from '@/utils/gameContent';
import { getErrorMessage } from '@/utils/errorUtils';
import { ContentHeaderBar, ContentToolbar, ToggleSwitch } from './contentShared';

const GameMods: React.FC = () => {
  const { t } = useTranslation();
  const { gameId } = useRouteParams();
  const { game, loading: gameLoading } = useManagedGame(gameId);
  const { success, warning, error: notifyError } = useNotification();

  const [mods, setMods] = useState<ModEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [search, setSearch] = useState('');

  const loadMods = useCallback(async (gameName: string) => {
    setLoading(true);
    setLoadError(null);
    try {
      setMods(await listGameMods(gameName));
    } catch (e) {
      setLoadError(getErrorMessage(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (game?.name) void loadMods(game.name);
  }, [game?.name, loadMods]);

  const filtered = useMemo(
    () => filterByQuery(mods, search, m => [m.name, m.mod_id, m.file_name, m.version]),
    [mods, search],
  );
  const summary = useMemo(() => summarizeEnabled(mods), [mods]);

  const handleImport = async () => {
    if (!game || busyKey) return;
    setBusyKey('import');
    try {
      const selected = await open({
        directory: false,
        multiple: true,
        title: t('gameContent.importMods', '导入模组 (.jar)'),
        filters: [{ name: 'Minecraft Mods', extensions: ['jar'] }],
      });
      if (selected && selected.length > 0) {
        const result = await importGameMods(game.name, selected);
        if (result.skipped.length > 0) {
          warning(
            t('gameContent.importDone', { count: result.imported }),
            t('gameContent.importSkippedMsg', { count: result.skipped.length }),
          );
        } else {
          success(t('gameContent.importDone', { count: result.imported }));
        }
        await loadMods(game.name);
      }
    } catch (e) {
      notifyError(t('gameContent.importFailed', '导入失败'), getErrorMessage(e));
    } finally {
      setBusyKey(null);
    }
  };

  const handleToggle = async (item: ModEntry, next: boolean) => {
    if (!game || busyKey) return;
    setBusyKey(item.file_name);
    try {
      setMods(await setGameModEnabled(game.name, item.file_name, next));
    } catch (e) {
      notifyError(t('gameContent.operationFailed', '操作失败'), getErrorMessage(e));
    } finally {
      setBusyKey(null);
    }
  };

  const handleDelete = async (item: ModEntry) => {
    if (!game || busyKey) return;
    const ok = await confirm(
      t('gameContent.confirmDeleteModDesc', { name: item.name }),
      { title: t('gameContent.confirmDeleteModTitle', '删除模组'), kind: 'warning' },
    );
    if (!ok) return;
    setBusyKey(item.file_name);
    try {
      setMods(await deleteGameMod(game.name, item.file_name));
    } catch (e) {
      notifyError(t('gameContent.operationFailed', '操作失败'), getErrorMessage(e));
    } finally {
      setBusyKey(null);
    }
  };

  const handleOpenFolder = () => {
    if (!game) return;
    openFolder(joinFsPath(game.path, 'mods')).catch(e =>
      notifyError(t('gameContent.operationFailed', '操作失败'), getErrorMessage(e)),
    );
  };

  if (!game || gameLoading) {
    return (
      <Page className="flex-1 flex items-center justify-center">
        <Loader2 className="w-6 h-6 animate-spin text-[var(--color-text-tertiary)]" />
      </Page>
    );
  }

  return (
    <Page className="flex-1 overflow-y-auto">
      <div className="max-w-4xl mx-auto px-6 py-6 space-y-4">
        <ContentHeaderBar
          title={`${t('gameManage.mods', '模组')} · ${game.name}`}
          summary={t('gameContent.modsSummary', {
            total: summary.total,
            enabled: summary.enabled,
            disabled: summary.disabled,
          })}
          actions={
            <>
              <button
                type="button"
                onClick={handleOpenFolder}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs text-[var(--color-text-secondary)] bg-[var(--color-surface)] border border-[var(--color-border)] hover:bg-[var(--color-surface-hover)] cursor-pointer transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                {t('gameContent.openFolder', '打开文件夹')}
              </button>
              <button
                type="button"
                onClick={() => void handleImport()}
                disabled={busyKey !== null}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium bg-[var(--color-primary-bg)] text-[var(--color-primary)] hover:bg-[var(--color-primary-hover)] hover:text-white disabled:opacity-50 cursor-pointer transition-colors"
              >
                {busyKey === 'import' ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Upload className="w-3.5 h-3.5" />}
                {t('gameContent.importMods', '导入模组 (.jar)')}
              </button>
            </>
          }
        />

        <ContentToolbar
          search={search}
          onSearchChange={setSearch}
          searchPlaceholder={t('gameContent.searchMods', '搜索模组名称 / ID / 文件名...')}
          onRefresh={() => void loadMods(game.name)}
          loading={loading}
          refreshLabel={t('common.refresh', '刷新')}
        />

        {loadError ? (
          <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-8 text-center space-y-3">
            <p className="text-sm text-[var(--color-error)]">{loadError}</p>
            <button
              type="button"
              onClick={() => void loadMods(game.name)}
              className="px-3 py-1.5 rounded-lg text-xs bg-[var(--color-surface-hover)] text-[var(--color-text-primary)] cursor-pointer"
            >
              {t('gameContent.retry', '重试')}
            </button>
          </PageSection>
        ) : mods.length === 0 && !loading ? (
          <PageSection className="rounded-xl border border-dashed border-[var(--color-border)] bg-[var(--color-surface)] p-12 text-center space-y-3">
            <Puzzle className="w-10 h-10 mx-auto text-[var(--color-text-tertiary)] opacity-60" />
            <p className="text-sm text-[var(--color-text-tertiary)]">
              {t('gameContent.emptyMods', '暂无模组，点击上方导入 .jar 或将模组放入 mods 目录')}
            </p>
          </PageSection>
        ) : filtered.length === 0 ? (
          <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-8 text-center text-sm text-[var(--color-text-tertiary)]">
            {t('gameContent.emptySearch', '没有匹配搜索条件的结果')}
          </PageSection>
        ) : (
          <div className="space-y-2 pb-8">
            {filtered.map(item => {
              const rowBusy = busyKey === item.file_name;
              return (
                <PageSection
                  key={item.file_name}
                  className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] px-4 py-3 hover:border-[var(--color-primary)]/40 transition-colors"
                >
                  <div className="flex items-center gap-3">
                    <div className="w-10 h-10 rounded-lg bg-[var(--color-surface-active)] flex items-center justify-center flex-shrink-0">
                      {rowBusy ? (
                        <Loader2 className="w-4 h-4 animate-spin text-[var(--color-primary)]" />
                      ) : (
                        <Puzzle className={`w-5 h-5 ${item.enabled ? 'text-[var(--color-primary)]' : 'text-[var(--color-text-tertiary)]'}`} />
                      )}
                    </div>
                    <div className="flex-1 min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className={`text-sm font-medium truncate ${item.enabled ? 'text-[var(--color-text-primary)]' : 'text-[var(--color-text-tertiary)]'}`}>
                          {item.name}
                        </span>
                        {item.loader_hint !== 'unknown' && (
                          <span className="px-1.5 py-0.5 rounded text-[10px] uppercase font-medium bg-[var(--color-surface-active)] text-[var(--color-text-secondary)]">
                            {item.loader_hint}
                          </span>
                        )}
                        {item.version && (
                          <span className="text-xs font-mono text-[var(--color-text-tertiary)]">{item.version}</span>
                        )}
                        {item.mod_id && item.mod_id !== item.name && (
                          <span className="text-xs text-[var(--color-text-tertiary)]">[{item.mod_id}]</span>
                        )}
                      </div>
                      <p className="text-xs text-[var(--color-text-tertiary)] truncate mt-0.5">
                        {item.file_name} · {formatFileSize(item.size)}
                      </p>
                    </div>
                    <div className="flex items-center gap-3 flex-shrink-0">
                      <span className="text-xs text-[var(--color-text-tertiary)] hidden sm:inline">
                        {item.enabled
                          ? t('gameContent.enabled', '已启用')
                          : t('gameContent.disabled', '已禁用')}
                      </span>
                      <ToggleSwitch
                        checked={item.enabled}
                        disabled={busyKey !== null}
                        onChange={(next) => void handleToggle(item, next)}
                        label={t('gameContent.toggleModLabel', '启用或禁用模组')}
                      />
                      <button
                        type="button"
                        onClick={() => void handleDelete(item)}
                        disabled={busyKey !== null}
                        title={t('gameContent.delete', '删除')}
                        className="p-1.5 rounded-lg text-[var(--color-text-tertiary)] hover:text-[var(--color-error)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50 cursor-pointer transition-colors"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  </div>
                </PageSection>
              );
            })}
          </div>
        )}
      </div>
    </Page>
  );
};

export default GameMods;
