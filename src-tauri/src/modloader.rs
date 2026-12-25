use crate::app_context::AppContext;
use crate::log_info;
use crate::version_profile;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use tauri::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModLoaderType {
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
    OptiFine,
}

impl ModLoaderType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ModLoaderType::Vanilla => "vanilla",
            ModLoaderType::Fabric => "fabric",
            ModLoaderType::Forge => "forge",
            ModLoaderType::NeoForge => "neoforge",
            ModLoaderType::OptiFine => "optifine",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "vanilla" => Some(ModLoaderType::Vanilla),
            "fabric" => Some(ModLoaderType::Fabric),
            "forge" => Some(ModLoaderType::Forge),
            "neoforge" => Some(ModLoaderType::NeoForge),
            "optifine" => Some(ModLoaderType::OptiFine),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub name: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: u64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModLoaderInfo {
    pub version_id: String,
    pub mod_loader_type: ModLoaderType,
    pub minecraft_version: String,
    pub loader_version: Option<String>,
    pub main_class: String,
    pub libraries: Vec<LibraryInfo>,
    pub client_jar_required: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct FabricLoaderListEntry {
    loader: FabricLoaderVersion,
}

#[derive(Debug, Clone, Deserialize)]
struct FabricLoaderVersion {
    version: String,
    #[serde(default)]
    stable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModLoaderVersionList {
    pub mod_loader_type: ModLoaderType,
    pub minecraft_version: String,
    pub versions: Vec<ModLoaderVersionItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModLoaderVersionItem {
    pub version: String,
    pub stable: bool,
    pub url: Option<String>,
    pub sha1: Option<String>,
}

const FABRIC_META_BASE: &str = "https://meta.fabricmc.net/v2";
const FORGE_MAVEN_BASE: &str = "https://maven.minecraftforge.net";
const NEOFORGE_MAVEN_BASE: &str = "https://maven.neoforged.net/releases";

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .user_agent(concat!("WeCraft-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))
}

async fn fetch_text(url: &str, label: &str) -> Result<String, String> {
    let client = http_client()?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("获取{}失败: {}", label, e))?
        .error_for_status()
        .map_err(|e| format!("获取{}返回错误状态: {}", label, e))?;
    response
        .text()
        .await
        .map_err(|e| format!("读取{}响应失败: {}", label, e))
}

pub struct ModLoaderManager {
    pub ctx: AppContext,
    pub fabric_cache: Mutex<HashMap<String, serde_json::Value>>,
    pub forge_cache: Mutex<HashMap<String, Vec<ModLoaderVersionItem>>>,
}

impl ModLoaderManager {
    pub fn new(ctx: AppContext) -> Self {
        Self {
            ctx,
            fabric_cache: Mutex::new(HashMap::new()),
            forge_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_installed_mod_loaders(
        &self,
        version_id: &str,
    ) -> Result<Vec<ModLoaderType>, String> {
        Ok(collect_installed_loaders_in_dir(
            &self.ctx.versions_dir(),
            version_id,
        ))
    }
}

fn collect_installed_loaders_in_dir(versions_dir: &Path, mc_version: &str) -> Vec<ModLoaderType> {
    let mut found: Vec<ModLoaderType> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(versions_dir) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            if let Ok(files) = std::fs::read_dir(&dir) {
                for f in files.flatten() {
                    let name = f.file_name().to_string_lossy().to_string();
                    if !name.starts_with(".wecraft_") || !name.ends_with(".json") {
                        continue;
                    }
                    let Ok(content) = std::fs::read_to_string(f.path()) else {
                        continue;
                    };
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else {
                        continue;
                    };
                    if v["version_id"].as_str() == Some(mc_version)
                        || v["version"].as_str() == Some(mc_version)
                    {
                        if let Some(lt) = v["loader_type"]
                            .as_str()
                            .and_then(ModLoaderType::from_str)
                        {
                            if !found.contains(&lt) {
                                found.push(lt);
                            }
                        }
                    }
                }
            }
        }
    }
    if found.is_empty() {
        if versions_dir.join(mc_version).exists() {
            found.push(ModLoaderType::Vanilla);
        }
        if versions_dir.join(format!("{}-fabric", mc_version)).exists() {
            found.push(ModLoaderType::Fabric);
        }
        if versions_dir.join(format!("{}-forge", mc_version)).exists() {
            found.push(ModLoaderType::Forge);
        }
    }
    found
}

fn parse_fabric_loader_list(text: &str) -> Result<Vec<ModLoaderVersionItem>, String> {
    let entries: Vec<FabricLoaderListEntry> =
        serde_json::from_str(text).map_err(|e| format!("解析 Fabric 版本列表失败: {}", e))?;
    Ok(entries
        .into_iter()
        .map(|e| ModLoaderVersionItem {
            version: e.loader.version,
            stable: e.loader.stable,
            url: None,
            sha1: None,
        })
        .collect())
}

pub(crate) fn normalize_fabric_profile(
    mut profile: serde_json::Value,
    mc_version: &str,
    loader_version: &str,
) -> Result<serde_json::Value, String> {
    if !profile.is_object() {
        return Err("Fabric profile 不是有效 JSON 对象".to_string());
    }
    if profile_main_class_opt(&profile).is_none() {
        return Err("Fabric profile 缺少 mainClass".to_string());
    }
    let raw_id = profile["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("fabric-loader-{}-{}", loader_version, mc_version));
    let safe_id: String = raw_id
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    profile["id"] = serde_json::json!(safe_id);
    profile["inheritsFrom"] = serde_json::json!(mc_version);
    Ok(profile)
}

fn profile_main_class_opt(profile: &serde_json::Value) -> Option<String> {
    version_profile::profile_main_class(profile)
}

pub(crate) fn fabric_library_infos(profile: &serde_json::Value) -> Vec<LibraryInfo> {
    let mut result = Vec::new();
    let Some(libs) = profile["libraries"].as_array() else {
        return result;
    };
    for lib_json in libs {
        let Ok(library) = serde_json::from_value::<crate::download::models::Library>(lib_json.clone())
        else {
            continue;
        };
        if !crate::download::utils::rules_allow(&library.rules) {
            continue;
        }
        let Some(path) = version_profile::maven_path_from_name(&library.name) else {
            continue;
        };
        let url = version_profile::library_maven_url(lib_json);
        if url.is_empty() {
            continue;
        }
        result.push(LibraryInfo {
            name: library.name,
            url,
            sha1: lib_json["sha1"].as_str().map(String::from),
            size: lib_json["size"].as_u64().unwrap_or(0),
            path,
        });
    }
    result
}

#[tauri::command]
pub async fn get_fabric_versions(mc_version: String) -> Result<ModLoaderVersionList, String> {
    log_info!("获取 Fabric 版本列表 for MC {}", mc_version);
    let url = format!("{}/versions/loader/{}", FABRIC_META_BASE, mc_version);
    let text = fetch_text(&url, "Fabric 版本列表").await?;
    let items = parse_fabric_loader_list(&text)?;
    log_info!("获取到 {} 个 Fabric 版本", items.len());
    Ok(ModLoaderVersionList {
        mod_loader_type: ModLoaderType::Fabric,
        minecraft_version: mc_version,
        versions: items,
    })
}

#[tauri::command]
pub async fn get_fabric_version_detail(
    mc_version: String,
    loader_version: String,
) -> Result<serde_json::Value, String> {
    log_info!("获取 Fabric profile: MC {} + Loader {}", mc_version, loader_version);
    fetch_fabric_profile(&mc_version, &loader_version).await
}

pub(crate) async fn fetch_fabric_profile(
    mc_version: &str,
    loader_version: &str,
) -> Result<serde_json::Value, String> {
    let url = format!(
        "{}/versions/loader/{}/{}/profile/json",
        FABRIC_META_BASE, mc_version, loader_version
    );
    let text = fetch_text(&url, "Fabric profile").await?;
    let profile: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 Fabric profile 失败: {}", e))?;
    normalize_fabric_profile(profile, mc_version, loader_version)
}

#[tauri::command]
pub async fn build_fabric_launch_config(
    mc_version: String,
    loader_version: String,
    _game_dir: String,
    _assets_dir: String,
    _username: String,
    _uuid: String,
    _java_path: String,
    _memory_mb: u32,
) -> Result<ModLoaderInfo, String> {
    log_info!("构建 Fabric 启动配置: MC {} + Loader {}", mc_version, loader_version);
    let profile = fetch_fabric_profile(&mc_version, &loader_version).await?;
    let main_class = profile_main_class_opt(&profile).ok_or("Fabric profile 缺少 mainClass")?;
    let version_id = profile["id"].as_str().unwrap_or("").to_string();
    let libraries = fabric_library_infos(&profile);

    Ok(ModLoaderInfo {
        version_id,
        mod_loader_type: ModLoaderType::Fabric,
        minecraft_version: mc_version,
        loader_version: Some(loader_version),
        main_class,
        libraries,
        client_jar_required: true,
    })
}

fn parse_forge_versions_xml(xml: &str, mc_version: &str) -> Vec<ModLoaderVersionItem> {
    let Ok(re) = regex::Regex::new(r"<version>\s*([^<]+?)\s*</version>") else {
        return Vec::new();
    };
    let mc_prefix = format!("{}-", mc_version);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for cap in re.captures_iter(xml) {
        let full = cap[1].trim().to_string();
        if !full.starts_with(&mc_prefix) || !seen.insert(full.clone()) {
            continue;
        }
        let forge_ver = full[mc_prefix.len()..].to_string();
        let url = format!(
            "{}/net/minecraftforge/forge/{}/forge-{}-universal.jar",
            FORGE_MAVEN_BASE, full, full
        );
        out.push(ModLoaderVersionItem {
            version: forge_ver,
            stable: true,
            url: Some(url),
            sha1: None,
        });
    }
    out
}

#[tauri::command]
pub async fn get_forge_versions(mc_version: String) -> Result<ModLoaderVersionList, String> {
    log_info!("获取 Forge 版本列表 for MC {}", mc_version);
    let url = format!(
        "{}/net/minecraftforge/forge/maven-metadata.xml",
        FORGE_MAVEN_BASE
    );
    let xml = fetch_text(&url, "Forge 版本元数据").await?;
    let versions = parse_forge_versions_xml(&xml, &mc_version);
    log_info!("获取到 {} 个 Forge 版本", versions.len());
    Ok(ModLoaderVersionList {
        mod_loader_type: ModLoaderType::Forge,
        minecraft_version: mc_version,
        versions,
    })
}

#[tauri::command]
pub async fn build_forge_launch_config(
    mc_version: String,
    forge_version: String,
    _game_dir: String,
    _assets_dir: String,
    _username: String,
    _uuid: String,
    _java_path: String,
    _memory_mb: u32,
) -> Result<ModLoaderInfo, String> {
    let _ = (mc_version, forge_version);
    Err("Forge 需要运行官方安装器生成完整版本 JSON 与补丁库，当前尚未支持自动安装 Forge".to_string())
}

#[tauri::command]
pub fn get_installed_mod_loaders(
    version_id: String,
    mod_loader_manager: State<'_, ModLoaderManager>,
) -> Result<Vec<ModLoaderType>, String> {
    mod_loader_manager.get_installed_mod_loaders(&version_id)
}

fn neoforge_version_matches_mc(mc_version: &str, neo_version: &str) -> bool {
    if neo_version.starts_with(&format!("{}-", mc_version)) {
        return true;
    }
    let parts: Vec<&str> = mc_version.split('.').collect();
    let prefix = if parts.first() == Some(&"1") {
        match (parts.get(1).and_then(|s| s.parse::<u32>().ok()), parts.get(2).and_then(|s| s.parse::<u32>().ok())) {
            (Some(20), Some(1)) => "47.1.".to_string(),
            (Some(minor), patch) if minor >= 20 => {
                format!("{}.{}.", minor, patch.unwrap_or(0))
            }
            _ => return false,
        }
    } else if mc_version.starts_with("26.") {
        format!("{}.", mc_version)
    } else {
        return false;
    };
    neo_version.starts_with(&prefix)
}

fn parse_neoforge_versions_xml(xml: &str, mc_version: &str) -> Vec<ModLoaderVersionItem> {
    let Ok(re) = regex::Regex::new(r"<version>\s*([^<]+?)\s*</version>") else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for cap in re.captures_iter(xml) {
        let v = cap[1].trim().to_string();
        if !neoforge_version_matches_mc(mc_version, &v) || !seen.insert(v.clone()) {
            continue;
        }
        let url = format!(
            "{}/net/neoforged/neoforge/{}/neoforge-{}-universal.jar",
            NEOFORGE_MAVEN_BASE, v, v
        );
        let stable = !v.contains("beta") && !v.contains("alpha");
        out.push(ModLoaderVersionItem {
            version: v,
            stable,
            url: Some(url),
            sha1: None,
        });
    }
    out
}

#[tauri::command]
pub async fn get_neoforge_versions(mc_version: String) -> Result<ModLoaderVersionList, String> {
    log_info!("获取 NeoForge 版本列表 for MC {}", mc_version);
    let url = format!(
        "{}/net/neoforged/neoforge/maven-metadata.xml",
        NEOFORGE_MAVEN_BASE
    );
    let xml = fetch_text(&url, "NeoForge 版本元数据").await?;
    let versions = parse_neoforge_versions_xml(&xml, &mc_version);
    log_info!("获取到 {} 个 NeoForge 版本", versions.len());
    Ok(ModLoaderVersionList {
        mod_loader_type: ModLoaderType::NeoForge,
        minecraft_version: mc_version,
        versions,
    })
}

fn parse_optifine_entries(text: &str, mc_version: &str) -> Result<Vec<ModLoaderVersionItem>, String> {
    #[derive(Deserialize)]
    struct OptiFineEntry {
        #[serde(rename = "patch", default)]
        patch: String,
        #[serde(rename = "type", default)]
        vtype: String,
        #[serde(rename = "downloadUrl", default)]
        download_url: String,
    }

    let entries: Vec<OptiFineEntry> =
        serde_json::from_str(text).map_err(|e| format!("解析 OptiFine 元数据失败: {}", e))?;
    Ok(entries
        .into_iter()
        .filter_map(|e| {
            let version = match (e.vtype.trim().is_empty(), e.patch.trim().is_empty()) {
                (true, true) => return None,
                (true, false) => e.patch.trim().to_string(),
                (false, true) => e.vtype.trim().to_string(),
                (false, false) => format!("{}_{}", e.vtype.trim(), e.patch.trim()),
            };
            let stable = !e.patch.trim().starts_with("pre") && !e.vtype.contains("preview");
            let url = if e.download_url.trim().is_empty() {
                format!(
                    "https://bmclapi2.bangbang93.com/optifine/{}/{}",
                    mc_version, version
                )
            } else {
                e.download_url
            };
            Some(ModLoaderVersionItem {
                version,
                stable,
                url: Some(url),
                sha1: None,
            })
        })
        .collect())
}

#[tauri::command]
pub async fn get_optifine_versions(mc_version: String) -> Result<ModLoaderVersionList, String> {
    log_info!("获取 OptiFine 版本列表 for MC {}", mc_version);
    let url = format!("https://bmclapi2.bangbang93.com/optifine/{}", mc_version);
    let text = fetch_text(&url, "OptiFine 版本列表").await?;
    let versions = parse_optifine_entries(&text, &mc_version)?;
    log_info!("获取到 {} 个 OptiFine 版本", versions.len());
    Ok(ModLoaderVersionList {
        mod_loader_type: ModLoaderType::OptiFine,
        minecraft_version: mc_version,
        versions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabric_list_parses_nested_loader_schema() {
        let sample = r#"[
            {"loader":{"separator":".","build":1,"maven":"net.fabricmc:fabric-loader:0.20.1","version":"0.20.1","stable":true},"intermediary":{"version":"1.20.1","stable":true}},
            {"loader":{"version":"0.16.9","stable":false}}
        ]"#;
        let items = parse_fabric_loader_list(sample).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].version, "0.20.1");
        assert!(items[0].stable);
        assert!(!items[1].stable);
    }

    #[test]
    fn fabric_profile_normalizes_id_and_inherits_from() {
        let p = serde_json::json!({ "id": "fabric-loader-0.16.9-1.20.1", "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient", "libraries": [] });
        let norm = normalize_fabric_profile(p, "1.20.1", "0.16.9").unwrap();
        assert_eq!(norm["inheritsFrom"], "1.20.1");
        assert_eq!(norm["id"], "fabric-loader-0.16.9-1.20.1");

        let bad = serde_json::json!({ "id": "x", "libraries": [] });
        assert!(normalize_fabric_profile(bad, "1.20.1", "0.16.9").is_err());
    }

    #[test]
    fn fabric_library_infos_use_real_maven_urls() {
        let profile = serde_json::json!({
            "libraries": [
                { "name": "net.fabricmc:fabric-loader:0.16.9", "url": "https://maven.fabricmc.net/", "sha1": "abc", "size": 123 },
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" }
            ]
        });
        let libs = fabric_library_infos(&profile);
        assert_eq!(libs.len(), 2);
        assert_eq!(
            libs[0].url,
            "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
        );
        assert_eq!(libs[0].path, "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar");
        assert_eq!(libs[0].sha1.as_deref(), Some("abc"));
    }

    #[test]
    fn forge_versions_filter_mc_and_build_official_urls() {
        let xml = r#"<?xml version="1.0"?><metadata><versioning><versions>
            <version>1.21-51.0.33</version>
            <version>1.20.1-47.3.0</version>
            <version>1.20.1-47.2.0</version>
        </versions></versioning></metadata>"#;
        let items = parse_forge_versions_xml(xml, "1.20.1");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].version, "47.3.0");
        assert_eq!(
            items[0].url.as_deref(),
            Some("https://maven.minecraftforge.net/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-universal.jar")
        );
    }

    #[test]
    fn neoforge_matching_handles_modern_version_scheme() {
        assert!(neoforge_version_matches_mc("1.21.1", "21.1.77"));
        assert!(!neoforge_version_matches_mc("1.21.1", "21.2.0"));
        assert!(neoforge_version_matches_mc("1.21", "21.0.1"));
        assert!(neoforge_version_matches_mc("1.20.4", "20.4.100"));
        assert!(neoforge_version_matches_mc("1.20.1", "47.1.106"));
        assert!(!neoforge_version_matches_mc("1.20.1", "21.1.77"));
        assert!(neoforge_version_matches_mc("1.20.1", "1.20.1-47.1.0"));
        assert!(neoforge_version_matches_mc("26.1", "26.1.0.1"));
    }

    #[test]
    fn optifine_entries_parse_real_bmclapi_fields() {
        let sample = r#"[
            {"mcversion":"1.20.1","patch":"I5","type":"HD_U","filename":"OptiFine_1.20.1_HD_U_I5.jar"},
            {"mcversion":"1.20.1","patch":"pre4","type":"HD_U_I5","filename":"preview_OptiFine_1.20.1_HD_U_I5_pre4.jar"}
        ]"#;
        let items = parse_optifine_entries(sample, "1.20.1").unwrap();
        assert_eq!(items[0].version, "HD_U_I5");
        assert!(items[0].stable);
        assert!(!items[1].stable);
        assert!(items[0].url.is_some());
    }

    #[test]
    fn installed_loaders_scans_wecraft_records() {
        let base = std::env::temp_dir().join(format!("wecraft-ml-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("my-game");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(".wecraft_my-game.json"),
            r#"{"name":"my-game","version_id":"1.20.1","loader_type":"Fabric"}"#,
        )
        .unwrap();
        assert_eq!(collect_installed_loaders_in_dir(&base, "1.20.1"), vec![ModLoaderType::Fabric]);
        assert!(collect_installed_loaders_in_dir(&base, "1.21.1").is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
