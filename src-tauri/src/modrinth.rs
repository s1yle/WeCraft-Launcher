use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use chrono::DateTime;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use tauri::{AppHandle, Emitter, State};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::app_context::AppContext;

const DEFAULT_API_BASE: &str = "https://api.modrinth.com/v2";
const USER_AGENT: &str = "WeCraft-Launcher/0.1.0 (https://github.com/s1yle/WeCraft-Launcher)";
const MANIFEST_FILE: &str = ".wecraft-modrinth.json";
const TMP_DIR_NAME: &str = ".wecraft-tmp";
const MAX_PLAN_ITEMS: usize = 80;
const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;

static INSTALL_CANCELLATIONS: Lazy<Mutex<HashMap<String, CancellationToken>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static ICON_CACHE: Lazy<Arc<Mutex<HashMap<String, String>>>> =
    Lazy::new(|| Arc::new(Mutex::new(HashMap::new())));

pub(crate) fn api_base() -> String {
    std::env::var("WECRAFT_MODRINTH_API_BASE")
        .ok()
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_API_BASE.to_string())
}

pub(crate) fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))
}

#[derive(Debug, Deserialize, Default)]
struct RawSearchResponse {
    #[serde(default)]
    hits: Vec<RawSearchHit>,
    #[serde(default)]
    total_hits: u64,
    #[serde(default)]
    limit: u32,
    #[serde(default)]
    offset: u32,
}

#[derive(Debug, Deserialize, Default)]
struct RawSearchHit {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
    #[serde(default)]
    date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthSearchProject {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub categories: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    pub date_modified: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthSearchResult {
    pub total_hits: u64,
    pub limit: u32,
    pub offset: u32,
    pub hits: Vec<ModrinthSearchProject>,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct RawHashes {
    sha1: Option<String>,
    sha512: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct RawFile {
    #[serde(default)]
    url: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    size: u64,
    hashes: Option<RawHashes>,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct RawDependency {
    version_id: Option<String>,
    project_id: Option<String>,
    #[serde(default)]
    dependency_type: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct RawVersion {
    #[serde(default)]
    id: String,
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_number: String,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    dependencies: Vec<RawDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthFileInfo {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
    pub sha1: Option<String>,
    pub sha512: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthDependencyInfo {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthVersionInfo {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_published: String,
    pub file: Option<ModrinthFileInfo>,
    pub dependencies: Vec<ModrinthDependencyInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModrinthMod {
    pub project_id: String,
    pub version_id: String,
    pub filename: String,
    pub sha512: Option<String>,
    pub name: Option<String>,
    pub installed_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthInstallProgress {
    pub task_id: String,
    pub game_name: String,
    pub status: String,
    pub percent: u32,
    pub stage: String,
    pub current_file: Option<String>,
    pub current_index: u32,
    pub total_count: u32,
    pub installed_count: u32,
    pub skipped_count: u32,
    pub message: String,
    pub installed_projects: Vec<String>,
}

fn valid_filter_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn normalize_project_type(t: Option<&str>) -> Result<&'static str, String> {
    match t.map(str::trim).unwrap_or("mod") {
        "mod" | "" => Ok("mod"),
        "shader" => Ok("shader"),
        "resourcepack" => Ok("resourcepack"),
        "modpack" => Ok("modpack"),
        other => Err(format!("不支持的项目类型: {}", other)),
    }
}

fn normalize_sort(index: Option<&str>) -> &'static str {
    match index.map(str::trim).unwrap_or("relevance") {
        "downloads" => "downloads",
        "newest" => "newest",
        "updated" => "updated",
        _ => "relevance",
    }
}

fn build_search_facets(
    project_type: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<Vec<String>>, String> {
    let mut facets = vec![vec![format!("project_type:{}", project_type)]];
    if let Some(gv) = game_version.map(str::trim).filter(|s| !s.is_empty()) {
        if !valid_filter_token(gv) {
            return Err(format!("非法的游戏版本号: {}", gv));
        }
        facets.push(vec![format!("versions:{}", gv)]);
    }
    if let Some(l) = loader
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all")
    {
        if !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("非法的加载器名称: {}", l));
        }
        facets.push(vec![format!("categories:{}", l)]);
    }
    Ok(facets)
}

fn extract_primary_file(files: &[RawFile]) -> Option<ModrinthFileInfo> {
    let to_info = |f: &RawFile| ModrinthFileInfo {
        url: f.url.clone(),
        filename: f.filename.clone(),
        primary: f.primary,
        size: f.size,
        sha1: f.hashes.as_ref().and_then(|h| h.sha1.clone()),
        sha512: f.hashes.as_ref().and_then(|h| h.sha512.clone()),
    };
    let jars: Vec<&RawFile> = files
        .iter()
        .filter(|f| f.filename.to_ascii_lowercase().ends_with(".jar") && !f.url.is_empty())
        .collect();
    jars.iter()
        .find(|f| f.primary)
        .or_else(|| jars.first())
        .map(|f| to_info(f))
}

fn parse_version(raw: RawVersion) -> ModrinthVersionInfo {
    let file = extract_primary_file(&raw.files);
    let dependencies = raw
        .dependencies
        .into_iter()
        .map(|d| ModrinthDependencyInfo {
            project_id: d.project_id,
            version_id: d.version_id,
            dependency_type: d.dependency_type,
        })
        .collect();
    ModrinthVersionInfo {
        id: raw.id,
        project_id: raw.project_id,
        name: raw.name,
        version_number: raw.version_number,
        version_type: raw.version_type,
        game_versions: raw.game_versions,
        loaders: raw.loaders,
        date_published: raw.date_published,
        file,
        dependencies,
    }
}

fn version_type_rank(vt: &str) -> u8 {
    match vt {
        "release" => 0,
        "beta" => 1,
        "alpha" => 2,
        _ => 3,
    }
}

fn published_timestamp_ms(v: &str) -> i64 {
    DateTime::parse_from_rfc3339(v)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

fn version_matches(v: &ModrinthVersionInfo, game_version: Option<&str>, loader: Option<&str>) -> bool {
    if let Some(gv) = game_version.map(str::trim).filter(|s| !s.is_empty()) {
        if !v.game_versions.iter().any(|g| g == gv) {
            return false;
        }
    }
    if let Some(l) = loader
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all")
    {
        if !v.loaders.iter().any(|vl| vl.to_ascii_lowercase() == l) {
            return false;
        }
    }
    true
}

fn pick_best_version(
    versions: &[ModrinthVersionInfo],
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Option<ModrinthVersionInfo> {
    versions
        .iter()
        .filter(|v| v.file.is_some() && version_matches(v, game_version, loader))
        .max_by(|a, b| {
            version_type_rank(&b.version_type)
                .cmp(&version_type_rank(&a.version_type))
                .then_with(|| {
                    published_timestamp_ms(&a.date_published)
                        .cmp(&published_timestamp_ms(&b.date_published))
                })
        })
        .cloned()
}

fn choose_dep_version(
    project_versions: &[ModrinthVersionInfo],
    pinned: Option<ModrinthVersionInfo>,
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Option<ModrinthVersionInfo> {
    if let Some(p) = pinned {
        if p.file.is_some() && version_matches(&p, game_version, loader) {
            return Some(p);
        }
    }
    pick_best_version(project_versions, game_version, loader)
}

fn extract_dep_requests(v: &ModrinthVersionInfo, include_optional: bool) -> Vec<ModrinthDependencyInfo> {
    v.dependencies
        .iter()
        .filter(|d| {
            d.dependency_type == "required"
                || (include_optional && d.dependency_type == "optional")
        })
        .filter(|d| d.project_id.is_some() || d.version_id.is_some())
        .cloned()
        .collect()
}

fn dedup_by_project(versions: &[ModrinthVersionInfo]) -> Vec<ModrinthVersionInfo> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for v in versions {
        let key = if v.project_id.is_empty() {
            format!("version:{}", v.id)
        } else {
            v.project_id.clone()
        };
        if seen.insert(key) {
            out.push(v.clone());
        }
    }
    out
}

fn sanitize_jar_filename(name: &str) -> Result<String, String> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 180
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        return Err(format!("非法的模组文件名: {}", name));
    }
    if name.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)) {
        return Err(format!("模组文件名含非法字符: {}", name));
    }
    if !name.to_ascii_lowercase().ends_with(".jar") {
        return Err(format!("拒绝非 jar 文件: {}", name));
    }
    Ok(name.to_string())
}

fn validate_game_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.len() > 128
        || name.chars().any(|c| c.is_control())
    {
        return Err(format!("非法的游戏名称: {}", name));
    }
    Ok(())
}

fn verify_hashes(
    file: &ModrinthFileInfo,
    sha1_hex: &str,
    sha512_hex: &str,
) -> Result<(), String> {
    if let Some(expected) = file.sha512.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if expected.eq_ignore_ascii_case(sha512_hex) {
            return Ok(());
        }
        return Err(format!(
            "文件 {} 的 SHA-512 校验失败（期望 {}，实际 {}）",
            file.filename, expected, sha512_hex
        ));
    }
    if let Some(expected) = file.sha1.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if expected.eq_ignore_ascii_case(sha1_hex) {
            return Ok(());
        }
        return Err(format!("文件 {} 的 SHA-1 校验失败", file.filename));
    }
    Err(format!("文件 {} 缺少校验哈希，拒绝安装", file.filename))
}

fn hash_file(path: &Path) -> Result<(String, String), String> {
    let mut f = fs::File::open(path).map_err(|e| format!("读取文件失败 {}: {}", path.display(), e))?;
    let mut buf = [0u8; 65536];
    let mut hasher512 = Sha512::new();
    let mut hasher1 = Sha1::new();
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("读取文件失败 {}: {}", path.display(), e))?;
        if n == 0 {
            break;
        }
        hasher512.update(&buf[..n]);
        hasher1.update(&buf[..n]);
    }
    Ok((
        hex::encode(hasher1.finalize()),
        hex::encode(hasher512.finalize()),
    ))
}

fn sha512_of_file(path: &Path) -> String {
    hash_file(path).map(|(_, s)| s).unwrap_or_default()
}

#[derive(Debug, Clone)]
struct PlannedFile {
    project_id: String,
    version_id: String,
    version_name: String,
    file: ModrinthFileInfo,
}

fn plan_file_actions(
    planned: &[PlannedFile],
    existing_hashes: &HashMap<String, String>,
    manifest: &[InstalledModrinthMod],
) -> Result<(Vec<PlannedFile>, Vec<PlannedFile>), String> {
    let mut downloads: Vec<PlannedFile> = Vec::new();
    let mut skipped: Vec<PlannedFile> = Vec::new();
    let mut reserved_names: HashMap<String, Option<String>> = HashMap::new();

    for item in planned {
        let target = sanitize_jar_filename(&item.file.filename)?;

        let already_by_manifest = manifest.iter().any(|e| {
            e.project_id == item.project_id
                && e.version_id == item.version_id
                && !e.filename.is_empty()
        });
        if already_by_manifest {
            skipped.push(item.clone());
            continue;
        }

        let expected_sha512 = item.file.sha512.as_deref().unwrap_or("");
        let identical_existing = !expected_sha512.is_empty()
            && (existing_hashes
                .get(&target)
                .map(|h| h.eq_ignore_ascii_case(expected_sha512))
                .unwrap_or(false)
                || existing_hashes
                    .values()
                    .any(|h| h.eq_ignore_ascii_case(expected_sha512)));
        if identical_existing {
            skipped.push(item.clone());
            continue;
        }

        if let Some(existing_sha) = existing_hashes.get(&target) {
            let owned_upgrade = manifest.iter().any(|e| {
                e.filename == target && e.project_id == item.project_id
            });
            if !owned_upgrade && !existing_sha.is_empty() {
                return Err(format!(
                    "mods 目录中已存在同名但内容不同的文件：{}。为避免覆盖你手动放置的文件，请先备份或移除该文件。",
                    target
                ));
            }
            if existing_sha.is_empty() && !owned_upgrade {
                return Err(format!("mods 目录中已存在同名文件 {}，无法安全覆盖", target));
            }
        }

        if let Some(prev_sha) = reserved_names.get(&target) {
            let prev = prev_sha.clone();
            if prev.as_deref() != Some(expected_sha512) {
                return Err(format!("本次安装计划中存在同名但版本不同的文件: {}", target));
            }
        }
        reserved_names.insert(target, item.file.sha512.clone());
        downloads.push(item.clone());
    }

    Ok((downloads, skipped))
}

fn merge_manifest_entries(
    old: &[InstalledModrinthMod],
    installed: &[InstalledModrinthMod],
) -> Vec<InstalledModrinthMod> {
    let mut merged: Vec<InstalledModrinthMod> = Vec::new();
    for entry in old {
        if let Some(pos) = merged.iter().position(|m| m.project_id == entry.project_id) {
            merged[pos] = entry.clone();
        } else {
            merged.push(entry.clone());
        }
    }
    for entry in installed {
        if let Some(pos) = merged.iter().position(|m| m.project_id == entry.project_id) {
            merged[pos] = entry.clone();
        } else {
            merged.push(entry.clone());
        }
    }
    merged
}

fn write_text_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.writing");
    fs::write(&tmp, text).map_err(|e| format!("写入临时清单失败: {}", e))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换清单失败: {}", e)
    })
}

fn read_manifest(mods_dir: &Path) -> Vec<InstalledModrinthMod> {
    fs::read_to_string(mods_dir.join(MANIFEST_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn is_allowed_icon_url(url_str: &str) -> bool {
    reqwest::Url::parse(url_str)
        .ok()
        .map(|u| u.scheme() == "https" && u.host_str() == Some("cdn.modrinth.com"))
        .unwrap_or(false)
}

async fn fetch_project_versions_api(
    client: &reqwest::Client,
    project_id: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<ModrinthVersionInfo>, String> {
    let mut url = reqwest::Url::parse(&format!("{}/project/{}/version", api_base(), project_id))
        .map_err(|e| format!("构造版本请求 URL 失败: {}", e))?;
    {
        let mut pairs = url.query_pairs_mut();
        if let Some(l) = loader.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
            let arr = serde_json::to_string(&vec![l.to_ascii_lowercase()])
                .map_err(|e| e.to_string())?;
            pairs.append_pair("loaders", &arr);
        }
        if let Some(gv) = game_version.map(str::trim).filter(|s| !s.is_empty()) {
            let arr = serde_json::to_string(&vec![gv]).map_err(|e| e.to_string())?;
            pairs.append_pair("game_versions", &arr);
        }
    }

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求模组版本列表失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取响应失败: {}", e))?;
    if !status.is_success() {
        return Err(format!("获取模组版本失败 (HTTP {}): {}", status.as_u16(), text));
    }
    let raws: Vec<RawVersion> =
        serde_json::from_str(&text).map_err(|e| format!("解析版本列表 JSON 失败: {}", e))?;
    Ok(raws.into_iter().map(parse_version).collect())
}

async fn fetch_version_by_id(
    client: &reqwest::Client,
    version_id: &str,
) -> Result<ModrinthVersionInfo, String> {
    let url = format!("{}/version/{}", api_base(), version_id);
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("请求版本详情失败: {}", e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("获取版本 {} 失败 (HTTP {})", version_id, status.as_u16()));
    }
    let raw: RawVersion = resp
        .json()
        .await
        .map_err(|e| format!("解析版本详情 JSON 失败: {}", e))?;
    Ok(parse_version(raw))
}

pub(crate) async fn download_and_hash_file(
    client: &reqwest::Client,
    info: &ModrinthFileInfo,
    dest: &Path,
    token: &CancellationToken,
    on_bytes: impl Fn(u64) + Send + Sync,
) -> Result<(), String> {
    let resp = client
        .get(&info.url)
        .send()
        .await
        .map_err(|e| format!("下载 {} 失败: {}", info.filename, e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("下载 {} 返回 HTTP {}", info.filename, status.as_u16()));
    }

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建临时目录失败: {}", e))?;
    }
    let file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("创建临时文件失败: {}", e))?;
    let mut writer = tokio::io::BufWriter::new(file);

    let mut hasher512 = Sha512::new();
    let mut hasher1 = Sha1::new();
    let mut received: u64 = 0;
    let mut resp = resp;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取 {} 数据流中断: {}", info.filename, e))?
    {
        if token.is_cancelled() {
            drop(writer);
            let _ = tokio::fs::remove_file(dest).await;
            return Err("已取消".to_string());
        }
        writer
            .write_all(&chunk)
            .await
            .map_err(|e| format!("写入临时文件失败: {}", e))?;
        hasher512.update(&chunk);
        hasher1.update(&chunk);
        received += chunk.len() as u64;
        on_bytes(received);
    }

    writer
        .flush()
        .await
        .map_err(|e| format!("写入文件收尾失败: {}", e))?;
    drop(writer);

    verify_hashes(info, &hex::encode(hasher1.finalize()), &hex::encode(hasher512.finalize()))?;
    Ok(())
}

fn emit_progress(app: &AppHandle, p: &ModrinthInstallProgress) {
    let _ = app.emit("modrinth-install-progress", p);
}

fn emit_failed(app: &AppHandle, task_id: &str, game_name: &str, cancelled: bool, message: String) {
    emit_progress(
        app,
        &ModrinthInstallProgress {
            task_id: task_id.to_string(),
            game_name: game_name.to_string(),
            status: if cancelled { "cancelled" } else { "error" }.to_string(),
            percent: 0,
            stage: "done".to_string(),
            current_file: None,
            current_index: 0,
            total_count: 0,
            installed_count: 0,
            skipped_count: 0,
            message,
            installed_projects: vec![],
        },
    );
}

fn resolve_game_mods_dir(ctx: &AppContext, game_name: &str) -> Result<PathBuf, String> {
    validate_game_name(game_name)?;
    let game_dir = ctx.game_dir(game_name);
    if !game_dir.is_dir() {
        return Err(format!("实例目录不存在: {}", game_dir.display()));
    }
    Ok(game_dir.join("mods"))
}

async fn run_install_task(
    app: AppHandle,
    game_name: String,
    task_id: String,
    version_id: String,
    game_version: Option<String>,
    loader: Option<String>,
    include_optional: bool,
    mods_dir: PathBuf,
    token: CancellationToken,
) -> Result<(), String> {
    let client = http_client(180)?;
    let temp_dir = mods_dir.join(TMP_DIR_NAME).join(&task_id);

    let result: Result<(u32, u32, Vec<String>, String), String> = async {
        let root = fetch_version_by_id(&client, &version_id).await?;
        let mut versions = vec![root.clone()];
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(root.project_id.clone());

        let mut queue = VecDeque::new();
        queue.push_back(root);
        let mut project_pool: HashMap<String, Vec<ModrinthVersionInfo>> = HashMap::new();
        let mut skipped_deps = 0u32;

        emit_progress(
            &app,
            &ModrinthInstallProgress {
                task_id: task_id.clone(),
                game_name: game_name.clone(),
                status: "running".to_string(),
                percent: 3,
                stage: "resolving".to_string(),
                current_file: None,
                current_index: 0,
                total_count: 1,
                installed_count: 0,
                skipped_count: 0,
                message: "正在解析模组依赖关系...".to_string(),
                installed_projects: vec![],
            },
        );

        while let Some(current) = queue.pop_front() {
            if token.is_cancelled() {
                return Err("__CANCELLED__".to_string());
            }
            let deps = extract_dep_requests(&current, include_optional);
            for dep in deps {
                if versions.len() >= MAX_PLAN_ITEMS {
                    return Err(format!("依赖数量超过 {} 个，已中止以防异常依赖链", MAX_PLAN_ITEMS));
                }

                let pinned = match dep.version_id.as_deref() {
                    Some(vid) => fetch_version_by_id(&client, vid).await.ok(),
                    None => None,
                };
                let dep_pid = match dep.project_id.clone().or_else(|| {
                    pinned.as_ref().map(|p| p.project_id.clone())
                }) {
                    Some(pid) if !pid.is_empty() => pid,
                    _ => continue,
                };

                if visited.contains(&dep_pid) {
                    continue;
                }

                if !project_pool.contains_key(&dep_pid) {
                    let list = fetch_project_versions_api(
                        &client,
                        &dep_pid,
                        game_version.as_deref(),
                        loader.as_deref(),
                    )
                    .await
                    .unwrap_or_default();
                    project_pool.insert(dep_pid.clone(), list);
                }

                let chosen = {
                    let pool = project_pool.get(&dep_pid).map(|v| v.as_slice()).unwrap_or(&[]);
                    choose_dep_version(pool, pinned, game_version.as_deref(), loader.as_deref())
                };

                match chosen {
                    Some(chosen_v) => {
                        visited.insert(dep_pid);
                        queue.push_back(chosen_v.clone());
                        versions.push(chosen_v);
                    }
                    None => {
                        skipped_deps += 1;
                    }
                }
            }
        }

        let deduped = dedup_by_project(&versions);
        let mut planned = Vec::new();
        for v in &deduped {
            if let Some(file) = &v.file {
                planned.push(PlannedFile {
                    project_id: v.project_id.clone(),
                    version_id: v.id.clone(),
                    version_name: v.name.clone(),
                    file: file.clone(),
                });
            }
        }

        let mods_dir_for_scan = mods_dir.clone();
        let manifest = read_manifest(&mods_dir);
        let existing_hashes = tokio::task::spawn_blocking(move || {
            let mut map = HashMap::new();
            if let Ok(rd) = fs::read_dir(&mods_dir_for_scan) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("jar"))
                        .unwrap_or(false)
                    {
                        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                            map.insert(name.to_string(), sha512_of_file(&p));
                        }
                    }
                }
            }
            map
        })
        .await
        .map_err(|e| format!("扫描现有模组失败: {}", e))?;

        let (to_download, skipped) = plan_file_actions(&planned, &existing_hashes, &manifest)?;
        let total_count = planned.len() as u32;

        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| format!("创建临时下载目录失败: {}", e))?;

        let dl_total_bytes: u64 = to_download.iter().map(|p| p.file.size).sum::<u64>().max(1);
        let mut dl_done_bytes: u64 = 0u64;

        let download_count = to_download.len() as u32;
        let skipped_count_before = skipped.len() as u32;
        for (idx, item) in to_download.iter().enumerate() {
            if token.is_cancelled() {
                return Err("__CANCELLED__".to_string());
            }
            let part_path = temp_dir.join(format!("{}.part", idx));
            let file_size = item.file.size.max(1);
            let base_done = dl_done_bytes;
            let total_bytes = dl_total_bytes;
            let app_ref = &app;
            let task_ref = &task_id;
            let game_ref = &game_name;
            let fname = item.file.filename.clone();
            let cur_idx = (idx + 1) as u32;
            let cur_done = download_count;
            let total_cnt = total_count;
            let skipped_cnt_cb = skipped_count_before;
            let download_count_cb = download_count;
            let last_emit = Mutex::new(std::time::Instant::now());

            let bytes_cb = move |received: u64| {
                if last_emit.lock().map(|mut g| {
                    let now = std::time::Instant::now();
                    if now.duration_since(*g) >= Duration::from_millis(200) {
                        *g = now;
                        true
                    } else {
                        false
                    }
                }).unwrap_or(false) {
                    let ratio = ((base_done + received) as f64 / total_bytes as f64).min(1.0);
                    let percent = 15 + (ratio * 70.0) as u32;
                    emit_progress(
                        app_ref,
                        &ModrinthInstallProgress {
                            task_id: task_ref.clone(),
                            game_name: game_ref.clone(),
                            status: "running".to_string(),
                            percent: percent.min(85),
                            stage: "downloading".to_string(),
                            current_file: Some(fname.clone()),
                            current_index: cur_idx,
                            total_count: total_cnt,
                            installed_count: cur_done,
                            skipped_count: skipped_cnt_cb,
                            message: format!("正在下载 {} ({}/{})", fname, cur_idx, download_count_cb),
                            installed_projects: vec![],
                        },
                    );
                }
            };

            download_and_hash_file(&client, &item.file, &part_path, &token, bytes_cb).await?;
            dl_done_bytes += file_size;
        }

        emit_progress(
            &app,
            &ModrinthInstallProgress {
                task_id: task_id.clone(),
                game_name: game_name.clone(),
                status: "running".to_string(),
                percent: 88,
                stage: "installing".to_string(),
                current_file: None,
                current_index: total_count,
                total_count,
                installed_count: 0,
                skipped_count: skipped.len() as u32,
                message: "正在校验并写入 mods 目录...".to_string(),
                installed_projects: vec![],
            },
        );

        let old_manifest = read_manifest(&mods_dir);
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut new_entries = Vec::new();
        let mut old_files_to_remove: Vec<String> = Vec::new();

        for (idx, item) in to_download.iter().enumerate() {
            let part_path = temp_dir.join(format!("{}.part", idx));
            let target_name = sanitize_jar_filename(&item.file.filename)?;
            let target_path = mods_dir.join(&target_name);

            for old in old_manifest.iter().filter(|e| e.project_id == item.project_id) {
                if old.filename != target_name {
                    old_files_to_remove.push(old.filename.clone());
                }
            }

            if target_path.exists() {
                fs::remove_file(&target_path).map_err(|e| {
                    format!("替换旧文件 {} 失败: {}", target_name, e)
                })?;
            }
            fs::rename(&part_path, &target_path).map_err(|e| {
                format!("移动 {} 到 mods 目录失败: {}", target_name, e)
            })?;

            new_entries.push(InstalledModrinthMod {
                project_id: item.project_id.clone(),
                version_id: item.version_id.clone(),
                filename: target_name,
                sha512: item.file.sha512.clone(),
                name: Some(item.version_name.clone()),
                installed_at: now_secs,
            });
        }

        for skipped_item in &skipped {
            let already_recorded = old_manifest
                .iter()
                .any(|e| e.project_id == skipped_item.project_id);
            if !already_recorded {
                let matched_name = existing_hashes
                    .iter()
                    .find(|(_, h)| {
                        Some(h.as_str())
                            == skipped_item
                                .file
                                .sha512
                                .as_deref()
                    })
                    .map(|(k, _)| k.clone())
                    .unwrap_or_else(|| skipped_item.file.filename.clone());
                new_entries.push(InstalledModrinthMod {
                    project_id: skipped_item.project_id.clone(),
                    version_id: skipped_item.version_id.clone(),
                    filename: sanitize_jar_filename(&matched_name)
                        .unwrap_or_else(|_| matched_name.clone()),
                    sha512: skipped_item.file.sha512.clone(),
                    name: Some(skipped_item.version_name.clone()),
                    installed_at: now_secs,
                });
            }
        }

        let merged = merge_manifest_entries(&old_manifest, &new_entries);
        let manifest_text = serde_json::to_string_pretty(&merged)
            .map_err(|e| format!("序列化模组清单失败: {}", e))?;
        write_text_atomic(&mods_dir.join(MANIFEST_FILE), &manifest_text)?;

        for old_name in old_files_to_remove {
            if sanitize_jar_filename(&old_name).is_ok() {
                let old_path = mods_dir.join(&old_name);
                let _ = fs::remove_file(old_path);
            }
        }

        let _ = fs::remove_dir_all(&temp_dir);
        if let Some(parent_tmp) = temp_dir.parent() {
            let _ = fs::remove_dir(parent_tmp);
        }

        let mut installed_projects: Vec<String> = new_entries.iter().map(|e| e.project_id.clone()).collect();
        installed_projects.extend(
            skipped
                .iter()
                .map(|s| s.project_id.clone()),
        );
        installed_projects.sort();
        installed_projects.dedup();

        let installed_new = new_entries.len() as u32;
        let skipped_cnt = skipped.len() as u32;
        let msg = if skipped_deps > 0 {
            format!(
                "安装完成：新安装 {} 个，跳过 {} 个（{} 个依赖无当前游戏版本兼容版本已跳过）",
                installed_new, skipped_cnt, skipped_deps
            )
        } else {
            format!("安装完成：新安装 {} 个，已存在跳过 {} 个", installed_new, skipped_cnt)
        };
        Ok((installed_new, skipped_cnt, installed_projects, msg))
    }
    .await;

    match result {
        Ok((installed_count, skipped_count, projects, msg)) => {
            emit_progress(
                &app,
                &ModrinthInstallProgress {
                    task_id: task_id.clone(),
                    game_name: game_name.clone(),
                    status: "completed".to_string(),
                    percent: 100,
                    stage: "done".to_string(),
                    current_file: None,
                    current_index: projects.len() as u32,
                    total_count: projects.len() as u32,
                    installed_count,
                    skipped_count,
                    message: msg,
                    installed_projects: projects,
                },
            );
        }
        Err(e) => {
            let cancelled = e == "__CANCELLED__";
            let _ = fs::remove_dir_all(&temp_dir);
            emit_failed(
                &app,
                &task_id,
                &game_name,
                cancelled,
                if cancelled { "已取消安装，已清理临时文件".to_string() } else { e },
            );
        }
    }

    if let Ok(mut g) = INSTALL_CANCELLATIONS.lock() {
        g.remove(&task_id);
    }
    Ok(())
}

#[tauri::command]
pub async fn search_modrinth_projects(
    query: Option<String>,
    game_version: Option<String>,
    loader: Option<String>,
    project_type: Option<String>,
    sort: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<ModrinthSearchResult, String> {
    let client = http_client(20)?;
    let ptype = normalize_project_type(project_type.as_deref())?;
    let facets = build_search_facets(ptype, game_version.as_deref(), loader.as_deref())?;
    let facets_json = serde_json::to_string(&facets).map_err(|e| e.to_string())?;
    let limit = limit.unwrap_or(20).clamp(1, 50);
    let offset = offset.unwrap_or(0);
    let index = normalize_sort(sort.as_deref());

    let mut url = reqwest::Url::parse(&format!("{}/search", api_base()))
        .map_err(|e| format!("构造搜索 URL 失败: {}", e))?;
    url.query_pairs_mut()
        .append_pair("limit", &limit.to_string())
        .append_pair("offset", &offset.to_string())
        .append_pair("index", index)
        .append_pair("facets", &facets_json);
    if let Some(q) = query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        url.query_pairs_mut().append_pair("query", q);
    }

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("搜索 Modrinth 失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取搜索结果失败: {}", e))?;
    if !status.is_success() {
        return Err(format!("Modrinth 搜索返回错误 (HTTP {}): {}", status.as_u16(), text));
    }
    let raw: RawSearchResponse =
        serde_json::from_str(&text).map_err(|e| format!("解析搜索结果失败: {}", e))?;
    Ok(ModrinthSearchResult {
        total_hits: raw.total_hits,
        limit: raw.limit,
        offset: raw.offset,
        hits: raw
            .hits
            .into_iter()
            .map(|h| ModrinthSearchProject {
                project_id: h.project_id,
                slug: h.slug,
                title: h.title,
                description: h.description,
                author: h.author,
                icon_url: h.icon_url,
                downloads: h.downloads,
                categories: h.categories,
                client_side: h.client_side,
                server_side: h.server_side,
                date_modified: h.date_modified,
            })
            .collect(),
    })
}

#[tauri::command]
pub async fn get_modrinth_project_versions(
    project_id: String,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<ModrinthVersionInfo>, String> {
    if project_id.trim().is_empty() {
        return Err("项目 ID 不能为空".to_string());
    }
    let client = http_client(25)?;
    let mut list = fetch_project_versions_api(
        &client,
        project_id.trim(),
        game_version.as_deref(),
        loader.as_deref(),
    )
    .await?;
    list.sort_by(|a, b| {
        published_timestamp_ms(&b.date_published).cmp(&published_timestamp_ms(&a.date_published))
    });
    Ok(list)
}

#[tauri::command]
pub async fn fetch_modrinth_icon(url: String) -> Result<String, String> {
    if !is_allowed_icon_url(&url) {
        return Err("非法的图标地址（仅允许 https://cdn.modrinth.com）".to_string());
    }
    if let Ok(g) = ICON_CACHE.lock() {
        if let Some(cached) = g.get(&url) {
            return Ok(cached.clone());
        }
    }

    let client = http_client(20)?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("下载图标失败: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("图标请求失败 HTTP {}", resp.status().as_u16()));
    }
    let mime = match resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
    {
        "image/webp" => "image/webp",
        "image/jpeg" => "image/jpeg",
        "image/gif" => "image/gif",
        _ => "image/png",
    };
    let bytes = resp.bytes().await.map_err(|e| format!("读取图标数据失败: {}", e))?;
    if bytes.len() > MAX_ICON_BYTES {
        return Err("图标体积超出限制".to_string());
    }
    let data_uri = format!(
        "data:{};base64,{}",
        mime,
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    );
    if let Ok(mut g) = ICON_CACHE.lock() {
        if g.len() >= 256 {
            g.clear();
        }
        g.insert(url, data_uri.clone());
    }
    Ok(data_uri)
}

#[tauri::command]
pub async fn get_installed_modrinth_mods(
    game_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<InstalledModrinthMod>, String> {
    let mods_dir = resolve_game_mods_dir(app_context.inner(), &game_name)?;
    let manifest = read_manifest(&mods_dir);
    Ok(manifest
        .into_iter()
        .filter(|e| sanitize_jar_filename(&e.filename).is_ok() && mods_dir.join(&e.filename).is_file())
        .collect())
}

#[tauri::command]
pub async fn install_modrinth_version(
    game_name: String,
    version_id: String,
    game_version: Option<String>,
    loader: Option<String>,
    include_optional: Option<bool>,
    app: AppHandle,
    app_context: State<'_, AppContext>,
) -> Result<String, String> {
    if version_id.trim().is_empty() {
        return Err("版本 ID 不能为空".to_string());
    }
    let mods_dir = resolve_game_mods_dir(app_context.inner(), &game_name)?;
    fs::create_dir_all(&mods_dir).map_err(|e| format!("创建 mods 目录失败: {}", e))?;

    let task_id = format!("mr-{}", uuid::Uuid::new_v4().simple());
    let token = CancellationToken::new();
    INSTALL_CANCELLATIONS
        .lock()
        .map_err(|_| "内部状态锁异常".to_string())?
        .insert(task_id.clone(), token.clone());

    let app_bg = app.clone();
    let tid_bg = task_id.clone();
    let game_bg = game_name.clone();
    let include_opt = include_optional.unwrap_or(false);
    tauri::async_runtime::spawn(async move {
        let _ = run_install_task(
            app_bg,
            game_bg,
            tid_bg,
            version_id,
            game_version,
            loader,
            include_opt,
            mods_dir,
            token,
        )
        .await;
    });

    Ok(task_id)
}

#[tauri::command]
pub fn cancel_modrinth_install(task_id: String) -> Result<String, String> {
    let map = INSTALL_CANCELLATIONS
        .lock()
        .map_err(|_| "内部状态锁异常".to_string())?;
    if let Some(token) = map.get(&task_id) {
        token.cancel();
        Ok("已发送取消请求".to_string())
    } else {
        Err("未找到对应的安装任务（可能已完成）".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_version(
        id: &str,
        pid: &str,
        vt: &str,
        date: &str,
        gvs: &[&str],
        loaders: &[&str],
        filename: &str,
    ) -> ModrinthVersionInfo {
        ModrinthVersionInfo {
            id: id.to_string(),
            project_id: pid.to_string(),
            name: format!("{} {}", id, vt),
            version_number: format!("1.0-{}", id),
            version_type: vt.to_string(),
            game_versions: gvs.iter().map(|s| s.to_string()).collect(),
            loaders: loaders.iter().map(|s| s.to_string()).collect(),
            date_published: date.to_string(),
            file: if filename.is_empty() {
                None
            } else {
                Some(ModrinthFileInfo {
                    url: format!("https://cdn.modrinth.com/{}", filename),
                    filename: filename.to_string(),
                    primary: true,
                    size: 100,
                    sha1: None,
                    sha512: None,
                })
            },
            dependencies: vec![],
        }
    }

    fn raw_file(url: &str, filename: &str, primary: bool) -> RawFile {
        RawFile {
            url: url.to_string(),
            filename: filename.to_string(),
            primary,
            size: 1234,
            hashes: Some(RawHashes {
                sha1: Some("abc".to_string()),
                sha512: Some("def".to_string()),
            }),
        }
    }

    #[test]
    fn search_facets_build_and_validate_tokens() {
        let facets = build_search_facets("mod", Some("1.20.1"), Some("Fabric"))
            .expect("valid facets");
        assert_eq!(facets[0], vec!["project_type:mod".to_string()]);
        assert!(facets.iter().any(|f| f.contains(&"versions:1.20.1".to_string())));
        assert!(facets.iter().any(|f| f.contains(&"categories:fabric".to_string())));

        let all_loader = build_search_facets("mod", None, Some("all")).unwrap();
        assert_eq!(all_loader.len(), 1);
        assert!(build_search_facets("mod", Some("1.20.1\"],evil"), None).is_err());
        assert!(normalize_project_type(Some("executable")).is_err());
        assert_eq!(normalize_sort(Some("downloads")), "downloads");
        assert_eq!(normalize_sort(Some("sql")), "relevance");
    }

    #[test]
    fn sanitize_filename_blocks_traversal_and_non_jar() {
        assert!(sanitize_jar_filename("sodium-0.5.13+mc1.20.1.jar").is_ok());
        assert!(sanitize_jar_filename("../evil.jar").is_err());
        assert!(sanitize_jar_filename("a/b.jar").is_err());
        assert!(sanitize_jar_filename("a\\b.jar").is_err());
        assert!(sanitize_jar_filename("evil.exe").is_err());
        assert!(sanitize_jar_filename(" bad.jar").is_err());
        assert!(sanitize_jar_filename("bad:name.jar").is_err());
    }

    #[test]
    fn extract_primary_file_prefers_primary_jar() {
        let files = vec![
            raw_file("https://cdn.modrinth.com/a.zip", "sources.zip", true),
            raw_file("https://cdn.modrinth.com/b.jar", "mod.jar", false),
            raw_file("https://cdn.modrinth.com/c.jar", "mod-p.jar", true),
        ];
        let picked = extract_primary_file(&files).unwrap();
        assert_eq!(picked.filename, "mod-p.jar");
        assert_eq!(picked.sha512.as_deref(), Some("def"));
        assert!(extract_primary_file(&[raw_file("https://cdn.modrinth.com/a.mrpack", "p.mrpack", true)]).is_none());
    }

    #[test]
    fn pick_best_version_prefers_release_then_newest() {
        let list = vec![
            make_version("v-alpha", "P", "alpha", "2026-03-01T00:00:00Z", &["1.20.1"], &["fabric"], "a.jar"),
            make_version("v-beta", "P", "beta", "2026-02-01T00:00:00Z", &["1.20.1"], &["fabric"], "b.jar"),
            make_version("v-rel-old", "P", "release", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "c.jar"),
            make_version("v-rel-new", "P", "release", "2025-06-01T00:00:00Z", &["1.20.1"], &["fabric"], "d.jar"),
            make_version("v-other", "P", "release", "2026-04-01T00:00:00Z", &["1.21"], &["forge"], "e.jar"),
        ];
        let best = pick_best_version(&list, Some("1.20.1"), Some("fabric")).unwrap();
        assert_eq!(best.id, "v-rel-new");
        assert!(pick_best_version(&list, Some("1.19.2"), Some("fabric")).is_none());
        assert_eq!(
            pick_best_version(&list, Some("1.21"), Some("forge")).unwrap().id,
            "v-other"
        );
        assert!(pick_best_version(&list, Some("1.21"), Some("neoforge")).is_none());
    }

    #[test]
    fn choose_dep_version_handles_pinned_compatibility() {
        let pool = vec![
            make_version("v1", "DEP", "release", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "d1.jar"),
            make_version("v2", "DEP", "release", "2025-06-01T00:00:00Z", &["1.20.1"], &["fabric"], "d2.jar"),
        ];
        let pinned_compat = make_version("pin-ok", "DEP", "beta", "2024-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "p1.jar");
        assert_eq!(
            choose_dep_version(&pool, Some(pinned_compat), Some("1.20.1"), Some("fabric")).unwrap().id,
            "pin-ok"
        );

        let pinned_incompat = make_version("pin-bad", "DEP", "release", "2026-01-01T00:00:00Z", &["1.21"], &["forge"], "p2.jar");
        assert_eq!(
            choose_dep_version(&pool, Some(pinned_incompat), Some("1.20.1"), Some("fabric")).unwrap().id,
            "v2"
        );
        assert!(choose_dep_version(&pool, None, Some("1.19.4"), Some("fabric")).is_none());
    }

    #[test]
    fn extract_dep_requests_and_dedup_handle_cycles_and_optional() {
        let mut a = make_version("a1", "A", "release", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "a.jar");
        a.dependencies = vec![
            ModrinthDependencyInfo { project_id: Some("B".into()), version_id: None, dependency_type: "required".into() },
            ModrinthDependencyInfo { project_id: Some("C".into()), version_id: None, dependency_type: "optional".into() },
            ModrinthDependencyInfo { project_id: Some("D".into()), version_id: None, dependency_type: "incompatible".into() },
            ModrinthDependencyInfo { project_id: Some("E".into()), version_id: None, dependency_type: "embedded".into() },
        ];
        assert_eq!(extract_dep_requests(&a, false).len(), 1);
        assert_eq!(extract_dep_requests(&a, true).len(), 2);

        let b = make_version("b1", "B", "release", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "b.jar");
        let a_dup = a.clone();
        let dedup = dedup_by_project(&[a, b, a_dup]);
        assert_eq!(dedup.len(), 2);
    }

    #[test]
    fn verify_hashes_prefers_sha512_and_requires_hash() {
        let info = ModrinthFileInfo {
            url: "u".into(),
            filename: "m.jar".into(),
            primary: true,
            size: 10,
            sha1: Some("1111".into()),
            sha512: Some("AAAA".into()),
        };
        assert!(verify_hashes(&info, "bad", "aaaa").is_ok());
        assert!(verify_hashes(&info, "1111", "wrong").is_err());

        let only_sha1 = ModrinthFileInfo { sha512: None, ..info.clone() };
        assert!(verify_hashes(&only_sha1, "1111", "x").is_ok());
        assert!(verify_hashes(&only_sha1, "bad", "x").is_err());

        let no_hash = ModrinthFileInfo { sha512: None, sha1: None, ..info };
        assert!(verify_hashes(&no_hash, "x", "y").is_err());
    }

    #[test]
    fn plan_file_actions_dedups_by_hash_and_blocks_manual_conflicts() {
        let mut p1 = make_version("v1", "P1", "release", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric"], "modA-1.0.jar");
        p1.file.as_mut().unwrap().sha512 = Some("hash-a".into());
        let planned = vec![PlannedFile {
            project_id: "P1".into(),
            version_id: "v1".into(),
            version_name: "modA".into(),
            file: p1.file.clone().unwrap(),
        }];

        let mut existing = HashMap::new();
        existing.insert("custom-named-copy.jar".to_string(), "HASH-A".to_string());
        let (dl, sk) = plan_file_actions(&planned, &existing, &[]).unwrap();
        assert_eq!(dl.len(), 0);
        assert_eq!(sk.len(), 1);

        let mut conflict_map = HashMap::new();
        conflict_map.insert("modA-1.0.jar".to_string(), "different-hash".to_string());
        assert!(plan_file_actions(&planned, &conflict_map, &[]).is_err());

        let manifest = vec![InstalledModrinthMod {
            project_id: "P1".into(),
            version_id: "v0".into(),
            filename: "modA-1.0.jar".into(),
            sha512: Some("old-hash".into()),
            name: None,
            installed_at: 1,
        }];
        let (dl2, _) = plan_file_actions(&planned, &conflict_map, &manifest).unwrap();
        assert_eq!(dl2.len(), 1);

        let same_ver_manifest = vec![InstalledModrinthMod { version_id: "v1".into(), ..manifest[0].clone() }];
        let (_, sk3) = plan_file_actions(&planned, &conflict_map, &same_ver_manifest).unwrap();
        assert_eq!(sk3.len(), 1);
    }

    #[test]
    fn manifest_merge_replaces_by_project_and_icon_host_checked() {
        let a = InstalledModrinthMod {
            project_id: "P1".into(), version_id: "1".into(), filename: "a.jar".into(),
            sha512: None, name: None, installed_at: 1,
        };
        let b = InstalledModrinthMod { version_id: "2".into(), filename: "b.jar".into(), ..a.clone() };
        let c = InstalledModrinthMod { project_id: "P2".into(), ..a.clone() };
        let merged = merge_manifest_entries(&[a.clone(), c], &[b]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged.iter().find(|m| m.project_id == "P1").unwrap().version_id, "2");

        assert!(is_allowed_icon_url("https://cdn.modrinth.com/data/abc/icon.png"));
        assert!(!is_allowed_icon_url("https://evil.com/icon.png"));
        assert!(!is_allowed_icon_url("http://cdn.modrinth.com/data/abc/icon.png"));
        assert!(!is_allowed_icon_url("file:///Users/x/.ssh/id_ed25519"));
        assert!(validate_game_name("My Instance 1").is_ok());
        assert!(validate_game_name("../escape").is_err());
        assert!(validate_game_name(".hidden").is_err());
    }

    #[tokio::test]
    async fn download_stream_verifies_sha512_and_rejects_corrupt_data() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt as _};
        let payload = b"fake-mod-jar-payload-12345".to_vec();
        let mut hasher = Sha512::new();
        hasher.update(&payload);
        let expected_sha512 = hex::encode(hasher.finalize());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = payload.clone();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                }
            }
        });

        let client = http_client(10).unwrap();
        let tmp_dir = std::env::temp_dir().join(format!("wecraft-mr-test-{}", uuid::Uuid::new_v4().simple()));
        let ok_dest = tmp_dir.join("ok.part");
        let info_ok = ModrinthFileInfo {
            url: format!("http://{}/a.jar", addr),
            filename: "a.jar".into(),
            primary: true,
            size: payload.len() as u64,
            sha1: None,
            sha512: Some(expected_sha512),
        };
        let token = CancellationToken::new();
        download_and_hash_file(&client, &info_ok, &ok_dest, &token, |_| {}).await.unwrap();
        assert_eq!(fs::read(&ok_dest).unwrap(), payload);

        let bad_dest = tmp_dir.join("bad.part");
        let info_bad = ModrinthFileInfo { sha512: Some("00".repeat(64)), ..info_ok };
        let err = download_and_hash_file(&client, &info_bad, &bad_dest, &token, |_| {}).await.unwrap_err();
        assert!(err.contains("SHA-512"));

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
