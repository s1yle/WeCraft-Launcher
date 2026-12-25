# WeCraft! Launcher 协作与版本控制规范

本仓库采用**轻量主干流（Trunk-Based Development）+ SemVer + PR CI 门禁**的协作方式，适用于人类开发者与 AI Agent 共同开发。

---

## 1. 分支模型

- `master` 是唯一主干，始终保持可构建、测试通过。新功能与修复不直接推送到 `master`。
- 所有改动从最新的 `origin/master` 切短生命周期分支，合并后即删除：

| 前缀 | 用途 | 示例 |
|------|------|------|
| `feat/` | 新功能 | `feat/mods-management` |
| `fix/` | 缺陷修复 | `fix/fabric-loader-install` |
| `chore/` | 构建、CI、依赖、版本号等工程改动 | `chore/version-control` |
| `docs/` | 文档 | `docs/update-contributing` |
| `hotfix/` | 已发布版本的紧急修复 | `hotfix/crash-on-launch` |

- 合并方式：通过 GitHub Pull Request 合入 `master`，使用 **Squash Merge** 保持主干每个提交对应一个完整改动。
- 回滚：对已合入提交使用 `git revert` 生成反向提交并通过 PR 合入；**禁止**对 `master` 执行 `reset --hard` 后强推。

---

## 2. 提交信息（Conventional Commits）

格式：`type(scope): 简述`，常用 scope 如 `account`、`download`、`loader`、`game`、`launch`、`ui`、`ci`。

示例：
- `feat(game): 支持模组启用与禁用`
- `fix(loader): 修复 Fabric 元数据 URL 重复拼接`
- `chore(ci): 增加 PR 自动测试门禁`

小步提交、每个提交只做一件事。暂存时按文件路径显式 `git add <path>`，不要使用 `git add -A` 或 `git add .`，避免把工作区里无关的未提交改动带进提交。

---

## 3. 提交前本地验证

```bash
# 前端与契约
pnpm check:contracts
pnpm test:scripts
pnpm test
npx tsc --noEmit
pnpm build

# Rust（必须跳过真实联网登录测试 login_microsoft）
cd src-tauri && cargo test --lib -- --skip login_microsoft
```

注意：不要写 `--skip microsoft_login`（历史遗留写法，单词顺序错误，无法过滤 `account::tests::login_microsoft`）。`cargo fmt --check` 在仓库完成统一格式清理前暂不作为硬门禁，请勿在功能 PR 中混入全仓库格式化。

---

## 4. 版本号规则（SemVer）

版本格式：`MAJOR.MINOR.PATCH`，预发布为 `-alpha.N`、`-beta.N`、`-rc.N`（序号从 `0` 开始，同一阶段递增 1，跨阶段切换重置为 `0`）。

在 `0.x` 阶段：
- 次版本号（如 `0.1.0 → 0.2.0`）：一批完整新功能
- 补丁号（如 `0.2.0 → 0.2.1`）：缺陷修复与小改进
- 预发布阶段只能前进（`alpha → beta → rc`），不能倒退

常用命令（自动同步 `package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`）：

| 命令 | 行为示例 |
|------|----------|
| `pnpm version:preminor alpha` | `0.1.0 → 0.2.0-alpha.0`（开始下一批功能测试） |
| `pnpm version:prerelease` | `0.2.0-alpha.0 → 0.2.0-alpha.1` |
| `pnpm version:beta` | `0.2.0-alpha.3 → 0.2.0-beta.0`（同阶段则递增 beta 序号） |
| `pnpm version:rc` | `0.2.0-beta.2 → 0.2.0-rc.0` |
| `pnpm version:release` | `0.2.0-rc.1 → 0.2.0`（去后缀，正式发版统一用它） |
| `pnpm version:patch` | `0.2.0 → 0.2.1`（纯正式版补丁升级） |

预览而不修改文件可加 `--dry-run`（如 `node scripts/bump-version.js prerelease beta --dry-run`）。

---

## 5. 发布流程

1. 确保相关功能 PR 已合入 `master` 且 CI 全绿。
2. 从最新 `master` 切发版分支：`git switch -c chore/release-x.y.z`。
3. 运行上表对应的 `pnpm version:*` 命令（不要手动改三处版本号）。
4. 在 `docs/changelog.md` 顶部按 `Added / Changed / Fixed / Breaking` 记录本版本内容。
5. 提交 `chore(release): bump version to x.y.z` 并推送分支、创建 PR。
6. PR 合并进 `master` 后，本地切回 `master` 并拉取最新提交，创建 annotated tag 并推送：
   ```bash
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   git push origin vX.Y.Z
   ```
7. 推送 tag 会自动触发 `release.yml`：先校验 tag 格式及与文件版本一致，再跑全部测试，最后构建三平台草稿 Release（Draft Release），到 GitHub Releases 页面检查无误后再点发布。
   - tag 含 `-`（如 `v0.2.0-beta.1`）会自动标记为 prerelease；Windows 仅构建 `nsis`（MSI 要求纯数字版本号）。
   - 正式 tag（如 `v0.2.0`）Windows 构建 `msi` + `nsis`。

---

## 6. GitHub 分支保护设置（仓库管理员在网页操作一次）

路径：GitHub 仓库 → **Settings → Rules → Rulesets → New branch ruleset**

1. **Ruleset name**：`protect-master`；**Enforcement status**：`Active`
2. **Target branches**：Add target → Include default branch（`master`）
3. 勾选规则：
   - **Restrict deletions**
   - **Require linear history**
   - **Block force pushes**
   - **Require a pull request before merging**（单人维护可设 Required approvals = `0`，依然能强制走 PR + CI；多人团队建议设 `1`）
   - **Require status checks to pass** → 首次 PR 跑过 `ci.yml` 后，搜索并添加状态检查：`frontend`、`rust`
4. 点击 **Create / Save changes**。

---

## 7. AI Agent 协作约定

- 修改代码前先给出方案与文件清单，用户确认后再执行；Shell 命令先征得同意。
- 一个任务一条特性分支；提交只包含本任务文件，保留工作区中他人未提交的改动。
- `push`、打 tag、删除分支/tag、`rebase`、`reset --hard`、`commit --amend`、强制推送及任何改写历史的操作，必须逐次单独获得用户明确授权。
