import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import {
  parseVersion,
  formatVersion,
  bumpVersion,
  compareSemVer,
  validateVersionBump,
  replaceCargoLockVersion,
  verifyReleaseTag,
} from './bump-version.js';

describe('parseVersion', () => {
  it('解析标准版本号', () => {
    assert.deepEqual(parseVersion('1.2.3'), {
      major: 1, minor: 2, patch: 3, preRelease: null, preReleaseNumber: 0,
    });
  });

  it('解析预发布版本号', () => {
    assert.deepEqual(parseVersion('0.2.0-beta.5'), {
      major: 0, minor: 2, patch: 0, preRelease: 'beta', preReleaseNumber: 5,
    });
    assert.deepEqual(parseVersion('1.0.0-alpha-beta.1'), {
      major: 1, minor: 0, patch: 0, preRelease: 'alpha-beta', preReleaseNumber: 1,
    });
  });

  it('拒绝非法格式', () => {
    assert.throws(() => parseVersion('invalid'), /无效的版本号格式/);
    assert.throws(() => parseVersion('1.2'), /无效的版本号格式/);
  });
});

describe('formatVersion', () => {
  it('格式化正式版与预发布版', () => {
    assert.equal(formatVersion({ major: 1, minor: 2, patch: 3, preRelease: null, preReleaseNumber: 0 }), '1.2.3');
    assert.equal(formatVersion({ major: 0, minor: 1, patch: 0, preRelease: 'rc', preReleaseNumber: 3 }), '0.1.0-rc.3');
  });
});

describe('compareSemVer', () => {
  it('遵循 SemVer 优先级', () => {
    assert.equal(compareSemVer('1.0.0', '1.0.0'), 0);
    assert.ok(compareSemVer('2.0.0', '1.9.9') > 0);
    assert.ok(compareSemVer('1.0.0', '1.0.0-rc.1') > 0);
    assert.ok(compareSemVer('1.0.0-beta.1', '1.0.0-alpha.9') > 0);
    assert.ok(compareSemVer('1.0.0-rc.1', '1.0.0-beta.9') > 0);
    assert.ok(compareSemVer('1.0.0-alpha.2', '1.0.0-alpha.10') < 0);
  });
});

describe('bumpVersion', () => {
  const parse = (v, type, stage) => formatVersion(bumpVersion(parseVersion(v), type, stage));

  it('支持正式版递增', () => {
    assert.equal(parse('1.2.3', 'patch'), '1.2.4');
    assert.equal(parse('1.2.3', 'minor'), '1.3.0');
    assert.equal(parse('1.2.3', 'major'), '2.0.0');
  });

  it('支持 pre* 预发布递增', () => {
    assert.equal(parse('0.1.0', 'prepatch', 'alpha'), '0.1.1-alpha.0');
    assert.equal(parse('0.1.0', 'preminor', 'beta'), '0.2.0-beta.0');
    assert.equal(parse('0.1.0', 'premajor', 'rc'), '1.0.0-rc.0');
  });

  it('同阶段递增序号，跨阶段从 0 开始', () => {
    assert.equal(parse('0.1.0', 'prerelease', 'alpha'), '0.1.1-alpha.0');
    assert.equal(parse('0.1.0-alpha.1', 'prerelease', 'alpha'), '0.1.0-alpha.2');
    assert.equal(parse('0.1.0-alpha.5', 'prerelease', 'beta'), '0.1.0-beta.0');
    assert.equal(parse('0.1.0-beta.2', 'prerelease', 'rc'), '0.1.0-rc.0');
    assert.equal(parse('0.1.0-beta.2', 'prerelease', 'beta'), '0.1.0-beta.3');
  });

  it('禁止预发布阶段倒退或未知阶段', () => {
    assert.throws(() => parse('0.1.0-beta.1', 'prerelease', 'alpha'), /预发布阶段不能倒退/);
    assert.throws(() => parse('0.1.0-rc.1', 'prerelease', 'beta'), /预发布阶段不能倒退/);
    assert.throws(() => parse('0.1.0', 'prerelease', 'unknown'), /未知的预发布阶段/);
  });

  it('release 清除预发布后缀，reset 重置到初始 alpha', () => {
    assert.equal(parse('0.1.0-rc.2', 'release'), '0.1.0');
    assert.equal(parse('2.5.10-beta.3', 'reset', 'alpha'), '0.1.0-alpha.1');
  });
});

describe('validateVersionBump', () => {
  it('阻止降级与原地不动', () => {
    validateVersionBump('0.1.0-alpha.1', '0.1.0-alpha.2');
    validateVersionBump('0.1.0-rc.1', '0.1.0');
    assert.throws(() => validateVersionBump('0.2.0', '0.1.0'), /版本号不能降级/);
    assert.throws(() => validateVersionBump('0.1.0-alpha.1', '0.1.0-alpha.1'), /版本号没有变化/);
  });
});

describe('replaceCargoLockVersion', () => {
  const lockContent = [
    'version = 4',
    '',
    '[[package]]',
    'name = "other-crate"',
    'version = "0.1.0"',
    '',
    '[[package]]',
    'name = "WeCraft-Launcher"',
    'version = "0.1.0"',
    'dependencies = [',
    ' "serde",',
    ']',
    '',
  ].join('\n');

  it('只更新目标包的版本号', () => {
    const updated = replaceCargoLockVersion(lockContent, '0.2.0-beta.1');
    assert.match(updated, /name = "other-crate"\nversion = "0\.1\.0"/);
    assert.match(updated, /name = "WeCraft-Launcher"\nversion = "0\.2\.0-beta\.1"/);
  });

  it('找不到目标包时抛错', () => {
    assert.throws(() => replaceCargoLockVersion(lockContent, '0.2.0', 'missing-pkg'), /无法从 Cargo.lock/);
  });
});

describe('verifyReleaseTag', () => {
  function makeFixture(version = '0.2.0-beta.1', overrides = {}) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wecraft-ver-test-'));
    const pkgV = overrides.pkg ?? version;
    const tauriV = overrides.tauri ?? version;
    const cargoV = overrides.cargo ?? version;
    fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ version: pkgV }));
    fs.mkdirSync(path.join(dir, 'src-tauri'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'src-tauri', 'tauri.conf.json'), JSON.stringify({ version: tauriV }));
    fs.writeFileSync(path.join(dir, 'src-tauri', 'Cargo.toml'), `[package]\nname = "WeCraft-Launcher"\nversion = "${cargoV}"\n`);
    return dir;
  }

  it('tag 与三处版本一致时通过', (t) => {
    const dir = makeFixture();
    t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
    assert.equal(verifyReleaseTag('v0.2.0-beta.1', dir), '0.2.0-beta.1');
  });

  it('tag 前缀、格式或版本不一致时拒绝', (t) => {
    const dir = makeFixture();
    t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
    assert.throws(() => verifyReleaseTag('0.2.0-beta.1', dir), /必须以 v 开头/);
    assert.throws(() => verifyReleaseTag('v0.2.0-preview.1', dir), /格式不合法/);
    assert.throws(() => verifyReleaseTag('v0.2.1-beta.1', dir), /tag 与文件版本不一致/);
    const badDir = makeFixture('0.2.0-beta.1', { tauri: '0.2.0' });
    t.after(() => fs.rmSync(badDir, { recursive: true, force: true }));
    assert.throws(() => verifyReleaseTag('v0.2.0-beta.1', badDir), /tag 与文件版本不一致/);
  });
});
