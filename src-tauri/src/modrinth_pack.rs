use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::DateTime;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::app_context::AppContext;
use crate::download::commands::deploy_game_version;
use crate::download::{DownloadManager, DownloadOptions};
use crate::game::GameManager;
use crate::modrinth::{api_base, download_and_hash_file, http_client, ModrinthFileInfo};
use crate::ModLoaderType;

const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_OVERRIDES_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_OVERRIDE_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_OVERRIDE_ENTRIES: usize = 50_000;
const MAX_PACK_FILES: usize = 10_000;
const DOWNLOAD_CONCURRENCY: usize = 4;

const FILES_ROOT_DIRS: &[&str] = &["mods", "resourcepacks", "shaderpacks", "config"];
const OVERRIDES_FORBIDDEN_ROOTS: &[&str] = &["versions", "libraries", "assets", "natives"];
const EXECUTABLE_EXTS: &[&str] = &[
    "exe", "bat", "cmd", "sh", "ps1", "msi", "dll", "so", "dylib", "com", "scr", "pif", "vbs",
];

static PACK_CANCELLATIONS: Lazy<Mutex<HashMap<String, CancellationToken>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static RESERVED_INSTANCE_NAMES: Lazy<Mutex<HashSet<String>>> =
    Lazy::new(|| Mutex::new(HashSet::new()));

struct NameReservation {
    name: String,
}

impl Drop for NameReservation {
    fn drop(&mut self) {
        if let Ok(mut set) = RESERVED_INSTANCE_NAMES.lock() {
            set.remove(&self.name);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackVersionFileInfo {
    pub url: String,
    pub filename: String,
    pub size: u64,
    pub sha1: Option<String>,
    pub sha512: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthPackVersion {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_published: String,
    pub file: Option<PackVersionFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPackSummary {
    pub suggested_name: String,
    pub pack_name: String,
    pub pack_version_id: String,
    pub mc_version: String,
    pub loader: String,
    pub loader_version: Option<String>,
    pub file_count: usize,
    pub total_download_bytes: u64,
    pub overrides_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthPackProgress {
    pub task_id: String,
    pub game_name: String,
    pub pack_name: String,
    pub status: String,
    pub percent: u32,
    pub stage: String,
    pub current_file: Option<String>,
    pub current_index: u32,
    pub total_count: u32,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
struct RawHashes {
    sha1: Option<String>,
    sha512: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
struct RawPackFile {
    #[serde(default)]
    path: String,
    #[serde(default)]
    downloads: Vec<String>,
    hashes: Option<RawHashes>,
    env: Option<RawEnv>,
    #[serde(default)]
    #[serde(rename = "fileSize")]
    file_size: u64,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
struct RawEnv {
    client: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
struct RawPackIndex {
    #[serde(default)]
    #[serde(rename = "formatVersion")]
    format_version: u32,
    #[serde(default)]
    game: String,
    #[serde(default)]
    #[serde(rename = "versionId")]
    version_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    files: Vec<RawPackFile>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct PlannedPackFile {
    rel_path: PathBuf,
    rel_display: String,
    urls: Vec<String>,
    size: u64,
    sha1: Option<String>,
    sha512: Option<String>,
}

struct LoaderPlan {
    loader_type: ModLoaderType,
    loader_version: Option<String>,
    loader_label: String,
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn published_timestamp_ms(v: &str) -> i64 {
    DateTime::parse_from_rfc3339(v)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

pub(crate) fn validate_instance_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 80
        || name.starts_with('.')
        || name.contains("..")
        || name.chars().any(|c| {
            c.is_control() || "/\\:*?\"<>|".contains(c)
        })
    {
        return Err(format!("非法的实例名称: {:?}", name));
    }
    Ok(())
}

fn sanitize_suggested_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !"\u{5c}:*?\"<>|/".contains(*c))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim().to_string();
    let mut s = trimmed.chars().take(60).collect::<String>();
    if s.is_empty() || s.contains("..") {
        s = "Modpack".to_string();
    }
    if s.starts_with('.') {
        s = s.trim_start_matches('.').to_string();
    }
    if s.is_empty() {
        s = "Modpack".to_string();
    }
    s
}

fn extension_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
}

fn is_executable_extension(rel: &Path) -> bool {
    match extension_lower(rel) {
        Some(ext) => EXECUTABLE_EXTS.contains(&ext.as_str()),
        None => true,
    }
}

fn has_disallowed_segments(path_str: &str) -> bool {
    if path_str.trim().is_empty()
        || path_str.trim() != path_str
        || path_str.starts_with('/')
        || path_str.starts_with('\\')
        || path_str.contains('\\')
        || path_str.contains(':')
        || path_str.chars().any(|c| c.is_control())
    {
        return true;
    }
    for seg in path_str.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.starts_with('.') {
            return true;
        }
    }
    false
}

fn validate_files_entry_path(path_str: &str) -> Result<PathBuf, String> {
    if has_disallowed_segments(path_str) {
        return Err(format!("整合包文件路径不安全: {}", path_str));
    }
    let rel = PathBuf::from(path_str);
    let first = rel
        .components()
        .next()
        .and_then(|c| c.as_os_str().to_str())
        .unwrap_or("");
    if !FILES_ROOT_DIRS.contains(&first) {
        return Err(format!(
            "整合包文件目录 {} 不在允许范围（mods/resourcepacks/shaderpacks/config）",
            first
        ));
    }
    if is_executable_extension(&rel) {
        return Err(format!("整合包文件扩展名不允许: {}", path_str));
    }
    if first == "mods" && extension_lower(&rel).as_deref() != Some("jar") {
        return Err(format!("mods 目录下只允许 .jar 文件: {}", path_str));
    }
    Ok(rel)
}

fn validate_override_rel_path(rel: &Path) -> Result<(), String> {
    let s = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/");
    if has_disallowed_segments(&s) {
        return Err(format!("overrides 包含不安全路径: {}", s));
    }
    let first = rel
        .components()
        .next()
        .and_then(|c| c.as_os_str().to_str())
        .unwrap_or("");
    if OVERRIDES_FORBIDDEN_ROOTS.contains(&first) {
        return Err(format!("overrides 不允许写入目录 {}: {}", first, s));
    }
    if is_executable_extension(rel) {
        return Err(format!("overrides 包含可执行文件或未知扩展名文件: {}", s));
    }
    Ok(())
}

fn is_safe_download_url(url_str: &str) -> bool {
    reqwest::Url::parse(url_str)
        .ok()
        .map(|u| {
            if u.scheme() == "https" {
                u.host_str().is_some()
            } else if u.scheme() == "http" {
                matches!(u.host_str(), Some("127.0.0.1") | Some("localhost") | Some("::1"))
            } else {
                false
            }
        })
        .unwrap_or(false)
}

fn is_valid_hash_hex(s: Option<&str>, len: usize) -> bool {
    s.map(|v| v.trim().len() == len && v.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(false)
}

fn parse_and_plan_index(
    index: &RawPackIndex,
) -> Result<(Vec<PlannedPackFile>, usize), String> {
    if index.format_version != 1 {
        return Err(format!(
            "不支持的整合包格式版本 formatVersion={}（仅支持 1）",
            index.format_version
        ));
    }
    if !index.game.is_empty() && index.game != "minecraft" {
        return Err(format!("非 Minecraft 整合包: game={}", index.game));
    }
    if index.version_id.trim().is_empty() {
        return Err("整合包索引缺少 Minecraft versionId".to_string());
    }
    if index.files.len() > MAX_PACK_FILES {
        return Err(format!("整合包文件数量超过上限 {}", MAX_PACK_FILES));
    }

    let mut planned = Vec::new();
    let mut skipped = 0usize;
    let mut seen: HashMap<PathBuf, Option<String>> = HashMap::new();

    for f in &index.files {
        let client_unsupported = f
            .env
            .as_ref()
            .and_then(|e| e.client.as_deref())
            .map(|v| v.eq_ignore_ascii_case("unsupported"))
            .unwrap_or(false);
        if client_unsupported {
            skipped += 1;
            continue;
        }

        let rel = validate_files_entry_path(&f.path)?;
        let sha512 = f
            .hashes
            .as_ref()
            .and_then(|h| h.sha512.clone())
            .filter(|s| is_valid_hash_hex(Some(s), 128));
        let sha1 = f
            .hashes
            .as_ref()
            .and_then(|h| h.sha1.clone())
            .filter(|s| is_valid_hash_hex(Some(s), 40));
        if sha512.is_none() && sha1.is_none() {
            return Err(format!("文件 {} 缺少有效的 sha512/sha1 哈希，拒绝安装", f.path));
        }

        let urls: Vec<String> = f
            .downloads
            .iter()
            .map(|u| u.trim().to_string())
            .filter(|u| is_safe_download_url(u))
            .collect();
        if urls.is_empty() {
            return Err(format!("文件 {} 没有可用的 https 下载地址", f.path));
        }

        if let Some(prev_sha) = seen.get(&rel) {
            if prev_sha != &sha512 {
                return Err(format!("整合包内存在同路径但内容不同的条目: {}", f.path));
            }
            continue;
        }
        seen.insert(rel.clone(), sha512.clone());

        planned.push(PlannedPackFile {
            rel_path: rel,
            rel_display: f.path.replace('\\', "/"),
            urls,
            size: f.file_size,
            sha1,
            sha512,
        });
    }

    Ok((planned, skipped))
}

fn resolve_loader_plan(
    deps: &BTreeMap<String, String>,
    pack_loaders: &[String],
    loader_version_override: Option<&str>,
) -> Result<LoaderPlan, String> {
    for key in ["forge", "neoforge", "quilt-loader", "quilt", "liteloader"] {
        if deps.contains_key(key) {
            return Err(format!(
                "整合包使用 {} 加载器，WeCraft 当前一键安装仅支持原版（Vanilla）与 Fabric",
                key
            ));
        }
    }
    for l in pack_loaders {
        let ll = l.to_ascii_lowercase();
        if matches!(ll.as_str(), "forge" | "neoforge" | "quilt" | "quilt-loader" | "liteloader") {
            return Err(format!(
                "整合包使用 {} 加载器，WeCraft 当前一键安装仅支持原版（Vanilla）与 Fabric",
                l
            ));
        }
    }

    let override_v = loader_version_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(fv) = deps.get("fabric-loader") {
        let v = override_v.or_else(|| {
            let t = fv.trim();
            if t.is_empty() { None } else { Some(t.to_string()) }
        });
        return Ok(LoaderPlan {
            loader_type: ModLoaderType::Fabric,
            loader_version: v,
            loader_label: "fabric".to_string(),
        });
    }

    let has_fabric_tag = pack_loaders.iter().any(|l| l.eq_ignore_ascii_case("fabric"));
    if has_fabric_tag || override_v.is_some() {
        return Ok(LoaderPlan {
            loader_type: ModLoaderType::Fabric,
            loader_version: override_v,
            loader_label: "fabric".to_string(),
        });
    }

    Ok(LoaderPlan {
        loader_type: ModLoaderType::Vanilla,
        loader_version: None,
        loader_label: "vanilla".to_string(),
    })
}

fn extract_pack_file_from_raw(
    files: &[serde_json::Value],
) -> Option<PackVersionFileInfo> {
    let candidates: Vec<PackVersionFileInfo> = files
        .iter()
        .filter_map(|v| serde_json::from_value::<RawModrinthFile>(v.clone()).ok())
        .filter(|f| !f.url.trim().is_empty())
        .map(|f| PackVersionFileInfo {
            url: f.url,
            filename: f.filename,
            size: f.size,
            sha1: f.hashes.as_ref().and_then(|h| h.sha1.clone()),
            sha512: f.hashes.as_ref().and_then(|h| h.sha512.clone()),
        })
        .collect();

    let is_mrpack = |f: &PackVersionFileInfo| {
        f.filename.to_ascii_lowercase().ends_with(".mrpack")
    };
    candidates
        .iter()
        .find(|f| is_mrpack(f))
        .or_else(|| candidates.first())
        .cloned()
}

#[derive(Debug, Deserialize)]
struct RawModrinthFile {
    #[serde(default)]
    url: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    size: u64,
    hashes: Option<RawHashes>,
}

fn parse_pack_version_json(v: &serde_json::Value) -> Result<ModrinthPackVersion, String> {
    let id = v["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Err("版本数据缺少 id".to_string());
    }
    let loaders = v["loaders"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    Ok(ModrinthPackVersion {
        id,
        project_id: v["project_id"].as_str().unwrap_or("").to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        version_number: v["version_number"].as_str().unwrap_or("").to_string(),
        version_type: v["version_type"].as_str().unwrap_or("release").to_string(),
        game_versions: v["game_versions"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        loaders,
        date_published: v["date_published"].as_str().unwrap_or("").to_string(),
        file: v["files"].as_array().and_then(|a| extract_pack_file_from_raw(a)),
    })
}

async fn fetch_pack_version_by_id(
    client: &reqwest::Client,
    version_id: &str,
) -> Result<ModrinthPackVersion, String> {
    if version_id.trim().is_empty() {
        return Err("版本 ID 不能为空".to_string());
    }
    let url = format!("{}/version/{}", api_base(), version_id.trim());
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("请求整合包版本失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取版本响应失败: {}", e))?;
    if !status.is_success() {
        return Err(format!("获取整合包版本失败 (HTTP {}): {}", status.as_u16(), text));
    }
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析版本 JSON 失败: {}", e))?;
    parse_pack_version_json(&value)
}

fn read_index_from_zip<R: Read + Seek>(reader: R) -> Result<(RawPackIndex, u64), String> {
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("无法打开整合包压缩文件: {}", e))?;
    let overrides_bytes = estimate_overrides_size(&mut archive)?;
    let mut entry = archive
        .by_name("modrinth.index.json")
        .map_err(|_| "压缩包内缺少 modrinth.index.json（不是有效的 Modrinth 整合包）".to_string())?;
    if entry.size() > MAX_INDEX_BYTES {
        return Err("modrinth.index.json 体积超出 16MB 上限".to_string());
    }
    let mut buf = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取 modrinth.index.json 失败: {}", e))?;
    let index: RawPackIndex = serde_json::from_slice(&buf)
        .map_err(|e| format!("解析 modrinth.index.json 失败: {}", e))?;
    Ok((index, overrides_bytes))
}

fn is_entry_symlink(entry: &zip::read::ZipFile<'_>) -> bool {
    entry
        .unix_mode()
        .map(|m| (m & 0o170000) == 0o120000)
        .unwrap_or(false)
}

fn entry_override_rel(entry: &zip::read::ZipFile<'_>) -> Result<Option<PathBuf>, String> {
    let raw_name = entry.name();
    let name = raw_name.replace('\\', "/");
    if name.ends_with('/') {
        return Ok(None);
    }
    let stripped = name
        .strip_prefix("overrides/")
        .or_else(|| name.strip_prefix("/overrides/"));
    let Some(rel_str) = stripped else {
        return Ok(None);
    };
    if rel_str.is_empty() {
        return Ok(None);
    }
    let rel = PathBuf::from(rel_str);
    validate_override_rel_path(&rel)?;
    Ok(Some(rel))
}

fn estimate_overrides_size<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Result<u64, String> {
    let mut total = 0u64;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩条目失败: {}", e))?;
        let Some(rel) = entry_override_rel(&entry)? else {
            continue;
        };
        if entry.is_symlink() || is_entry_symlink(&entry) {
            return Err(format!("overrides 不允许符号链接: {}", rel.display()));
        }
        let size = entry.size();
        if size > MAX_OVERRIDE_FILE_BYTES {
            return Err(format!("overrides 单文件超出大小限制: {}", rel.display()));
        }
        total = total.saturating_add(size);
        count += 1;
        if total > MAX_OVERRIDES_TOTAL_BYTES || count > MAX_OVERRIDE_ENTRIES {
            return Err("overrides 解压体积或文件数量超出安全上限".to_string());
        }
    }
    Ok(total)
}

fn extract_overrides_to_dir(pack_path: &Path, dest_dir: &Path) -> Result<u64, String> {
    let file = fs::File::open(pack_path).map_err(|e| format!("打开整合包失败: {}", e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解压整合包失败: {}", e))?;
    let mut total_written = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩条目失败: {}", e))?;
        let Some(rel) = entry_override_rel(&entry)? else {
            continue;
        };
        if entry.is_symlink() || is_entry_symlink(&entry) {
            return Err(format!("overrides 不允许符号链接: {}", rel.display()));
        }
        let out_path = dest_dir.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建 overrides 目录失败: {}", e))?;
        }
        let mut out = fs::File::create(&out_path)
            .map_err(|e| format!("创建 overrides 文件失败 {}: {}", rel.display(), e))?;
        let mut limited = (&mut entry).take(MAX_OVERRIDE_FILE_BYTES + 1);
        let n = std::io::copy(&mut limited, &mut out)
            .map_err(|e| format!("写入 overrides 文件失败 {}: {}", rel.display(), e))?;
        if n > MAX_OVERRIDE_FILE_BYTES {
            return Err(format!("overrides 文件实际解压大小超限: {}", rel.display()));
        }
        total_written = total_written.saturating_add(n);
        if total_written > MAX_OVERRIDES_TOTAL_BYTES {
            return Err("overrides 实际解压总大小超出上限".to_string());
        }
    }
    Ok(total_written)
}

fn copy_tree_filtered(src_root: &Path, dst_root: &Path, restrict_files_rules: bool) -> Result<usize, String> {
    let mut copied = 0usize;
    let mut stack = vec![src_root.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let entries = fs::read_dir(&cur).map_err(|e| format!("读取目录 {} 失败: {}", cur.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("遍历目录失败: {}", e))?;
            let ft = entry
                .file_type()
                .map_err(|e| format!("获取文件类型失败: {}", e))?;
            let p = entry.path();
            if ft.is_symlink() {
                return Err(format!("暂存目录存在符号链接: {}", p.display()));
            }
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                let rel = p
                    .strip_prefix(src_root)
                    .map_err(|e| format!("路径转换失败: {}", e))?;
                if restrict_files_rules {
                    let rel_str = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/");
                    validate_files_entry_path(&rel_str)?;
                } else {
                    validate_override_rel_path(rel)?;
                }
                let dst = dst_root.join(rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {}", e))?;
                }
                fs::copy(&p, &dst)
                    .map_err(|e| format!("复制文件到实例失败 {}: {}", rel.display(), e))?;
                copied += 1;
            }
        }
    }
    Ok(copied)
}

fn emit_pack_progress(app: &AppHandle, p: &ModrinthPackProgress) {
    let _ = app.emit("modrinth-pack-progress", p);
}

fn cleanup_failed_instance(gm: &GameManager, ctx: &AppContext, game_name: &str) {
    if let Err(e) = gm.delete_game(game_name, true) {
        let _ = e;
    }
    let dir = ctx.game_dir(game_name);
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
}

async fn ensure_fabric_loader_version(mc_version: &str) -> Result<String, String> {
    let list = crate::modloader::get_fabric_versions(mc_version.to_string()).await?;
    list.versions
        .iter()
        .find(|v| v.stable)
        .or_else(|| list.versions.first())
        .map(|v| v.version.clone())
        .ok_or_else(|| format!("未找到适用于 Minecraft {} 的 Fabric 加载器版本", mc_version))
}

fn read_local_index_summary(
    pack_path: &Path,
    fallback_name: &str,
) -> Result<LocalPackSummary, String> {
    let metadata = fs::metadata(pack_path).map_err(|e| format!("无法读取本地整合包文件: {}", e))?;
    if !metadata.is_file() {
        return Err("所选路径不是文件".to_string());
    }
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err("本地整合包体积超出 2GB 上限".to_string());
    }
    let lower = pack_path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !(lower.ends_with(".mrpack") || lower.ends_with(".zip")) {
        return Err("仅支持导入 .mrpack 或 .zip 格式的整合包".to_string());
    }
    let f = fs::File::open(pack_path).map_err(|e| format!("打开整合包失败: {}", e))?;
    let (index, overrides_bytes) = read_index_from_zip(f)?;
    let mc_version = index.version_id.clone();
    let plan = resolve_loader_plan(&index.dependencies, &[], None)?;
    let (planned, skipped) = parse_and_plan_index(&index)?;
    let total_download_bytes: u64 = planned.iter().map(|p| p.size).sum();
    let pack_name = if index.name.trim().is_empty() {
        fallback_name.to_string()
    } else {
        index.name.trim().to_string()
    };
    let suggested = sanitize_suggested_name(&if index.name.trim().is_empty() {
        fallback_name.to_string()
    } else {
        format!("{}-{}", index.name.trim(), mc_version)
    });
    Ok(LocalPackSummary {
        suggested_name: suggested,
        pack_name,
        pack_version_id: index.version_id,
        mc_version,
        loader: plan.loader_label,
        loader_version: plan.loader_version,
        file_count: planned.len() + skipped,
        total_download_bytes,
        overrides_bytes,
    })
}

fn validate_new_instance_available(
    gm: &GameManager,
    ctx: &AppContext,
    game_name: &str,
) -> Result<NameReservation, String> {
    validate_instance_name(game_name)?;
    let reserved_inserted = {
        let mut set = RESERVED_INSTANCE_NAMES
            .lock()
            .map_err(|_| "实例名称预留锁异常".to_string())?;
        if !set.insert(game_name.to_string()) {
            false
        } else {
            true
        }
    };
    if !reserved_inserted {
        return Err(format!("已有任务正在创建同名实例 {}", game_name));
    }
    let reservation = NameReservation {
        name: game_name.to_string(),
    };
    if gm.get_game(game_name).is_some() || ctx.game_dir(game_name).exists() {
        return Err(format!("实例名称 {} 已存在，请换一个名称", game_name));
    }
    Ok(reservation)
}

enum PackSource {
    Online { version_id: String },
    Local { file_path: PathBuf },
}

async fn run_pack_install_task(
    app: AppHandle,
    task_id: String,
    game_name: String,
    source: PackSource,
    loader_version_override: Option<String>,
    token: CancellationToken,
) {
    let reservation_result = {
        let gm = app.state::<GameManager>();
        let ctx = app.state::<AppContext>();
        validate_new_instance_available(gm.inner(), ctx.inner(), &game_name)
    };
    let _reservation = match reservation_result {
        Ok(r) => r,
        Err(e) => {
            emit_pack_progress(
                &app,
                &ModrinthPackProgress {
                    task_id: task_id.clone(),
                    game_name: game_name.clone(),
                    pack_name: game_name.clone(),
                    status: "error".to_string(),
                    percent: 0,
                    stage: "done".to_string(),
                    current_file: None,
                    current_index: 0,
                    total_count: 0,
                    message: e,
                },
            );
            if let Ok(mut map) = PACK_CANCELLATIONS.lock() {
                map.remove(&task_id);
            }
            return;
        }
    };

    let staging_dir = std::env::temp_dir()
        .join("wecraft-modpack-staging")
        .join(&task_id);
    let mut pack_name_display = game_name.clone();
    let source_tag = match &source {
        PackSource::Online { .. } => "modrinth",
        PackSource::Local { .. } => "local",
    };

    let result: Result<String, String> = async {
        fs::create_dir_all(&staging_dir).map_err(|e| format!("创建临时目录失败: {}", e))?;
        let client = http_client(300)?;
        let (pack_path, online_meta) = match source {
            PackSource::Online { version_id } => {
                let meta = fetch_pack_version_by_id(&client, &version_id).await?;
                let file = meta.file.clone().ok_or_else(|| {
                    "该整合包版本没有可下载的 .mrpack 文件".to_string()
                })?;
                if !is_safe_download_url(&file.url) {
                    return Err("整合包下载地址不安全（仅允许 https）".to_string());
                }
                let info = ModrinthFileInfo {
                    url: file.url.clone(),
                    filename: if file.filename.is_empty() {
                        "pack.mrpack".to_string()
                    } else {
                        file.filename.clone()
                    },
                    primary: true,
                    size: file.size,
                    sha1: file.sha1.clone(),
                    sha512: file.sha512.clone(),
                };
                if info.sha512.is_none() && info.sha1.is_none() {
                    return Err("整合包文件缺少 sha512/sha1 校验哈希".to_string());
                }
                let dest = staging_dir.join("pack.mrpack");
                let last_emit = Mutex::new(Instant::now());
                let app_ref = &app;
                let tid = &task_id;
                let gname = &game_name;
                let pname = &meta.name;
                download_and_hash_file(&client, &info, &dest, &token, |received| {
                    if let Ok(mut t) = last_emit.lock() {
                        if t.elapsed() >= Duration::from_millis(200) {
                            *t = Instant::now();
                            let ratio = if file.size > 0 {
                                (received as f64 / file.size as f64).min(1.0)
                            } else {
                                0.3
                            };
                            emit_pack_progress(
                                app_ref,
                                &ModrinthPackProgress {
                                    task_id: tid.clone(),
                                    game_name: gname.clone(),
                                    pack_name: pname.clone(),
                                    status: "running".to_string(),
                                    percent: (2.0 + ratio * 10.0) as u32,
                                    stage: "pack_download".to_string(),
                                    current_file: Some(info.filename.clone()),
                                    current_index: 0,
                                    total_count: 0,
                                    message: format!(
                                        "正在下载整合包 {} ({:.1} / {:.1} MB)",
                                        info.filename,
                                        received as f64 / 1048576.0,
                                        file.size as f64 / 1048576.0
                                    ),
                                },
                            );
                        }
                    }
                })
                .await?;
                (dest, Some(meta))
            }
            PackSource::Local { file_path } => (file_path, None),
        };

        if token.is_cancelled() {
            return Err("__CANCELLED__".to_string());
        }

        emit_pack_progress(
            &app,
            &ModrinthPackProgress {
                task_id: task_id.clone(),
                game_name: game_name.clone(),
                pack_name: pack_name_display.clone(),
                status: "running".to_string(),
                percent: 13,
                stage: "extracting".to_string(),
                current_file: None,
                current_index: 0,
                total_count: 0,
                message: "正在解析整合包索引并解压配置文件...".to_string(),
            },
        );

        let pack_for_index = pack_path.clone();
        let (raw_index, _) = tokio::task::spawn_blocking(move || {
            let f = fs::File::open(&pack_for_index).map_err(|e| format!("打开整合包失败: {}", e))?;
            read_index_from_zip(f)
        })
        .await
        .map_err(|e| format!("解析整合包任务异常: {}", e))??;

        if index_is_unsupported(&raw_index) {
            return Err("整合包索引格式不受支持".to_string());
        }
        if !raw_index.name.trim().is_empty() {
            pack_name_display = raw_index.name.trim().to_string();
        }

        let mc_version = raw_index.version_id.trim().to_string();
        let pack_loaders: Vec<String> = online_meta
            .as_ref()
            .map(|m| m.loaders.clone())
            .unwrap_or_default();
        let mut loader_plan = resolve_loader_plan(
            &raw_index.dependencies,
            &pack_loaders,
            loader_version_override.as_deref(),
        )?;
        if loader_plan.loader_type == ModLoaderType::Fabric && loader_plan.loader_version.is_none() {
            loader_plan.loader_version = Some(ensure_fabric_loader_version(&mc_version).await?);
        }

        let (planned, skipped_env_count) = parse_and_plan_index(&raw_index)?;

        if token.is_cancelled() {
            return Err("__CANCELLED__".to_string());
        }

        let overrides_dir = staging_dir.join("overrides");
        let pack_for_ov = pack_path.clone();
        let ov_dest = overrides_dir.clone();
        tokio::task::spawn_blocking(move || extract_overrides_to_dir(&pack_for_ov, &ov_dest))
            .await
            .map_err(|e| format!("解压 overrides 任务异常: {}", e))??;

        let options = DownloadOptions {
            game_name: game_name.clone(),
            version_id: mc_version.clone(),
            loader_type: loader_plan.loader_type,
            loader_version: loader_plan.loader_version.clone(),
            target_existing_game: None,
        };
        let version_key = format!("pack-{}", task_id);
        {
            let gm = app.state::<GameManager>();
            let dm = app.state::<DownloadManager>();
            let ctx = app.state::<AppContext>();
            emit_pack_progress(
                &app,
                &ModrinthPackProgress {
                    task_id: task_id.clone(),
                    game_name: game_name.clone(),
                    pack_name: pack_name_display.clone(),
                    status: "running".to_string(),
                    percent: 16,
                    stage: "deploying_game".to_string(),
                    current_file: None,
                    current_index: 0,
                    total_count: planned.len() as u32,
                    message: format!(
                        "正在部署 {} {} 基础游戏与运行库...",
                        if loader_plan.loader_label == "fabric" { "Fabric" } else { "Vanilla" },
                        mc_version
                    ),
                },
            );
            deploy_game_version(
                options,
                gm.inner(),
                dm.inner(),
                ctx.inner(),
                &app,
                &version_key,
                &token,
            )
            .await?;
        }

        if token.is_cancelled() {
            return Err("__CANCELLED__".to_string());
        }

        let staging_files = staging_dir.join("files");
        fs::create_dir_all(&staging_files)
            .map_err(|e| format!("创建模组暂存目录失败: {}", e))?;

        let total_bytes: u64 = planned.iter().map(|p| p.size.max(1)).sum::<u64>().max(1);
        let bytes_done_per_file: Arc<Vec<AtomicU64>> =
            Arc::new(planned.iter().map(|_| AtomicU64::new(0)).collect());
        let completed_count = Arc::new(AtomicU64::new(0));
        let last_progress_emit = Arc::new(Mutex::new(Instant::now()));
        let planned_count = planned.len();

        let semaphore = Arc::new(tokio::sync::Semaphore::new(DOWNLOAD_CONCURRENCY));
        let mut join_set: JoinSet<Result<(), (usize, String)>> = JoinSet::new();

        for (idx, item) in planned.into_iter().enumerate() {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| format!("并发控制异常: {}", e))?;
            let client_c = client.clone();
            let token_c = token.clone();
            let staging_c = staging_files.clone();
            let counters_c = bytes_done_per_file.clone();
            let completed_c = completed_count.clone();
            let emit_lock_c = last_progress_emit.clone();
            let app_c = app.clone();
            let tid_c = task_id.clone();
            let gname_c = game_name.clone();
            let pname_c = pack_name_display.clone();

            join_set.spawn(async move {
                let _permit = permit;
                let part_path = staging_c.join(format!("{}.part", idx));
                let mut last_err = String::new();
                for url in &item.urls {
                    if token_c.is_cancelled() {
                        return Err((idx, "__CANCELLED__".to_string()));
                    }
                    let info = ModrinthFileInfo {
                        url: url.clone(),
                        filename: item.rel_display.clone(),
                        primary: true,
                        size: item.size,
                        sha1: item.sha1.clone(),
                        sha512: item.sha512.clone(),
                    };
                    let completed_for_cb = completed_c.clone();
                    let counters_ref = counters_c.clone();
                    let emit_ref = emit_lock_c.clone();
                    let app_ref = app_c.clone();
                    let tid_ref = tid_c.clone();
                    let gname_ref = gname_c.clone();
                    let pname_ref = pname_c.clone();
                    let fname_ref = item.rel_display.clone();
                    match download_and_hash_file(&client_c, &info, &part_path, &token_c, move |received| {
                        counters_ref[idx].store(received, Ordering::Relaxed);
                        if let Ok(mut guard) = emit_ref.lock() {
                            if guard.elapsed() >= Duration::from_millis(180) {
                                *guard = Instant::now();
                                let done_bytes: u64 = counters_ref
                                    .iter()
                                    .map(|a| a.load(Ordering::Relaxed))
                                    .sum();
                                let done_count = completed_for_cb.load(Ordering::Relaxed);
                                let ratio = (done_bytes as f64 / total_bytes as f64).min(1.0);
                                let percent = 20 + (ratio * 65.0) as u32;
                                emit_pack_progress(
                                    &app_ref,
                                    &ModrinthPackProgress {
                                        task_id: tid_ref.clone(),
                                        game_name: gname_ref.clone(),
                                        pack_name: pname_ref.clone(),
                                        status: "running".to_string(),
                                        percent: percent.min(85),
                                        stage: "downloading_files".to_string(),
                                        current_file: Some(fname_ref.clone()),
                                        current_index: done_count as u32,
                                        total_count: planned_count as u32,
                                        message: format!(
                                            "正在下载整合包文件 ({}/{})：{}",
                                            done_count, planned_count, fname_ref
                                        ),
                                    },
                                );
                            }
                        }
                    })
                    .await
                    {
                        Ok(()) => {
                            counters_c[idx].store(item.size.max(1), Ordering::Relaxed);
                            completed_c.fetch_add(1, Ordering::Relaxed);
                            return Ok(());
                        }
                        Err(e) => {
                            if token_c.is_cancelled() {
                                return Err((idx, "__CANCELLED__".to_string()));
                            }
                            last_err = e;
                            let _ = fs::remove_file(&part_path);
                        }
                    }
                }
                Err((idx, format!("{}（尝试 {} 个下载源均失败）", last_err, item.urls.len())))
            });
        }

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(())) => {}
                Ok(Err((_idx, msg))) => {
                    if msg == "__CANCELLED__" || token.is_cancelled() {
                        join_set.abort_all();
                        while join_set.join_next().await.is_some() {}
                        return Err("__CANCELLED__".to_string());
                    }
                    token.cancel();
                    join_set.abort_all();
                    while join_set.join_next().await.is_some() {}
                    return Err(format!("下载整合包文件失败: {}", msg));
                }
                Err(join_err) => {
                    join_set.abort_all();
                    while join_set.join_next().await.is_some() {}
                    return Err(format!("整合包下载子任务异常: {}", join_err));
                }
            }
        }

        if token.is_cancelled() {
            return Err("__CANCELLED__".to_string());
        }

        emit_pack_progress(
            &app,
            &ModrinthPackProgress {
                task_id: task_id.clone(),
                game_name: game_name.clone(),
                pack_name: pack_name_display.clone(),
                status: "running".to_string(),
                percent: 90,
                stage: "installing".to_string(),
                current_file: None,
                current_index: planned_count as u32,
                total_count: planned_count as u32,
                message: "正在写入模组、资源包与配置文件到实例...".to_string(),
            },
        );

        let ctx = app.state::<AppContext>();
        let game_dir = ctx.game_dir(&game_name);
        let sf_clone = staging_files.clone();
        let od_clone = overrides_dir.clone();
        let gd_clone = game_dir.clone();
        tokio::task::spawn_blocking(move || {
            let files_copied = copy_tree_filtered(&sf_clone, &gd_clone, true)?;
            let ov_copied = if od_clone.is_dir() {
                copy_tree_filtered(&od_clone, &gd_clone, false)?
            } else {
                0
            };
            Ok::<usize, String>(files_copied + ov_copied)
        })
        .await
        .map_err(|e| format!("写入实例文件任务异常: {}", e))??;

        let provenance = serde_json::json!({
            "source": source_tag,
            "projectId": online_meta.as_ref().map(|m| m.project_id.clone()),
            "versionId": online_meta.as_ref().map(|m| m.id.clone()),
            "packName": pack_name_display,
            "packVersionNumber": online_meta.as_ref().map(|m| m.version_number.clone()),
            "mcVersion": mc_version,
            "loader": loader_plan.loader_label,
            "loaderVersion": loader_plan.loader_version,
            "installedAt": now_unix_secs(),
            "filesCount": planned_count,
            "skippedClientUnsupportedCount": skipped_env_count,
        });
        let provenance_text = serde_json::to_string_pretty(&provenance)
            .map_err(|e| format!("序列化来源信息失败: {}", e))?;
        fs::write(game_dir.join(".wecraft-pack.json"), provenance_text)
            .map_err(|e| format!("写入整合包来源记录失败: {}", e))?;

        let _ = fs::remove_dir_all(&staging_dir);

        Ok(format!(
            "整合包安装完成：{}（{} 个文件，跳过 {} 个服务端专用文件）",
            pack_name_display, planned_count, skipped_env_count
        ))
    }
    .await;

    if let Ok(mut map) = PACK_CANCELLATIONS.lock() {
        map.remove(&task_id);
    }

    match result {
        Ok(msg) => {
            emit_pack_progress(
                &app,
                &ModrinthPackProgress {
                    task_id: task_id.clone(),
                    game_name: game_name.clone(),
                    pack_name: pack_name_display,
                    status: "completed".to_string(),
                    percent: 100,
                    stage: "done".to_string(),
                    current_file: None,
                    current_index: 0,
                    total_count: 0,
                    message: msg,
                },
            );
            let _ = app.emit(
                "download-complete",
                serde_json::json!({
                    "game_name": game_name,
                    "version_id": format!("pack-{}", task_id),
                    "status": "success"
                }),
            );
        }
        Err(e) => {
            let cancelled = token.is_cancelled() || e == "__CANCELLED__" || e == "下载已取消" || e == "已取消";
            {
                let gm = app.state::<GameManager>();
                let ctx = app.state::<AppContext>();
                cleanup_failed_instance(gm.inner(), ctx.inner(), &game_name);
            }
            let _ = fs::remove_dir_all(&staging_dir);
            emit_pack_progress(
                &app,
                &ModrinthPackProgress {
                    task_id: task_id.clone(),
                    game_name: game_name.clone(),
                    pack_name: pack_name_display,
                    status: if cancelled { "cancelled" } else { "error" }.to_string(),
                    percent: 0,
                    stage: "done".to_string(),
                    current_file: None,
                    current_index: 0,
                    total_count: 0,
                    message: if cancelled {
                        "已取消安装，并清理了临时文件与未完成的实例".to_string()
                    } else {
                        format!("安装失败，已回滚清理实例与临时文件：{}", e)
                    },
                },
            );
        }
    }
}

fn index_is_unsupported(index: &RawPackIndex) -> bool {
    index.format_version != 1 || (!index.game.is_empty() && index.game != "minecraft")
}

#[tauri::command]
pub async fn get_modrinth_pack_versions(
    project_id: String,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<ModrinthPackVersion>, String> {
    let pid = project_id.trim();
    if pid.is_empty()
        || !pid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("非法的项目 ID: {}", project_id));
    }
    let client = http_client(25)?;
    let mut url = reqwest::Url::parse(&format!("{}/project/{}/version", api_base(), pid))
        .map_err(|e| format!("构造版本请求 URL 失败: {}", e))?;
    {
        let mut pairs = url.query_pairs_mut();
        if let Some(l) = loader.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty() && s != "all") {
            let arr = serde_json::to_string(&vec![l]).map_err(|e| e.to_string())?;
            pairs.append_pair("loaders", &arr);
        }
        if let Some(gv) = game_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let arr = serde_json::to_string(&vec![gv]).map_err(|e| e.to_string())?;
            pairs.append_pair("game_versions", &arr);
        }
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求整合包版本列表失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取版本列表响应失败: {}", e))?;
    if !status.is_success() {
        return Err(format!("获取整合包版本失败 (HTTP {}): {}", status.as_u16(), text));
    }
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| format!("解析版本列表 JSON 失败: {}", e))?;
    let mut list: Vec<ModrinthPackVersion> = arr
        .iter()
        .filter_map(|v| parse_pack_version_json(v).ok())
        .filter(|v| v.file.is_some())
        .collect();
    list.sort_by(|a, b| {
        published_timestamp_ms(&b.date_published).cmp(&published_timestamp_ms(&a.date_published))
    });
    Ok(list)
}

#[tauri::command]
pub async fn inspect_local_modpack(file_path: String) -> Result<LocalPackSummary, String> {
    let path = PathBuf::from(file_path.trim());
    let fallback = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Modpack".to_string());
    tokio::task::spawn_blocking(move || read_local_index_summary(&path, &fallback))
        .await
        .map_err(|e| format!("检查整合包失败: {}", e))?
}

#[tauri::command]
pub async fn install_modrinth_pack_from_version(
    version_id: String,
    game_name: String,
    loader_version: Option<String>,
    app: AppHandle,
) -> Result<String, String> {
    if version_id.trim().is_empty() {
        return Err("版本 ID 不能为空".to_string());
    }
    let task_id = format!("mp-{}", uuid::Uuid::new_v4().simple());
    let token = CancellationToken::new();
    PACK_CANCELLATIONS
        .lock()
        .map_err(|_| "内部状态锁异常".to_string())?
        .insert(task_id.clone(), token.clone());

    let app_bg = app.clone();
    let tid_bg = task_id.clone();
    tauri::async_runtime::spawn(async move {
        run_pack_install_task(
            app_bg,
            tid_bg,
            game_name,
            PackSource::Online { version_id },
            loader_version,
            token,
        )
        .await;
    });
    Ok(task_id)
}

#[tauri::command]
pub async fn install_local_modpack(
    file_path: String,
    game_name: String,
    loader_version: Option<String>,
    app: AppHandle,
) -> Result<String, String> {
    let path = PathBuf::from(file_path.trim());
    if !path.is_file() {
        return Err("本地整合包文件不存在".to_string());
    }
    let task_id = format!("mp-{}", uuid::Uuid::new_v4().simple());
    let token = CancellationToken::new();
    PACK_CANCELLATIONS
        .lock()
        .map_err(|_| "内部状态锁异常".to_string())?
        .insert(task_id.clone(), token.clone());

    let app_bg = app.clone();
    let tid_bg = task_id.clone();
    tauri::async_runtime::spawn(async move {
        run_pack_install_task(
            app_bg,
            tid_bg,
            game_name,
            PackSource::Local { file_path: path },
            loader_version,
            token,
        )
        .await;
    });
    Ok(task_id)
}

#[tauri::command]
pub fn cancel_modrinth_pack_install(task_id: String) -> Result<String, String> {
    let map = PACK_CANCELLATIONS
        .lock()
        .map_err(|_| "内部状态锁异常".to_string())?;
    if let Some(token) = map.get(&task_id) {
        token.cancel();
        Ok("已发送取消请求".to_string())
    } else {
        Err("未找到对应的整合包安装任务（可能已完成）".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn base_index() -> RawPackIndex {
        let mut deps = BTreeMap::new();
        deps.insert("minecraft".to_string(), "1.20.1".to_string());
        deps.insert("fabric-loader".to_string(), "0.15.11".to_string());
        RawPackIndex {
            format_version: 1,
            game: "minecraft".to_string(),
            version_id: "1.20.1".to_string(),
            name: "Test Pack".to_string(),
            files: vec![
                RawPackFile {
                    path: "mods/sodium.jar".to_string(),
                    downloads: vec![
                        "https://cdn.modrinth.com/data/1/versions/2/sodium.jar".to_string(),
                        "https://mirror.example.com/sodium.jar".to_string(),
                    ],
                    hashes: Some(RawHashes {
                        sha1: Some("a".repeat(40)),
                        sha512: Some("b".repeat(128)),
                    }),
                    env: Some(RawEnv { client: Some("required".to_string()) }),
                    file_size: 1024,
                },
                RawPackFile {
                    path: "mods/server-only.jar".to_string(),
                    downloads: vec!["https://cdn.modrinth.com/server.jar".to_string()],
                    hashes: Some(RawHashes { sha1: Some("c".repeat(40)), sha512: None }),
                    env: Some(RawEnv { client: Some("unsupported".to_string()) }),
                    file_size: 512,
                },
            ],
            dependencies: deps,
        }
    }

    fn build_test_zip(index_json: &str, extra: &[(&str, &[u8])], symlink_entry: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wecraft-mp-zip-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("test.mrpack");
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("modrinth.index.json", opts).unwrap();
        zw.write_all(index_json.as_bytes()).unwrap();
        for (name, content) in extra {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(content).unwrap();
        }
        if symlink_entry {
            zw.add_symlink("overrides/config/evil-link.json", "/etc/passwd", opts).unwrap();
        }
        zw.finish().unwrap();
        zip_path
    }

    #[test]
    fn instance_name_and_suggestion_sanitization() {
        assert!(validate_instance_name("Fabulously Optimized 1.20.1").is_ok());
        assert!(validate_instance_name("").is_err());
        assert!(validate_instance_name("../evil").is_err());
        assert!(validate_instance_name(".hidden").is_err());
        assert!(validate_instance_name("a/b").is_err());
        assert!(validate_instance_name("a\\b").is_err());
        assert!(validate_instance_name("bad:name").is_err());
        assert_eq!(sanitize_suggested_name("../My Pack: 1.0?"), "My Pack 1.0");
    }

    #[test]
    fn loader_mapping_supports_vanilla_fabric_and_rejects_unsupported() {
        let base = base_index();
        let plan = resolve_loader_plan(&base.dependencies, &[], None).unwrap();
        assert_eq!(plan.loader_type, ModLoaderType::Fabric);
        assert_eq!(plan.loader_version.as_deref(), Some("0.15.11"));

        let empty_deps = BTreeMap::new();
        let vanilla = resolve_loader_plan(&empty_deps, &[], None).unwrap();
        assert_eq!(vanilla.loader_type, ModLoaderType::Vanilla);
        assert!(vanilla.loader_version.is_none());

        let tag_fabric = resolve_loader_plan(&empty_deps, &["fabric".to_string()], None).unwrap();
        assert_eq!(tag_fabric.loader_type, ModLoaderType::Fabric);
        assert!(tag_fabric.loader_version.is_none());

        let mut forge_deps = BTreeMap::new();
        forge_deps.insert("forge".to_string(), "47.2.0".to_string());
        assert!(resolve_loader_plan(&forge_deps, &[], None).is_err());
        assert!(resolve_loader_plan(&empty_deps, &["neoforge".to_string()], None).is_err());
        assert!(resolve_loader_plan(&empty_deps, &["quilt".to_string()], None).is_err());
    }

    #[test]
    fn file_planning_enforces_paths_hashes_urls_and_env() {
        let base = base_index();
        let (planned, skipped) = parse_and_plan_index(&base).unwrap();
        assert_eq!(planned.len(), 1);
        assert_eq!(skipped, 1);
        assert_eq!(base.version_id, "1.20.1");

        let mut bad_path = base_index();
        bad_path.files[0].path = "../evil.jar".to_string();
        assert!(parse_and_plan_index(&bad_path).is_err());

        let mut abs_path = base_index();
        abs_path.files[0].path = "/mods/a.jar".to_string();
        assert!(parse_and_plan_index(&abs_path).is_err());

        let mut outside = base_index();
        outside.files[0].path = "versions/1.20.1.json".to_string();
        assert!(parse_and_plan_index(&outside).is_err());

        let mut exe_in_config = base_index();
        exe_in_config.files[0].path = "config/run.bat".to_string();
        assert!(parse_and_plan_index(&exe_in_config).is_err());

        let mut zip_in_mods = base_index();
        zip_in_mods.files[0].path = "mods/fake.zip".to_string();
        assert!(parse_and_plan_index(&zip_in_mods).is_err());

        let mut no_hash = base_index();
        no_hash.files[0].hashes = None;
        assert!(parse_and_plan_index(&no_hash).is_err());

        let mut http_url = base_index();
        http_url.files[0].downloads = vec!["http://cdn.modrinth.com/a.jar".to_string()];
        assert!(parse_and_plan_index(&http_url).is_err());

        let mut local_http = base_index();
        local_http.files[0].downloads = vec!["http://127.0.0.1:8080/a.jar".to_string()];
        assert!(parse_and_plan_index(&local_http).is_ok());
        assert!(is_safe_download_url("http://localhost:8080/a.jar"));
        assert!(!is_safe_download_url("file:///etc/passwd"));
    }

    #[test]
    fn overrides_extraction_blocks_zip_slip_and_symlinks() {
        let dir = std::env::temp_dir().join(format!("wecraft-mp-ov-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();

        let good_json = serde_json::to_string(&base_index()).unwrap();
        let good_zip = build_test_zip(
            &good_json,
            &[
                ("overrides/config/sodium-options.json", b"{\"ok\":true}"),
                ("overrides/options.txt", b"fov:90"),
            ],
            false,
        );
        let ov_dest = dir.join("ov-good");
        let written = extract_overrides_to_dir(&good_zip, &ov_dest).unwrap();
        assert!(written > 0);
        assert!(ov_dest.join("config/sodium-options.json").is_file());
        assert!(ov_dest.join("options.txt").is_file());

        let slip_zip = build_test_zip(
            &good_json,
            &[("overrides/../../escape.txt", b"evil")],
            false,
        );
        assert!(extract_overrides_to_dir(&slip_zip, &dir.join("ov-slip")).is_err());
        assert!(!dir.join("escape.txt").exists());

        let traversal_in_overrides = build_test_zip(
            &good_json,
            &[("overrides/versions/1.20.1/evil.json", b"{}")],
            false,
        );
        assert!(extract_overrides_to_dir(&traversal_in_overrides, &dir.join("ov-ver")).is_err());

        let exe_in_ov = build_test_zip(
            &good_json,
            &[("overrides/config/run.sh", b"echo hi")],
            false,
        );
        assert!(extract_overrides_to_dir(&exe_in_ov, &dir.join("ov-exe")).is_err());

        let sym_zip = build_test_zip(&good_json, &[], true);
        assert!(extract_overrides_to_dir(&sym_zip, &dir.join("ov-sym")).is_err());

        let mut non_zip = dir.join("bad.mrpack");
        fs::write(&non_zip, b"not a zip").unwrap();
        let non_zip_ref = &non_zip;
        assert!(read_index_from_zip(fs::File::open(non_zip_ref).unwrap()).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn staging_copy_applies_overrides_after_files_and_validates() {
        let dir = std::env::temp_dir().join(format!("wecraft-mp-copy-{}", uuid::Uuid::new_v4().simple()));
        let files_dir = dir.join("files");
        let ov_dir = dir.join("overrides");
        let game_dir = dir.join("instance");
        fs::create_dir_all(files_dir.join("mods")).unwrap();
        fs::create_dir_all(ov_dir.join("mods")).unwrap();
        fs::write(files_dir.join("mods/a.jar"), b"jar-bytes").unwrap();
        fs::write(ov_dir.join("mods/a.jar"), b"override-jar").unwrap();
        fs::create_dir_all(ov_dir.join("config")).unwrap();
        fs::write(ov_dir.join("config/cfg.toml"), b"k = 1").unwrap();

        let copied_files = copy_tree_filtered(&files_dir, &game_dir, true).unwrap();
        assert_eq!(copied_files, 1);
        assert_eq!(fs::read(game_dir.join("mods/a.jar")).unwrap(), b"jar-bytes");

        let copied_ov = copy_tree_filtered(&ov_dir, &game_dir, false).unwrap();
        assert_eq!(copied_ov, 2);
        assert_eq!(fs::read(game_dir.join("mods/a.jar")).unwrap(), b"override-jar");
        assert!(game_dir.join("config/cfg.toml").is_file());

        let kubejs_ov = dir.join("kubejs_ov");
        fs::create_dir_all(kubejs_ov.join("kubejs/server_scripts")).unwrap();
        fs::write(kubejs_ov.join("kubejs/server_scripts/test.js"), b"// kubejs script").unwrap();
        assert_eq!(copy_tree_filtered(&kubejs_ov, &game_dir, false).unwrap(), 1);

        let bad_ov = dir.join("bad_ov");
        fs::create_dir_all(bad_ov.join("versions")).unwrap();
        fs::write(bad_ov.join("versions/hijack.json"), b"{}").unwrap();
        assert!(copy_tree_filtered(&bad_ov, &game_dir, false).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mirror_fallback_downloads_to_staging_and_verifies_hash() {
        use sha2::{Digest, Sha512};
        use tokio::io::{AsyncReadExt, AsyncWriteExt as _};

        let payload = b"mirror-fallback-mod-content".to_vec();
        let sha512 = hex::encode(Sha512::digest(&payload));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_payload = payload.clone();
        tokio::spawn(async move {
            loop {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let ok = req.starts_with("GET /mirror.jar");
                    let body: &[u8] = if ok { &server_payload } else { b"missing" };
                    let status_line = if ok { "200 OK" } else { "404 Not Found" };
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status_line,
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                }
            }
        });

        let client = http_client(10).unwrap();
        let info = ModrinthFileInfo {
            url: format!("http://{}/missing.jar", addr),
            filename: "mods/sodium.jar".to_string(),
            primary: true,
            size: payload.len() as u64,
            sha1: None,
            sha512: Some(sha512),
        };
        let tmp = std::env::temp_dir().join(format!("wecraft-mp-mirror-{}", uuid::Uuid::new_v4().simple()));
        let dest1 = tmp.join("one.part");
        let token = CancellationToken::new();
        assert!(download_and_hash_file(&client, &info, &dest1, &token, |_| {}).await.is_err());

        let mut info2 = info.clone();
        info2.url = format!("http://{}/mirror.jar", addr);
        download_and_hash_file(&client, &info2, &tmp.join("two.part"), &token, |_| {}).await.unwrap();
        assert_eq!(fs::read(tmp.join("two.part")).unwrap(), payload);
        assert!(!dest1.exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
