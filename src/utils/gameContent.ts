export function filterByQuery<T>(
  items: readonly T[],
  query: string,
  fields: (item: T) => Array<string | null | undefined>,
): T[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...items];
  return items.filter((item) =>
    fields(item).some((field) => field?.toLowerCase().includes(q)),
  );
}

export function summarizeEnabled(items: readonly { enabled: boolean }[]): {
  total: number;
  enabled: number;
  disabled: number;
} {
  const enabled = items.filter((i) => i.enabled).length;
  return {
    total: items.length,
    enabled,
    disabled: items.length - enabled,
  };
}

export function joinFsPath(base: string, ...parts: string[]): string {
  const trimmedBase = base.replace(/[\\/]+$/, '');
  const sep = base.includes('\\') ? '\\' : '/';
  const cleanParts = parts.filter(Boolean).map((p) => p.replace(/^[\\/]+|[\\/]+$/g, ''));
  return [trimmedBase, ...cleanParts].join(sep);
}
