import { describe, expect, it } from 'vitest';
import { filterByQuery, joinFsPath, summarizeEnabled } from './gameContent';

describe('filterByQuery', () => {
  const items = [
    { name: 'Sodium', modId: 'sodium', file: 'sodium-0.6.jar' },
    { name: '李芒果空岛', modId: 'skyblock', file: 'skyblock.jar' },
  ];

  it('空关键词返回全部副本', () => {
    const res = filterByQuery(items, '  ', i => [i.name]);
    expect(res).toHaveLength(2);
    expect(res).not.toBe(items);
  });

  it('按任意字段忽略大小写与中文匹配', () => {
    expect(filterByQuery(items, 'SODIUM', i => [i.name, i.modId, i.file])).toHaveLength(1);
    expect(filterByQuery(items, '空岛', i => [i.name, i.modId])).toHaveLength(1);
    expect(filterByQuery(items, 'nope', i => [i.name])).toHaveLength(0);
  });
});

describe('summarizeEnabled', () => {
  it('统计启用与禁用数量', () => {
    expect(summarizeEnabled([{ enabled: true }, { enabled: false }, { enabled: true }])).toEqual({
      total: 3,
      enabled: 2,
      disabled: 1,
    });
    expect(summarizeEnabled([])).toEqual({ total: 0, enabled: 0, disabled: 0 });
  });
});

describe('joinFsPath', () => {
  it('自动选择分隔符并清理首尾斜杠', () => {
    expect(joinFsPath('C:\\mc\\.minecraft\\', 'mods')).toBe('C:\\mc\\.minecraft\\mods');
    expect(joinFsPath('/Users/a/.minecraft/', 'saves', 'World/')).toBe('/Users/a/.minecraft/saves/World');
  });
});
