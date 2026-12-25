import { describe, expect, it } from 'vitest';
import { isAutoInstallSupportedLoader, pickDefaultLoaderVersion } from './loaderVersion';

describe('pickDefaultLoaderVersion', () => {
  const list = [
    { version: '0.20.1-beta', stable: false },
    { version: '0.16.9', stable: true },
    { version: '0.16.8', stable: true },
  ];

  it('空列表返回 null', () => {
    expect(pickDefaultLoaderVersion([], '0.16.9')).toBeNull();
  });

  it('优先保留已安装且存在于列表的版本', () => {
    expect(pickDefaultLoaderVersion(list, '0.16.8')).toBe('0.16.8');
    expect(pickDefaultLoaderVersion(list, '0.20.1-beta')).toBe('0.20.1-beta');
  });

  it('未安装时优先选第一个稳定版，无稳定版退到第一个', () => {
    expect(pickDefaultLoaderVersion(list, null)).toBe('0.16.9');
    expect(pickDefaultLoaderVersion(list, '0.99.0')).toBe('0.16.9');
    expect(pickDefaultLoaderVersion([{ version: '1.0-beta', stable: false }])).toBe('1.0-beta');
  });
});

describe('isAutoInstallSupportedLoader', () => {
  it('仅原版与 Fabric 视为支持自动安装', () => {
    expect(isAutoInstallSupportedLoader(null)).toBe(true);
    expect(isAutoInstallSupportedLoader('Vanilla')).toBe(true);
    expect(isAutoInstallSupportedLoader('Fabric')).toBe(true);
    expect(isAutoInstallSupportedLoader('Forge')).toBe(false);
    expect(isAutoInstallSupportedLoader('NeoForge')).toBe(false);
    expect(isAutoInstallSupportedLoader('OptiFine')).toBe(false);
  });
});
