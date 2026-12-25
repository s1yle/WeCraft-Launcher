import { describe, expect, it } from 'vitest';
import {
  ensureModpackExtension,
  getBrowseSubdir,
  isKnownGameActionId,
  suggestCopyName,
  validateGameNameInput,
} from './gameMenuActions';

describe('gameMenuActions helpers', () => {
  it('浏览动作映射到正确子目录，空串代表实例根目录，未知返回 null', () => {
    expect(getBrowseSubdir('ctx-version')).toBe('');
    expect(getBrowseSubdir('ctx-mods')).toBe('mods');
    expect(getBrowseSubdir('ctx-shaders')).toBe('shaderpacks');
    expect(getBrowseSubdir('ctx-missing')).toBeNull();
    expect(isKnownGameActionId('ctx-export')).toBe(true);
    expect(isKnownGameActionId('unknown')).toBe(false);
  });

  it('复制命名自动避开同名与大小写冲突', () => {
    expect(suggestCopyName('Survival', [])).toBe('Survival-copy');
    expect(suggestCopyName('Survival', ['survival-copy'])).toBe('Survival-copy-2');
    expect(suggestCopyName('Survival', ['Survival-copy', 'Survival-copy-2'])).toBe('Survival-copy-3');
  });

  it('整合包导出扩展名归一化', () => {
    expect(ensureModpackExtension('/tmp/my-pack')).toBe('/tmp/my-pack.mrpack');
    expect(ensureModpackExtension('/tmp/my-pack.mrpack')).toBe('/tmp/my-pack.mrpack');
    expect(ensureModpackExtension('/tmp/my-pack.zip')).toBe('/tmp/my-pack.zip');
  });

  it('游戏名校验覆盖空名、非法字符与重名', () => {
    expect(validateGameNameInput('  ', [])).toBe('empty');
    expect(validateGameNameInput('bad/name', [])).toBe('invalid_chars');
    expect(validateGameNameInput('MyGame', ['mygame'])).toBe('duplicate');
    expect(validateGameNameInput('MyGame-2', ['MyGame'])).toBeNull();
  });
});
