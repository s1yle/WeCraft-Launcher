import fs from 'fs';
import path from 'path';
import { execFileSync } from 'child_process';
import { fileURLToPath } from 'url';
import readline from 'readline';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

const PACKAGE_JSON_PATH = path.join(__dirname, '../package.json');
const TAURI_CONF_PATH = path.join(__dirname, '../src-tauri/tauri.conf.json');
const CARGO_TOML_PATH = path.join(__dirname, '../src-tauri/Cargo.toml');
const CARGO_LOCK_PATH = path.join(__dirname, '../src-tauri/Cargo.lock');
const PRE_RELEASE_STAGES = { alpha: 0, beta: 1, rc: 2 };

const VERSION_REGEX = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+)(?:\.([0-9A-Za-z-]+)))?$/;

function parseVersion(version) {
  const match = version.match(VERSION_REGEX);
  if (!match) {
    throw new Error(`无效的版本号格式: ${version}（应符合 SemVer 2.0.0 规范）`);
  }

  return {
    major: parseInt(match[1], 10),
    minor: parseInt(match[2], 10),
    patch: parseInt(match[3], 10),
    preRelease: match[4] || null,
    preReleaseNumber: match[5] ? parseInt(match[5], 10) : 0,
  };
}

function formatVersion(versionObj) {
  let version = `${versionObj.major}.${versionObj.minor}.${versionObj.patch}`;
  if (versionObj.preRelease) {
    version += `-${versionObj.preRelease}.${versionObj.preReleaseNumber}`;
  }
  return version;
}

function compareSemVer(versionA, versionB) {
  const a = parseVersion(versionA);
  const b = parseVersion(versionB);

  if (a.major !== b.major) return a.major - b.major > 0 ? 1 : -1;
  if (a.minor !== b.minor) return a.minor - b.minor > 0 ? 1 : -1;
  if (a.patch !== b.patch) return a.patch - b.patch > 0 ? 1 : -1;

  if (!a.preRelease && !b.preRelease) return 0;
  if (!a.preRelease && b.preRelease) return 1;
  if (a.preRelease && !b.preRelease) return -1;

  if (a.preRelease !== b.preRelease) {
    const stageOrder = { alpha: 1, beta: 2, rc: 3 };
    const aOrder = stageOrder[a.preRelease] || 0;
    const bOrder = stageOrder[b.preRelease] || 0;
    return aOrder - bOrder > 0 ? 1 : -1;
  }

  if (a.preReleaseNumber !== b.preReleaseNumber) {
    return a.preReleaseNumber - b.preReleaseNumber > 0 ? 1 : -1;
  }

  return 0;
}

function bumpVersion(current, type, preReleaseStage = 'alpha') {
  const newVersion = { ...current };

  switch (type) {
    case 'patch':
      newVersion.patch += 1;
      newVersion.preRelease = null;
      newVersion.preReleaseNumber = 0;
      break;

    case 'minor':
      newVersion.minor += 1;
      newVersion.patch = 0;
      newVersion.preRelease = null;
      newVersion.preReleaseNumber = 0;
      break;

    case 'major':
      newVersion.major += 1;
      newVersion.minor = 0;
      newVersion.patch = 0;
      newVersion.preRelease = null;
      newVersion.preReleaseNumber = 0;
      break;

    case 'prepatch':
      newVersion.patch += 1;
      newVersion.preRelease = preReleaseStage;
      newVersion.preReleaseNumber = 0;
      break;

    case 'preminor':
      newVersion.minor += 1;
      newVersion.patch = 0;
      newVersion.preRelease = preReleaseStage;
      newVersion.preReleaseNumber = 0;
      break;

    case 'premajor':
      newVersion.major += 1;
      newVersion.minor = 0;
      newVersion.patch = 0;
      newVersion.preRelease = preReleaseStage;
      newVersion.preReleaseNumber = 0;
      break;

    case 'prerelease': {
      const targetStage = preReleaseStage || 'alpha';
      if (!(targetStage in PRE_RELEASE_STAGES)) {
        throw new Error(`未知的预发布阶段: ${targetStage}`);
      }
      if (!newVersion.preRelease) {
        newVersion.patch += 1;
        newVersion.preRelease = targetStage;
        newVersion.preReleaseNumber = 0;
      } else if (newVersion.preRelease !== targetStage) {
        const currentOrder = PRE_RELEASE_STAGES[newVersion.preRelease];
        if (currentOrder === undefined || PRE_RELEASE_STAGES[targetStage] < currentOrder) {
          throw new Error(`预发布阶段不能倒退: ${newVersion.preRelease} → ${targetStage}`);
        }
        newVersion.preRelease = targetStage;
        newVersion.preReleaseNumber = 0;
      } else {
        newVersion.preReleaseNumber += 1;
      }
      break;
    }

    case 'reset':
      newVersion.major = 0;
      newVersion.minor = 1;
      newVersion.patch = 0;
      newVersion.preRelease = preReleaseStage;
      newVersion.preReleaseNumber = 1;
      break;

    case 'release':
      newVersion.preRelease = null;
      newVersion.preReleaseNumber = 0;
      break;

    default:
      throw new Error(`未知的升级类型: ${type}`);
  }

  return newVersion;
}

function validateVersionBump(currentVersionStr, newVersionStr) {
  const comparison = compareSemVer(currentVersionStr, newVersionStr);
  if (comparison > 0) {
    throw new Error(
      `版本号不能降级！当前版本: ${currentVersionStr}，目标版本: ${newVersionStr}`
    );
  }
  if (comparison === 0) {
    throw new Error(`版本号没有变化！当前版本: ${currentVersionStr}`);
  }
}

function readJson(filePath) {
  return JSON.parse(fs.readFileSync(filePath, 'utf8'));
}

function writeJson(filePath, data) {
  fs.writeFileSync(
    filePath,
    JSON.stringify(data, null, 2) + '\n',
    'utf8'
  );
}

function readCargoVersion(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const match = content.match(/^\[package\]\s*\n(?:[^[]*\n)*?version\s*=\s*"([^"]+)"/m);
  if (!match) {
    throw new Error(`无法从 Cargo.toml 中解析版本号: ${filePath}`);
  }
  return { version: match[1], content };
}

function updateCargoVersion(filePath, newVersion) {
  const { content } = readCargoVersion(filePath);
  const updated = content.replace(
    /^(\[package\]\s*\n(?:[^[]*\n)*?version\s*=\s*)"([^"]+)"/m,
    `$1"${newVersion}"`
  );
  fs.writeFileSync(filePath, updated, 'utf8');
}

function replaceCargoLockVersion(content, newVersion, packageName = 'WeCraft-Launcher') {
  const escapedName = packageName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const regex = new RegExp(`(\\[\\[package\\]\\]\\r?\\nname = "${escapedName}"\\r?\\nversion = )"([^"]+)"`);
  if (!regex.test(content)) {
    throw new Error(`无法从 Cargo.lock 中解析包 ${packageName} 的版本号`);
  }
  return content.replace(regex, `$1"${newVersion}"`);
}

function verifyReleaseTag(tag, rootDir = path.join(__dirname, '..')) {
  if (!tag || !tag.startsWith('v')) {
    throw new Error(`tag 必须以 v 开头: ${tag}`);
  }
  if (!/^v\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)?$/.test(tag)) {
    throw new Error(`tag 格式不合法: ${tag}，应为 vX.Y.Z 或 vX.Y.Z-(alpha|beta|rc).N`);
  }
  const version = tag.slice(1);
  const pkgVersion = readJson(path.join(rootDir, 'package.json')).version;
  const tauriConf = readJson(path.join(rootDir, 'src-tauri', 'tauri.conf.json'));
  const tauriVersion = tauriConf.version || tauriConf.package?.version;
  const { version: cargoVersion } = readCargoVersion(path.join(rootDir, 'src-tauri', 'Cargo.toml'));
  if (pkgVersion !== version || tauriVersion !== version || cargoVersion !== version) {
    throw new Error(
      `tag 与文件版本不一致: tag=${version}, package.json=${pkgVersion}, tauri.conf.json=${tauriVersion}, Cargo.toml=${cargoVersion}`
    );
  }
  return version;
}

async function main() {
  const args = process.argv.slice(2);
  const checkTagIndex = args.indexOf('--check-tag');
  if (checkTagIndex !== -1) {
    try {
      const version = verifyReleaseTag(args[checkTagIndex + 1]);
      console.log(`✅ Tag 与版本一致性校验通过: v${version}`);
      return;
    } catch (error) {
      console.error(`❌ 版本校验失败: ${error.message}`);
      process.exit(1);
    }
  }

  const nonFlagArgs = args.filter(a => !a.startsWith('--'));
  const type = nonFlagArgs[0] || 'prerelease';
  const preReleaseStage = nonFlagArgs[1] || 'alpha';
  const dryRun = args.includes('--dry-run');
  const useGit = args.includes('--git');

  try {
    const packageJson = readJson(PACKAGE_JSON_PATH);
    const tauriConf = readJson(TAURI_CONF_PATH);
    const { version: cargoVersion } = readCargoVersion(CARGO_TOML_PATH);
    const currentVersionStr = packageJson.version;

    console.log(`当前版本: ${currentVersionStr}`);

    const tauriVersion = tauriConf.version || tauriConf.package?.version;
    if (tauriVersion !== currentVersionStr) {
      console.warn(`⚠️  警告: tauri.conf.json 版本号 (${tauriVersion}) 与 package.json 不一致`);
    }
    if (cargoVersion !== currentVersionStr) {
      console.warn(`⚠️  警告: Cargo.toml 版本号 (${cargoVersion}) 与 package.json 不一致`);
    }

    const currentVersion = parseVersion(currentVersionStr);
    const newVersion = bumpVersion(currentVersion, type, preReleaseStage);
    const newVersionStr = formatVersion(newVersion);

    console.log(`新版本: ${newVersionStr}`);

    if (!dryRun && type !== 'reset') {
      validateVersionBump(currentVersionStr, newVersionStr);
    } else if (type === 'reset' && !dryRun) {
      const comparison = compareSemVer(currentVersionStr, newVersionStr);
      if (comparison > 0) {
        console.warn(`⚠️  注意: 版本号将从 ${currentVersionStr} 降低到 ${newVersionStr}`);
      }
    }

    if (dryRun) {
      console.log('✅ 预览模式，未修改任何文件');
      return;
    }

    const nextCargoLock = replaceCargoLockVersion(
      fs.readFileSync(CARGO_LOCK_PATH, 'utf8'),
      newVersionStr
    );

    packageJson.version = newVersionStr;
    if (tauriConf.version !== undefined) {
      tauriConf.version = newVersionStr;
    } else if (tauriConf.package) {
      tauriConf.package.version = newVersionStr;
    }

    writeJson(PACKAGE_JSON_PATH, packageJson);
    writeJson(TAURI_CONF_PATH, tauriConf);
    updateCargoVersion(CARGO_TOML_PATH, newVersionStr);
    fs.writeFileSync(CARGO_LOCK_PATH, nextCargoLock, 'utf8');

    console.log('✅ 已更新 package.json、tauri.conf.json、Cargo.toml 和 Cargo.lock');

    if (useGit) {
      const versionFiles = [PACKAGE_JSON_PATH, TAURI_CONF_PATH, CARGO_TOML_PATH, CARGO_LOCK_PATH];
      const rl = readline.createInterface({
        input: process.stdin,
        output: process.stdout,
      });

      try {
        console.log('\n📋 即将执行以下 Git 操作:');
        console.log(`   1. git add -- ${versionFiles.join(' ')}`);
        console.log(`   2. git commit -m "chore: bump version to ${newVersionStr}" -- <上述4个文件>`);
        console.log(`   3. git tag -a v${newVersionStr} -m "Release v${newVersionStr}"`);
        console.log('');

        const answer = await new Promise((resolve) => {
          rl.question('⚠️  确定要继续吗？(y/n): ', resolve);
        });

        const confirmed = answer.toLowerCase() === 'y' || answer.toLowerCase() === 'yes';
        if (!confirmed) {
          console.log('❌ 已取消 Git 操作');
          return;
        }

        execFileSync('git', ['add', '--', ...versionFiles], { stdio: 'inherit' });
        execFileSync('git', [
          'commit',
          '-m',
          `chore: bump version to ${newVersionStr}`,
          '--',
          ...versionFiles,
        ], { stdio: 'inherit' });
        execFileSync('git', [
          'tag',
          '-a',
          `v${newVersionStr}`,
          '-m',
          `Release v${newVersionStr}`,
        ], { stdio: 'inherit' });
        console.log(`✅ 已创建提交和标签: v${newVersionStr}`);
        console.log(`💡 确认后手动执行 git push origin HEAD && git push origin v${newVersionStr}`);
      } finally {
        rl.close();
      }
    } else {
      console.log('💡 如需创建 Git 提交和标签，请添加 --git 参数');
    }
  } catch (error) {
    console.error('❌ 错误: ', error.message);
    process.exit(1);
  }
}

export {
  parseVersion,
  formatVersion,
  bumpVersion,
  compareSemVer,
  validateVersionBump,
  replaceCargoLockVersion,
  verifyReleaseTag,
};

const isMain = Boolean(process.argv[1])
  && fs.existsSync(process.argv[1])
  && fs.realpathSync(process.argv[1]) === fs.realpathSync(fileURLToPath(import.meta.url));
if (isMain) {
  main();
}
