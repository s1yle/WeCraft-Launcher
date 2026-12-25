import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { confirm } from '@tauri-apps/plugin-dialog';
import { Archive, FolderOpen, Loader2, Lock, Map, Trash2 } from 'lucide-react';
import { Page, PageSection, useNotification } from '@/components/common';
import { useRouteParams } from '@/router/routeParams';
import { useManagedGame } from '@/hooks/useManagedGame';
import {
  backupGameWorld,
  deleteGameWorld,
  listGameWorlds,
  openFolder,
} from '@/helper/rustInvoke';
import type { WorldEntry } from '@/api/types/content';
import { formatFileSize } from '@/utils/format';
import { filterByQuery, joinFsPath } from '@/utils/gameContent';
import { getErrorMessage } from '@/utils/errorUtils';
import { ContentHeaderBar, ContentToolbar } from './contentShared';

const GameWorlds: React.FC = () => {
  const { t } = useTranslation();
  const { gameId } = useRouteParams();
  const { game, loading: gameLoading } = useManagedGame(gameId);
  const { success, error: notifyError } = useNotification();

  const [worlds, setWorlds] = useState<WorldEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [busyFolder, setBusyFolder] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [search, setSearch] = useState('');

  const loadWorlds = useCallback(async (gameName: string) => {
    setLoading(true);
    setLoadError(null);
    try {
      setWorlds(await listGameWorlds(gameName));
    } catch (e) {
      setLoadError(getErrorMessage(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (game?.name) void loadWorlds(game.name);
  }, [game?.name, loadWorlds]);

  const filtered = useMemo(
    () => filterByQuery(worlds, search, w => [w.name, w.folder_name]),
    [worlds, search],
  );

  const handleBackup = async (item: WorldEntry) => {
    if (!game || busyFolder) return;
    setBusyFolder(item.folder_name);
    try {
      const info = await backupGameWorld(game.name, item.folder_name);
      success(
        t('gameContent.backupSuccess', '世界备份成功'),
        t('gameContent.backupSavedTo', {
          name: info.file_name,
          size: formatFileSize(info.size_bytes),
        }),
      );
    } catch (e) {
      notifyError(t('gameContent.operationFailed', '操作失败'), getErrorMessage(e));
    } finally {
      setBusyFolder(null);
    }
  };

  const handleDelete = async (item: WorldEntry) => {
    if (!game || busyFolder) return;
    const ok = await confirm(
      t('gameContent.confirmDeleteWorldDesc', { name: item.name }),
      { title: t('gameContent.confirmDeleteWorldTitle', '永久删除世界'), kind: 'warning' },
    );
    if (!ok) return;
    setBusyFolder(item.folder_name);
    try {
      setWorlds(await deleteGameWorld(game.name, item.folder_name));
    } catch (e) {
      notifyError(t('gameContent.operationFailed', '操作失败'), getErrorMessage(e));
    } finally {
      setBusyFolder(null);
    }
  };

  const openSubdir = (sub: string) => {
    if (!game) return;
    openFolder(joinFsPath(game.path, ...sub.split('/'))).catch(e =>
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
          title={`${t('gameManage.worlds', '世界')} · ${game.name}`}
          summary={t('gameContent.worldsSummary', { total: worlds.length })}
          actions={
            <>
              <button
                type="button"
                onClick={() => openSubdir('backups')}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs text-[var(--color-text-secondary)] bg-[var(--color-surface)] border border-[var(--color-border)] hover:bg-[var(--color-surface-hover)] cursor-pointer transition-colors"
              >
                <Archive className="w-3.5 h-3.5" />
                {t('gameContent.openBackups', '打开备份目录')}
              </button>
              <button
                type="button"
                onClick={() => openSubdir('saves')}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs text-[var(--color-text-secondary)] bg-[var(--color-surface)] border border-[var(--color-border)] hover:bg-[var(--color-surface-hover)] cursor-pointer transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                {t('gameContent.openSaves', '打开存档目录')}
              </button>
            </>
          }
        />

        <ContentToolbar
          search={search}
          onSearchChange={setSearch}
          searchPlaceholder={t('gameContent.searchWorlds', '搜索世界...')}
          onRefresh={() => void loadWorlds(game.name)}
          loading={loading}
          refreshLabel={t('common.refresh', '刷新')}
        />

        {loadError ? (
          <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-8 text-center space-y-3">
            <p className="text-sm text-[var(--color-error)]">{loadError}</p>
            <button
              type="button"
              onClick={() => void loadWorlds(game.name)}
              className="px-3 py-1.5 rounded-lg text-xs bg-[var(--color-surface-hover)] text-[var(--color-text-primary)] cursor-pointer"
            >
              {t('gameContent.retry', '重试')}
            </button>
          </PageSection>
        ) : worlds.length === 0 && !loading ? (
          <PageSection className="rounded-xl border border-dashed border-[var(--color-border)] bg-[var(--color-surface)] p-12 text-center space-y-3">
            <Map className="w-10 h-10 mx-auto text-[var(--color-text-tertiary)] opacity-60" />
            <p className="text-sm text-[var(--color-text-tertiary)]">
              {t('gameContent.emptyWorlds', '未找到世界存档（仅显示包含 level.dat 的目录）')}
            </p>
          </PageSection>
        ) : filtered.length === 0 ? (
          <PageSection className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-8 text-center text-sm text-[var(--color-text-tertiary)]">
            {t('gameContent.emptySearch', '没有匹配搜索条件的结果')}
          </PageSection>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3 pb-8">
            {filtered.map(item => {
              const rowBusy = busyFolder === item.folder_name;
              return (
                <PageSection
                  key={item.folder_name}
                  className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 hover:border-[var(--color-primary)]/40 transition-colors"
                >
                  <div className="flex items-start gap-3">
                    <div className="w-14 h-14 rounded-lg bg-[var(--color-surface-active)] flex items-center justify-center flex-shrink-0 overflow-hidden">
                      {item.icon_data_url ? (
                        <img src={item.icon_data_url} alt={item.name} className="w-full h-full object-cover [image-rendering:pixelated]" />
                      ) : (
                        <Map className="w-7 h-7 text-[var(--color-text-tertiary)]" />
                      )}
                    </div>
                    <div className="flex-1 min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-sm font-semibold text-[var(--color-text-primary)] truncate">{item.name}</span>
                        {item.is_running && (
                          <span
                            title={t('gameContent.worldLockedTip', '世界正在被游戏占用，请先退出该世界')}
                            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10px] bg-[var(--color-warning-bg,var(--color-surface-active))] text-[var(--color-text-secondary)] flex-shrink-0"
                          >
                            <Lock className="w-2.5 h-2.5" />
                            {t('gameContent.running', '运行中')}
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-[var(--color-text-tertiary)] mt-1">
                        {formatFileSize(item.size_bytes)}
                        {item.modified_at
                          ? ` · ${new Date(item.modified_at * 1000).toLocaleString()}`
                          : ''}
                      </p>
                    </div>
                  </div>

                  <div className="mt-3 pt-3 border-t border-[var(--color-border)] flex items-center justify-end gap-2">
                    <button
                      type="button"
                      onClick={() => openSubdir(`saves/${item.folder_name}`)}
                      className="p-1.5 rounded-lg text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] cursor-pointer transition-colors"
                      title={t('gameContent.openFolder', '打开文件夹')}
                    >
                      <FolderOpen className="w-4 h-4" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleBackup(item)}
                      disabled={busyFolder !== null || item.is_running}
                      title={item.is_running ? t('gameContent.worldLockedTip', '世界正在被游戏占用，请先退出该世界') : undefined}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs text-[var(--color-primary)] bg-[var(--color-primary-bg)] hover:bg-[var(--color-primary-hover)] hover:text-white disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed transition-colors"
                    >
                      {rowBusy ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Archive className="w-3.5 h-3.5" />}
                      {rowBusy
                        ? t('gameContent.backingUp', '备份中...')
                        : t('gameContent.backup', '备份')}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDelete(item)}
                      disabled={busyFolder !== null || item.is_running}
                      title={item.is_running ? t('gameContent.worldLockedTip', '世界正在被游戏占用，请先退出该世界') : t('gameContent.delete', '删除')}
                      className="p-1.5 rounded-lg text-[var(--color-text-tertiary)] hover:text-[var(--color-error)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed transition-colors"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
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

export default GameWorlds;
