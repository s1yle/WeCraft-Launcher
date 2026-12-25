export const BROWSE_ACTION_SUBDIRS: Record<string, string> = {
  'ctx-version': '',
  'ctx-mods': 'mods',
  'ctx-resourcepacks': 'resourcepacks',
  'ctx-saves': 'saves',
  'ctx-shaders': 'shaderpacks',
  'ctx-screenshots': 'screenshots',
  'ctx-config': 'config',
  'ctx-logs': 'logs',
};

export const MANAGE_ACTION_IDS = [
  'ctx-script',
  'ctx-rename',
  'ctx-copy',
  'ctx-export',
  'ctx-delete',
] as const;

export type GameNameValidationError = 'empty' | 'duplicate' | 'invalid_chars' | null;

export function getBrowseSubdir(actionId: string): string | null {
  if (!Object.prototype.hasOwnProperty.call(BROWSE_ACTION_SUBDIRS, actionId)) {
    return null;
  }
  return BROWSE_ACTION_SUBDIRS[actionId];
}

export function isKnownGameActionId(actionId: string): boolean {
  return getBrowseSubdir(actionId) !== null || (MANAGE_ACTION_IDS as readonly string[]).includes(actionId);
}

export function suggestCopyName(sourceName: string, existingNames: readonly string[]): string {
  const base = sourceName.trim() || 'game';
  const lowerExisting = new Set(existingNames.map((n) => n.trim().toLowerCase()));
  const first = `${base}-copy`;
  if (!lowerExisting.has(first.toLowerCase())) return first;
  let index = 2;
  while (lowerExisting.has(`${base}-copy-${index}`.toLowerCase())) {
    index += 1;
  }
  return `${base}-copy-${index}`;
}

export function ensureModpackExtension(path: string): string {
  const lower = path.trim().toLowerCase();
  if (lower.endsWith('.mrpack') || lower.endsWith('.zip')) return path;
  return `${path}.mrpack`;
}

export function validateGameNameInput(
  value: string,
  existingNames: readonly string[],
): GameNameValidationError {
  const trimmed = value.trim();
  if (!trimmed) return 'empty';
  if (/[\\/:*?"<>|\0]/.test(trimmed) || trimmed === '.' || trimmed === '..' || trimmed.endsWith('.')) {
    return 'invalid_chars';
  }
  if (existingNames.some((name) => name.trim().toLowerCase() === trimmed.toLowerCase())) {
    return 'duplicate';
  }
  return null;
}
