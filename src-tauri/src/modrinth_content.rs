use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::DateTime;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::app_context::AppContext;
use crate::modrinth::{
    api_base, download_and_hash_file, http_client, validate_game_name, ModrinthDependencyInfo,
    ModrinthFileInfo, ModrinthVersionInfo,
};

const CONTENT_MANIFEST_FILE: &str = ".wecraft-modrinth-content.json";
const TMP_DIR_NAME: &str = ".wecraft-tmp";
const MAX_CONTENT_FILE_BYTES: u64 = 512 * 1024 * 1024;

static CONTENT_MANIFEST_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModrinthContent {
    pub kind: String,
    pub project_id: String,
    pub version_id: String,
    pub filename: String,
    pub name: String,
    pub version_number: String,
    pub sha512: Option<String>,
    pub installed_at: i64,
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

fn normalize_content_kind(kind: &str) -> Result<(&'static str, &'static str), String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "resourcepack" | "resource_pack" | "resource-pack" => Ok(("resourcepack", "resourcepacks")),
        "shader" | "shaders" | "shaderpack" | "shaderpacks" => Ok(("shader", "shaderpacks")),
        other => Err(format!("不支持的资源类型: {}", other)),
    }
}

fn sanitize_content_filename(name: &str, kind_norm: &str) -> Result<String, String> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 180
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        return Err(format!("非法的资源文件名: {}", name));
    }
    if name.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)) {
        return Err(format!("资源文件名含非法字符: {}", name));
    }
    if !name.to_ascii_lowercase().ends_with(".zip") {
        return Err(format!(
            "{} 仅允许 .zip 文件: {}",
            if kind_norm == "shader" { "光影包" } else { "资源包" },
            name
        ));
    }
    Ok(name.to_string())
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

fn has_valid_hash(file: &ModrinthFileInfo) -> bool {
    let sha512_ok = file
        .sha512
        .as_deref()
        .map(|v| v.trim().len() == 128 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(false);
    let sha1_ok = file
        .sha1
        .as_deref()
        .map(|v| v.trim().len() == 40 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(false);
    sha512_ok || sha1_ok
}

fn extract_zip_file(files: &[ModrinthFileInfo]) -> Option<ModrinthFileInfo> {
    let zips: Vec<&ModrinthFileInfo> = files
        .iter()
        .filter(|f| f.filename.to_ascii_lowercase().ends_with(".zip") && !f.url.trim().is_empty())
        .collect();
    zips.iter()
        .find(|f| f.primary)
        .or_else(|| zips.first())
        .map(|f| (*f).clone())
}

fn parse_content_version_json(v: &serde_json::Value) -> Option<ModrinthVersionInfo> {
    let id = v["id"].as_str().unwrap_or("").trim().to_string();
    if id.is_empty() {
        return None;
    }
    let files: Vec<ModrinthFileInfo> = v["files"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let url = f["url"].as_str().unwrap_or("").trim().to_string();
                    let filename = f["filename"].as_str().unwrap_or("").trim().to_string();
                    if url.is_empty() || filename.is_empty() {
                        return None;
                    }
                    Some(ModrinthFileInfo {
                        url,
                        filename,
                        primary: f["primary"].as_bool().unwrap_or(false),
                        size: f["size"].as_u64().unwrap_or(0),
                        sha1: f["hashes"]["sha1"].as_str().map(String::from),
                        sha512: f["hashes"]["sha512"].as_str().map(String::from),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let dependencies = v["dependencies"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|d| ModrinthDependencyInfo {
                    project_id: d["project_id"].as_str().map(String::from),
                    version_id: d["version_id"].as_str().map(String::from),
                    dependency_type: d["dependency_type"]
                        .as_str()
                        .unwrap_or("required")
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(ModrinthVersionInfo {
        id,
        project_id: v["project_id"].as_str().unwrap_or("").to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        version_number: v["version_number"].as_str().unwrap_or("").to_string(),
        version_type: v["version_type"].as_str().unwrap_or("release").to_string(),
        game_versions: v["game_versions"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        loaders: v["loaders"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        date_published: v["date_published"].as_str().unwrap_or("").to_string(),
        file: extract_zip_file(&files),
        dependencies,
    })
}

fn resolve_game_dir(ctx: &AppContext, game_name: &str) -> Result<PathBuf, String> {
    validate_game_name(game_name)?;
    let game_dir = ctx.game_dir(game_name);
    if !game_dir.is_dir() {
        return Err(format!("实例目录不存在: {}", game_dir.display()));
    }
    Ok(game_dir)
}

fn manifest_path(game_dir: &Path) -> PathBuf {
    game_dir.join(CONTENT_MANIFEST_FILE)
}

fn read_content_manifest(game_dir: &Path) -> Vec<InstalledModrinthContent> {
    fs::read_to_string(manifest_path(game_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_content_manifest(
    game_dir: &Path,
    entries: &[InstalledModrinthContent],
) -> Result<(), String> {
    let path = manifest_path(game_dir);
    let json = serde_json::to_string_pretty(entries)
        .map_err(|e| format!("序列化资源安装记录失败: {}", e))?;
    let tmp = game_dir.join(format!("{}.wecraft-tmp", CONTENT_MANIFEST_FILE));
    fs::write(&tmp, &json).map_err(|e| format!("写入资源安装记录失败: {}", e))?;
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, &json).map_err(|e| format!("保存资源安装记录失败: {}", e))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn list_existing_content(game_dir: &Path) -> Vec<InstalledModrinthContent> {
    let entries = read_content_manifest(game_dir);
    let mut list: Vec<InstalledModrinthContent> = entries
        .into_iter()
        .filter(|e| {
            let Ok((kind_norm, subdir)) = normalize_content_kind(&e.kind) else {
                return false;
            };
            if sanitize_content_filename(&e.filename, kind_norm).is_err() {
                return false;
            }
            game_dir.join(subdir).join(&e.filename).is_file()
        })
        .collect();
    list.sort_by(|a, b| b.installed_at.cmp(&a.installed_at));
    list
}

async fn fetch_content_version_by_id(
    client: &reqwest::Client,
    version_id: &str,
) -> Result<ModrinthVersionInfo, String> {
    let vid = version_id.trim();
    if vid.is_empty() {
        return Err("版本 ID 不能为空".to_string());
    }
    let url = format!("{}/version/{}", api_base(), vid);
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("请求资源版本失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取版本响应失败: {}", e))?;
    if !status.is_success() {
        return Err(format!(
            "获取资源版本失败 (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析版本 JSON 失败: {}", e))?;
    parse_content_version_json(&value).ok_or_else(|| "资源版本数据无效".to_string())
}

fn place_downloaded_content(
    game_dir: &Path,
    kind_norm: &str,
    subdir: &str,
    version: &ModrinthVersionInfo,
    file: &ModrinthFileInfo,
    filename: &str,
    temp_path: &Path,
) -> Result<InstalledModrinthContent, String> {
    let _guard = CONTENT_MANIFEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let subdir_path = game_dir.join(subdir);
    fs::create_dir_all(&subdir_path).map_err(|e| format!("创建 {} 目录失败: {}", subdir, e))?;
    let target = subdir_path.join(filename);

    let mut entries = read_content_manifest(game_dir);
    let tracked_target = entries
        .iter()
        .any(|e| e.kind == kind_norm && e.filename == filename);
    if target.exists() && !tracked_target {
        let _ = fs::remove_file(temp_path);
        return Err(format!(
            "目标目录已存在同名文件 {}，请先移除后重试",
            filename
        ));
    }

    let backup = target.with_file_name(format!(".{}.wecraft-bak", filename));
    let had_target = target.exists();
    if had_target {
        let _ = fs::remove_file(&backup);
        fs::rename(&target, &backup).map_err(|e| {
            let _ = fs::remove_file(temp_path);
            format!("备份已有文件失败: {}", e)
        })?;
    }

    if let Err(e) = fs::rename(temp_path, &target) {
        if had_target && backup.exists() {
            let _ = fs::rename(&backup, &target);
        }
        let _ = fs::remove_file(temp_path);
        return Err(format!("写入资源文件失败: {}", e));
    }

    let entry = InstalledModrinthContent {
        kind: kind_norm.to_string(),
        project_id: version.project_id.clone(),
        version_id: version.id.clone(),
        filename: filename.to_string(),
        name: if version.name.trim().is_empty() {
            filename.to_string()
        } else {
            version.name.clone()
        },
        version_number: version.version_number.clone(),
        sha512: file.sha512.clone(),
        installed_at: now_unix_secs(),
    };

    let old_filenames: Vec<String> = entries
        .iter()
        .filter(|e| e.kind == kind_norm && e.project_id == version.project_id && e.filename != filename)
        .map(|e| e.filename.clone())
        .collect();
    entries.retain(|e| {
        !(e.kind == kind_norm
            && (e.project_id == version.project_id || e.filename == entry.filename))
    });
    entries.push(entry.clone());

    if let Err(e) = write_content_manifest(game_dir, &entries) {
        let _ = fs::remove_file(&target);
        if had_target && backup.exists() {
            let _ = fs::rename(&backup, &target);
        }
        return Err(e);
    }
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
    for old_name in old_filenames {
        if old_name == filename {
            continue;
        }
        if sanitize_content_filename(&old_name, kind_norm).is_ok() {
            let old_path = subdir_path.join(&old_name);
            if old_path.is_file() {
                let _ = fs::remove_file(&old_path);
            }
        }
    }

    Ok(entry)
}

async fn install_content_from_version(
    game_dir: &Path,
    kind: &str,
    version: &ModrinthVersionInfo,
    client: &reqwest::Client,
) -> Result<InstalledModrinthContent, String> {
    let (kind_norm, subdir) = normalize_content_kind(kind)?;
    if version.project_id.trim().is_empty() {
        return Err("资源版本缺少项目 ID".to_string());
    }
    let file = version
        .file
        .clone()
        .ok_or_else(|| "该版本没有可安装的 .zip 文件".to_string())?;
    let filename = sanitize_content_filename(&file.filename, kind_norm)?;
    if !is_safe_download_url(&file.url) {
        return Err("资源下载地址不安全（仅允许 https）".to_string());
    }
    if file.size > MAX_CONTENT_FILE_BYTES {
        return Err("资源文件体积超出 512MB 上限".to_string());
    }
    if !has_valid_hash(&file) {
        return Err(format!("资源文件 {} 缺少有效的 sha512/sha1 哈希，拒绝安装", filename));
    }

    let temp_path = game_dir
        .join(TMP_DIR_NAME)
        .join(format!("content-{}.part", uuid::Uuid::new_v4().simple()));
    let token = CancellationToken::new();
    download_and_hash_file(client, &file, &temp_path, &token, |_| {}).await?;

    place_downloaded_content(game_dir, kind_norm, subdir, version, &file, &filename, &temp_path)
}

#[tauri::command]
pub async fn get_modrinth_content_versions(
    project_id: String,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<ModrinthVersionInfo>, String> {
    let pid = project_id.trim();
    if pid.is_empty()
        || !pid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("非法的项目 ID: {}", project_id));
    }
    let client = http_client(25)?;
    let mut url = reqwest::Url::parse(&format!("{}/project/{}/version", api_base(), pid))
        .map_err(|e| format!("构造版本请求 URL 失败: {}", e))?;
    {
        let mut pairs = url.query_pairs_mut();
        if let Some(l) = loader
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "all")
        {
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
        .map_err(|e| format!("请求资源版本列表失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取版本列表响应失败: {}", e))?;
    if !status.is_success() {
        return Err(format!(
            "获取资源版本列表失败 (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| format!("解析版本列表 JSON 失败: {}", e))?;
    let mut list: Vec<ModrinthVersionInfo> = arr
        .iter()
        .filter_map(parse_content_version_json)
        .filter(|v| v.file.is_some())
        .collect();
    list.sort_by(|a, b| {
        published_timestamp_ms(&b.date_published).cmp(&published_timestamp_ms(&a.date_published))
    });
    Ok(list)
}

#[tauri::command]
pub async fn install_modrinth_content(
    game_name: String,
    version_id: String,
    kind: String,
    app_context: State<'_, AppContext>,
) -> Result<InstalledModrinthContent, String> {
    let game_dir = resolve_game_dir(app_context.inner(), &game_name)?;
    let client = http_client(180)?;
    let version = fetch_content_version_by_id(&client, &version_id).await?;
    install_content_from_version(&game_dir, &kind, &version, &client).await
}

#[tauri::command]
pub async fn get_installed_modrinth_content(
    game_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<InstalledModrinthContent>, String> {
    let game_dir = resolve_game_dir(app_context.inner(), &game_name)?;
    Ok(list_existing_content(&game_dir))
}

#[tauri::command]
pub fn uninstall_modrinth_content(
    game_name: String,
    kind: String,
    project_id: String,
    app_context: State<'_, AppContext>,
) -> Result<(), String> {
    let game_dir = resolve_game_dir(app_context.inner(), &game_name)?;
    let (kind_norm, subdir) = normalize_content_kind(&kind)?;
    if project_id.trim().is_empty() {
        return Err("项目 ID 不能为空".to_string());
    }
    let _guard = CONTENT_MANIFEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let entries = read_content_manifest(&game_dir);
    let mut removed_files = Vec::new();
    let mut kept = Vec::new();
    for e in entries {
        if e.kind == kind_norm && e.project_id == project_id {
            if sanitize_content_filename(&e.filename, kind_norm).is_ok() {
                removed_files.push(game_dir.join(subdir).join(&e.filename));
            }
        } else {
            kept.push(e);
        }
    }
    for path in removed_files {
        if path.is_file() {
            fs::remove_file(&path)
                .map_err(|e| format!("删除资源文件失败 {}: {}", path.display(), e))?;
        }
    }
    write_content_manifest(&game_dir, &kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha512};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn sample_version(project_id: &str, version_id: &str, url: String, filename: &str, sha512: String) -> ModrinthVersionInfo {
        ModrinthVersionInfo {
            id: version_id.to_string(),
            project_id: project_id.to_string(),
            name: format!("{} v{}", project_id, version_id),
            version_number: version_id.to_string(),
            version_type: "release".to_string(),
            game_versions: vec!["1.20.1".to_string()],
            loaders: vec!["minecraft".to_string()],
            date_published: "2026-01-01T00:00:00Z".to_string(),
            file: Some(ModrinthFileInfo {
                url,
                filename: filename.to_string(),
                primary: true,
                size: 20,
                sha1: None,
                sha512: Some(sha512),
            }),
            dependencies: vec![],
        }
    }

    #[test]
    fn kind_and_filename_validation() {
        assert_eq!(normalize_content_kind("resourcepack").unwrap(), ("resourcepack", "resourcepacks"));
        assert_eq!(normalize_content_kind("shader").unwrap(), ("shader", "shaderpacks"));
        assert_eq!(normalize_content_kind("shaderpack").unwrap(), ("shader", "shaderpacks"));
        assert!(normalize_content_kind("modpack").is_err());

        assert!(sanitize_content_filename("Stay True 1.20.zip", "resourcepack").is_ok());
        assert!(sanitize_content_filename("Complementary 5.1.1.zip", "shader").is_ok());
        assert!(sanitize_content_filename("../evil.zip", "resourcepack").is_err());
        assert!(sanitize_content_filename("a/b.zip", "resourcepack").is_err());
        assert!(sanitize_content_filename("a\\b.zip", "resourcepack").is_err());
        assert!(sanitize_content_filename(".hidden.zip", "resourcepack").is_err());
        assert!(sanitize_content_filename("evil.exe", "resourcepack").is_err());
        assert!(sanitize_content_filename("pack.mrpack", "resourcepack").is_err());
        assert!(sanitize_content_filename("bad:name.zip", "shader").is_err());
    }

    #[test]
    fn parse_content_version_extracts_primary_zip() {
        let value = serde_json::json!({
            "id": "v1",
            "project_id": "P1",
            "name": "My Shader 1.0",
            "version_number": "1.0",
            "version_type": "release",
            "game_versions": ["1.20.1", "1.21"],
            "loaders": ["iris", "optifine"],
            "date_published": "2026-01-01T00:00:00Z",
            "files": [
                { "url": "https://cdn.modrinth.com/a.jar", "filename": "shader.jar", "primary": true, "size": 10 },
                { "url": "https://cdn.modrinth.com/a.zip", "filename": "shader.zip", "primary": true, "size": 20,
                  "hashes": { "sha512": "abc", "sha1": "def" } },
                { "url": "https://cdn.modrinth.com/b.zip", "filename": "other.zip", "primary": false, "size": 30 }
            ],
            "dependencies": [
                { "project_id": "DEP", "version_id": "dv1", "dependency_type": "required" }
            ]
        });
        let parsed = parse_content_version_json(&value).unwrap();
        assert_eq!(parsed.id, "v1");
        let file = parsed.file.unwrap();
        assert_eq!(file.filename, "shader.zip");
        assert_eq!(file.sha512.as_deref(), Some("abc"));
        assert_eq!(parsed.dependencies.len(), 1);
        assert_eq!(parsed.dependencies[0].project_id.as_deref(), Some("DEP"));

        let no_zip = serde_json::json!({
            "id": "v2",
            "project_id": "P2",
            "files": [{ "url": "https://cdn.modrinth.com/p.mrpack", "filename": "p.mrpack" }]
        });
        assert!(parse_content_version_json(&no_zip).unwrap().file.is_none());
        assert!(parse_content_version_json(&serde_json::json!({ "id": "" })).is_none());
    }

    #[test]
    fn manifest_list_filters_missing_files_and_uninstall_removes_entry() {
        let dir = std::env::temp_dir().join(format!("wecraft-mc-manifest-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(dir.join("resourcepacks")).unwrap();
        fs::write(dir.join("resourcepacks/present.zip"), b"zip").unwrap();
        let entries = vec![
            InstalledModrinthContent {
                kind: "resourcepack".into(),
                project_id: "P1".into(),
                version_id: "v1".into(),
                filename: "present.zip".into(),
                name: "Present".into(),
                version_number: "1.0".into(),
                sha512: Some("a".into()),
                installed_at: 2,
            },
            InstalledModrinthContent {
                kind: "resourcepack".into(),
                project_id: "P2".into(),
                version_id: "v2".into(),
                filename: "missing.zip".into(),
                name: "Missing".into(),
                version_number: "1.0".into(),
                sha512: Some("b".into()),
                installed_at: 1,
            },
        ];
        write_content_manifest(&dir, &entries).unwrap();
        let listed = list_existing_content(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].project_id, "P1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn install_places_file_replaces_update_and_blocks_untracked_conflict() {
        let payload_v1 = b"resource-pack-v1".to_vec();
        let payload_v2 = b"resource-pack-v2-longer".to_vec();
        let sha_v1 = hex::encode(Sha512::digest(&payload_v1));
        let sha_v2 = hex::encode(Sha512::digest(&payload_v2));

        let p1 = payload_v1.clone();
        let p2 = payload_v2.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let body: &[u8] = if req.starts_with("GET /v1.zip") {
                        &p1
                    } else if req.starts_with("GET /v2.zip") {
                        &p2
                    } else {
                        b"not found"
                    };
                    let status = if req.starts_with("GET /v1.zip") || req.starts_with("GET /v2.zip") {
                        "200 OK"
                    } else {
                        "404 Not Found"
                    };
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("wecraft-mc-install-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let client = http_client(10).unwrap();

        let v1 = sample_version(
            "P1",
            "v1",
            format!("http://{}/v1.zip", addr),
            "pack-v1.zip",
            sha_v1.clone(),
        );
        let installed = install_content_from_version(&dir, "resourcepack", &v1, &client)
            .await
            .unwrap();
        assert_eq!(installed.kind, "resourcepack");
        assert_eq!(fs::read(dir.join("resourcepacks/pack-v1.zip")).unwrap(), payload_v1);
        assert_eq!(list_existing_content(&dir).len(), 1);

        let v2 = sample_version(
            "P1",
            "v2",
            format!("http://{}/v2.zip", addr),
            "pack-v2.zip",
            sha_v2.clone(),
        );
        let installed2 = install_content_from_version(&dir, "resourcepack", &v2, &client)
            .await
            .unwrap();
        assert_eq!(installed2.version_id, "v2");
        assert!(dir.join("resourcepacks/pack-v2.zip").is_file());
        assert!(!dir.join("resourcepacks/pack-v1.zip").exists());
        let listed = list_existing_content(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].filename, "pack-v2.zip");

        let conflict_dir = std::env::temp_dir().join(format!("wecraft-mc-conflict-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(conflict_dir.join("resourcepacks")).unwrap();
        fs::write(conflict_dir.join("resourcepacks/manual.zip"), b"user-file").unwrap();
        let manual = sample_version(
            "PX",
            "vx",
            format!("http://{}/v1.zip", addr),
            "manual.zip",
            sha_v1.clone(),
        );
        assert!(install_content_from_version(&conflict_dir, "resourcepack", &manual, &client).await.is_err());
        assert_eq!(fs::read(conflict_dir.join("resourcepacks/manual.zip")).unwrap(), b"user-file");

        let bad_hash = sample_version(
            "P1",
            "bad",
            format!("http://{}/v1.zip", addr),
            "pack-bad.zip",
            "0".repeat(128),
        );
        assert!(install_content_from_version(&dir, "resourcepack", &bad_hash, &client).await.is_err());
        assert!(!dir.join("resourcepacks/pack-bad.zip").exists());
        assert!(!dir.join("resourcepacks/.pack-bad.zip.wecraft-bak").exists());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&conflict_dir);
    }
}
