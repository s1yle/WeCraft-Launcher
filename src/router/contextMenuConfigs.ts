import {
  FolderOpen,
  Puzzle,
  PackageOpen,
  Map,
  FolderSearch,
  FileText,
  Edit3,
  Copy,
  Trash2,
  FileDown,
} from 'lucide-react';
import type { TFunction } from 'i18next';
import { confirm, save } from '@tauri-apps/plugin-dialog';
import i18n from '@/helper/i18n';
import { logger } from '@/helper/logger';
import { useGameStore } from '@/stores/gameStore';
import {
  deleteGame,
  duplicateGame,
  exportGameModpack,
  generateGameLaunchScript,
  openFolder,
  renameGame,
} from '@/helper/rustInvoke';
import type { Game } from '@/api/types/game';
import { notify } from '@/components/common/NotificationProvider';
import { prompt } from '@/components/common/popup/InputDialogProvider';
import type { ContextMenuItemData } from '@/components/common/ContextMenu';
import { getErrorMessage } from '@/utils/errorUtils';
import { formatFileSize } from '@/utils/format';
import {
  ensureModpackExtension,
  getBrowseSubdir,
  isKnownGameActionId,
  suggestCopyName,
  validateGameNameInput,
  type GameNameValidationError,
} from '@/utils/gameMenuActions';
import { navigateTo } from './navigationBridge';

const joinPath = (base: string, sub: string): string => {
  if (!sub) return base;
  const trimmed = base.replace(/[\\/]+$/, '');
  const sep = base.includes('\\') ? '\\' : '/';
  return `${trimmed}${sep}${sub}`;
};

export function buildGameBrowseContextItems(t: TFunction): ContextMenuItemData[] {
  return [
    { id: 'ctx-version', label: t('gameManage.browseVersionDir', '版本目录'), icon: FolderOpen },
    { id: 'ctx-mods', label: t('gameManage.browseModsDir', '模组文件夹'), icon: Puzzle },
    { id: 'ctx-resourcepacks', label: t('gameManage.browseResourcePacksDir', '材质包文件夹'), icon: PackageOpen },
    { id: 'ctx-saves', label: t('gameManage.browseSavesDir', '世界文件夹'), icon: Map },
    { id: 'ctx-shaders', label: t('gameManage.browseShadersDir', '光影文件夹'), icon: FolderSearch },
    { id: 'ctx-screenshots', label: t('gameManage.browseScreenshotsDir', '截图文件夹'), icon: FolderSearch },
    { id: 'ctx-config', label: t('gameManage.browseConfigDir', '配置文件夹'), icon: FolderSearch },
    { id: 'ctx-logs', label: t('gameManage.browseLogsDir', '日志文件夹'), icon: FolderSearch },
  ];
}

export function buildGameManageContextItems(t: TFunction): ContextMenuItemData[] {
  return [
    { id: 'ctx-rename', label: t('gameManage.manageRename', '重命名该游戏'), icon: Edit3 },
    { id: 'ctx-copy', label: t('gameManage.manageCopy', '复制游戏'), icon: Copy },
    { id: 'ctx-script', label: t('gameManage.manageGenerateScript', '生成启动脚本'), icon: FileText },
    { id: 'ctx-export', label: t('gameManage.manageExport', '导出整合包'), icon: FileDown },
  ];
}

export function buildGameFullContextItems(t: TFunction): ContextMenuItemData[] {
  return [
    ...buildGameBrowseContextItems(t),
    { id: 'sep-browse-manage', label: '', divider: true },
    ...buildGameManageContextItems(t),
    { id: 'sep-delete', label: '', divider: true },
    { id: 'ctx-delete', label: t('gameManage.manageDelete', '删除该游戏'), icon: Trash2, danger: true },
  ];
}

function formatNameError(code: GameNameValidationError): string | null {
  switch (code) {
    case 'empty':
      return i18n.t('gameManage.nameEmpty', '名称不能为空');
    case 'duplicate':
      return i18n.t('gameManage.nameDuplicate', '该名称已存在');
    case 'invalid_chars':
      return i18n.t('gameManage.nameInvalidChars', '名称包含非法字符（如 \\ / : * ? " < > |）');
    default:
      return null;
  }
}

export async function runRenameGameFlow(game: Game): Promise<void> {
  const otherNames = useGameStore
    .getState()
    .games.filter(g => g.id !== game.id)
    .map(g => g.name);

  const input = await prompt({
    title: i18n.t('gameManage.manageRename', '重命名该游戏'),
    message: i18n.t('gameManage.renameDesc', '输入新的游戏名称（同时重命名游戏目录）'),
    initialValue: game.name,
    validate: (value) => formatNameError(validateGameNameInput(value, otherNames)),
  });
  if (input === null) return;
  const newName = input.trim();
  if (newName === game.name) return;

  try {
    const updated = await renameGame(game.name, newName);
    await useGameStore.getState().refresh();
    useGameStore.getState().setSelectedGame(updated.id);
    notify.success(i18n.t('gameManage.manageRename', '重命名该游戏'), newName);
  } catch (e) {
    notify.error(i18n.t('gameManage.renameFailed', '重命名失败'), getErrorMessage(e));
  }
}

export async function runDuplicateGameFlow(game: Game): Promise<void> {
  const existingNames = useGameStore.getState().games.map(g => g.name);
  const defaultName = suggestCopyName(game.name, existingNames);

  const input = await prompt({
    title: i18n.t('gameManage.manageCopy', '复制游戏'),
    message: i18n.t('gameManage.copyDesc', '复制整个实例目录与设置为新实例，输入新名称'),
    initialValue: defaultName,
    validate: (value) => formatNameError(validateGameNameInput(value, existingNames)),
  });
  if (input === null) return;
  const newName = input.trim();

  try {
    const created = await duplicateGame(game.name, newName);
    await useGameStore.getState().refresh();
    useGameStore.getState().setSelectedGame(created.id);
    notify.success(i18n.t('gameManage.copySuccess', '游戏已复制'), newName);
  } catch (e) {
    notify.error(i18n.t('gameManage.copyFailed', '复制游戏失败'), getErrorMessage(e));
  }
}

export async function executeGameMenuAction(
  actionId: string,
  targetGame?: Game | null,
): Promise<void> {
  const t = i18n.t.bind(i18n);
  if (!isKnownGameActionId(actionId)) {
    logger.warn(`未知游戏菜单动作: ${actionId}`);
    return;
  }

  const game = targetGame ?? useGameStore.getState().getSelectedGame();
  if (!game) {
    notify.error(t('gameInfo.selectGame', '请先选择游戏'));
    return;
  }

  const subdir = getBrowseSubdir(actionId);
  if (subdir !== null) {
    try {
      await openFolder(subdir ? joinPath(game.path, subdir) : game.path);
    } catch (e) {
      notify.error(t('games.openFolderFailed', '打开目录失败'), getErrorMessage(e));
    }
    return;
  }

  switch (actionId) {
    case 'ctx-rename':
      await runRenameGameFlow(game);
      break;

    case 'ctx-copy':
      await runDuplicateGameFlow(game);
      break;

    case 'ctx-script': {
      try {
        const scriptPath = await generateGameLaunchScript(game.name);
        notify.success(
          t('gameManage.manageGenerateScript', '生成启动脚本'),
          t('gameManage.scriptSavedTo', { path: scriptPath, defaultValue: '已生成启动脚本：{{path}}' }),
        );
      } catch (e) {
        notify.error(t('gameManage.scriptFailed', '生成启动脚本失败'), getErrorMessage(e));
      }
      break;
    }

    case 'ctx-export': {
      try {
        const selected = await save({
          defaultPath: `${game.name}.mrpack`,
          filters: [{ name: 'Modrinth Modpack (.mrpack)', extensions: ['mrpack'] }],
        });
        if (!selected) return;
        const outputPath = ensureModpackExtension(selected);
        const info = await exportGameModpack(game.name, outputPath);
        const baseName = info.output_path.split(/[\\/]/).pop() ?? info.output_path;
        notify.success(
          t('gameManage.manageExport', '导出整合包'),
          t('gameManage.exportSavedTo', {
            name: baseName,
            size: formatFileSize(info.size_bytes),
            defaultValue: '已导出整合包：{{name}} ({{size}})',
          }),
        );
      } catch (e) {
        notify.error(t('gameManage.exportFailed', '导出整合包失败'), getErrorMessage(e));
      }
      break;
    }

    case 'ctx-delete': {
      const confirmed = await confirm(
        t('games.confirmDeleteDescWithFiles', {
          name: game.name,
          defaultValue: '确定要永久删除游戏“{{name}}”吗？整个实例目录（含存档与模组）都会被删除，此操作不可恢复！',
        }),
        { title: t('games.confirmDeleteTitle', '删除游戏'), kind: 'warning' },
      );
      if (!confirmed) return;
      try {
        await deleteGame(game.name, true);
        await useGameStore.getState().refresh();
        if (window.location.pathname.startsWith('/game-manage/')) {
          navigateTo('/game-list');
        }
        notify.success(t('notification.gameDeleted', '游戏已删除'), game.name);
      } catch (e) {
        notify.error(t('games.deleteFailed', '删除失败'), getErrorMessage(e));
      }
      break;
    }
  }
}
