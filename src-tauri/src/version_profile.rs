use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::app_context::AppContext;
use crate::download::models::{FileDownload, Library, Rule, VersionJsonManifest};
use crate::download::utils::{get_native_classifier, rules_allow};
use crate::download::version::{asset_index_layout, asset_store_path};

const DEFAULT_MAVEN_CENTRAL: &str = "https://repo.maven.apache.org/maven2/";
const DEFAULT_FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";
const RESOURCE_BASE: &str = "https://resources.download.minecraft.net";

pub fn maven_path_from_name(name: &str) -> Option<String> {
    let (coord, ext) = match name.split_once('@') {
        Some((c, e)) if !e.trim().is_empty() => (c, e),
        Some((c, _)) => (c, "jar"),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 || parts.iter().take(3).any(|p| p.trim().is_empty()) {
        return None;
    }
    let group = parts[0];
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts
        .get(3)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let file_name = match classifier {
        Some(c) => format!("{}-{}-{}.{}", artifact, version, c, ext),
        None => format!("{}-{}.{}", artifact, version, ext),
    };
    Some(format!(
        "{}/{}/{}/{}",
        group.replace('.', "/"),
        artifact,
        version,
        file_name
    ))
}

pub fn library_key(name: &str) -> String {
    let coord = name.split('@').next().unwrap_or(name);
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() >= 2 {
        format!("{}:{}", parts[0], parts[1])
    } else {
        coord.to_string()
    }
}

pub fn library_maven_url(lib_json: &Value) -> String {
    if let Some(url) = lib_json["downloads"]["artifact"]["url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return url.to_string();
    }
    let name = lib_json["name"].as_str().unwrap_or("");
    let base = lib_json["url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if name.starts_with("net.fabricmc:") {
                DEFAULT_FABRIC_MAVEN.to_string()
            } else {
                DEFAULT_MAVEN_CENTRAL.to_string()
            }
        });
    let Some(rel_path) = maven_path_from_name(name) else {
        return String::new();
    };
    format!("{}{}", base.trim_end_matches('/'), format!("/{}", rel_path))
}

pub fn collect_libraries_and_natives(merged: &Value) -> (Vec<FileDownload>, Vec<FileDownload>) {
    let mut libraries: Vec<FileDownload> = Vec::new();
    let mut natives: Vec<FileDownload> = Vec::new();
    let Some(libs) = merged["libraries"].as_array() else {
        return (libraries, natives);
    };

    for lib_json in libs {
        let Some(name) = lib_json["name"].as_str() else {
            continue;
        };
        let rules: Vec<Rule> = lib_json
            .get("rules")
            .cloned()
            .and_then(|r| serde_json::from_value(r).ok())
            .unwrap_or_default();
        if !rules_allow(&rules) {
            continue;
        }

        let extract = lib_json
            .get("extract")
            .cloned()
            .and_then(|e| serde_json::from_value(e).ok());

        if lib_json["downloads"]["artifact"].is_object() {
            let artifact = &lib_json["downloads"]["artifact"];
            let Some(path) = artifact["path"]
                .as_str()
                .map(String::from)
                .or_else(|| maven_path_from_name(name))
            else {
                continue;
            };
            let url = artifact["url"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| library_maven_url(lib_json));
            if url.is_empty() {
                continue;
            }
            let sha1 = artifact["sha1"]
                .as_str()
                .or_else(|| lib_json["sha1"].as_str())
                .map(String::from);
            let size = artifact["size"]
                .as_u64()
                .or_else(|| lib_json["size"].as_u64())
                .unwrap_or(0);
            libraries.push(FileDownload {
                url,
                path,
                sha1,
                size,
                extract: None,
            });

            if let Some(classifiers) = lib_json["downloads"]["classifiers"].as_object() {
                let library = Library {
                    name: name.to_string(),
                    downloads: None,
                    natives: lib_json
                        .get("natives")
                        .cloned()
                        .and_then(|n| serde_json::from_value(n).ok()),
                    rules: rules.clone(),
                    extract: extract.clone(),
                    extra: Default::default(),
                };
                if let Some((classifier_key, _)) = get_native_classifier(&library) {
                    if let Some(native) = classifiers.get(&classifier_key) {
                        if let Some(npath) = native["path"].as_str() {
                            let nurl = native["url"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(String::from)
                                .unwrap_or_default();
                            if !nurl.is_empty() {
                                natives.push(FileDownload {
                                    url: nurl,
                                    path: npath.to_string(),
                                    sha1: native["sha1"].as_str().map(String::from),
                                    size: native["size"].as_u64().unwrap_or(0),
                                    extract: extract.clone(),
                                });
                            }
                        }
                    }
                }
            }
        } else {
            let url = library_maven_url(lib_json);
            if url.is_empty() {
                continue;
            }
            if let Some(path) = maven_path_from_name(name) {
                libraries.push(FileDownload {
                    url,
                    path,
                    sha1: lib_json["sha1"].as_str().map(String::from),
                    size: lib_json["size"].as_u64().unwrap_or(0),
                    extract: None,
                });
            }
        }
    }

    dedup_by_path(&mut libraries);
    dedup_by_path(&mut natives);
    (libraries, natives)
}

fn dedup_by_path(items: &mut Vec<FileDownload>) {
    let mut seen = std::collections::HashSet::new();
    items.retain(|f| seen.insert(f.path.clone()));
}

pub fn merge_version_json(
    version_json: &Value,
    game_dir: &Path,
    ctx: &AppContext,
    visited: &mut Vec<String>,
) -> Result<Value, String> {
    let version_id = version_json["id"]
        .as_str()
        .ok_or("版本 JSON 缺少 id")?
        .to_string();

    let parent_id = version_json["inheritsFrom"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let Some(parent_id) = parent_id else {
        return Ok(version_json.clone());
    };
    if parent_id == version_id || visited.iter().any(|v| v == parent_id) {
        return Err(format!("版本继承链出现循环: {} -> {}", version_id, parent_id));
    }

    visited.push(parent_id.to_string());
    let parent_result = load_and_merge_parent(parent_id, game_dir, ctx, visited);
    visited.pop();
    let parent = parent_result?;
    let parent_libs = parent
        .get("libraries")
        .and_then(|l| l.as_array())
        .cloned()
        .unwrap_or_default();
    let mut merged = if parent.is_object() { parent } else { json!({}) };
    let Some(obj) = merged.as_object_mut() else {
        return Ok(version_json.clone());
    };

    for key in [
        "id",
        "mainClass",
        "assetIndex",
        "assets",
        "downloads",
        "logging",
        "javaVersion",
        "type",
        "releaseTime",
        "time",
        "jar",
        "minimumLauncherVersion",
    ] {
        if let Some(value) = version_json.get(key) {
            obj.insert(key.to_string(), value.clone());
        }
    }

    let child_libs = version_json["libraries"].as_array().cloned().unwrap_or_default();
    if !child_libs.is_empty() || !parent_libs.is_empty() {
        let child_keys: std::collections::HashSet<String> = child_libs
            .iter()
            .filter_map(|l| l.get("name").and_then(|n| n.as_str()))
            .map(library_key)
            .collect();
        let mut merged_libs = child_libs;
        for lib in parent_libs {
            let dominated = lib
                .get("name")
                .and_then(|n| n.as_str())
                .map(|n| child_keys.contains(&library_key(n)))
                .unwrap_or(false);
            if !dominated {
                merged_libs.push(lib);
            }
        }
        obj.insert("libraries".to_string(), Value::Array(merged_libs));
    }

    if let Some(child_args) = version_json.get("arguments") {
        match obj.get_mut("arguments") {
            Some(parent_args) => {
                if let Some(p_obj) = parent_args.as_object_mut() {
                    if let Some(c_obj) = child_args.as_object() {
                        for key in ["jvm", "game"] {
                            if let Some(c_val) = c_obj.get(key) {
                                match p_obj.get_mut(key) {
                                    Some(p_val) if p_val.is_array() && c_val.is_array() => {
                                        let mut arr = p_val.as_array().cloned().unwrap_or_default();
                                        arr.extend(c_val.as_array().cloned().unwrap_or_default());
                                        *p_val = Value::Array(arr);
                                    }
                                    _ => {
                                        p_obj.insert(key.to_string(), c_val.clone());
                                    }
                                }
                            }
                        }
                    }
                } else {
                    obj.insert("arguments".to_string(), child_args.clone());
                }
            }
            None => {
                obj.insert("arguments".to_string(), child_args.clone());
            }
        }
    }

    if let Some(value) = version_json.get("minecraftArguments") {
        obj.insert("minecraftArguments".to_string(), value.clone());
    }

    obj.remove("inheritsFrom");
    Ok(merged)
}

fn load_and_merge_parent(
    parent_id: &str,
    game_dir: &Path,
    ctx: &AppContext,
    visited: &mut Vec<String>,
) -> Result<Value, String> {
    let local_path = game_dir.join(format!("{}.json", parent_id));
    let shared_path: PathBuf = ctx
        .versions_dir()
        .join(parent_id)
        .join(format!("{}.json", parent_id));
    let parent_path = if local_path.is_file() {
        local_path
    } else if shared_path.is_file() {
        shared_path
    } else {
        return Err(format!(
            "父版本 JSON 不存在: {}（请先部署该版本）",
            local_path.display()
        ));
    };

    let raw = std::fs::read_to_string(&parent_path)
        .map_err(|e| format!("读取父版本 JSON 失败 {}: {}", parent_path.display(), e))?;
    let parent: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("解析父版本 JSON 失败 {}: {}", parent_path.display(), e))?;
    merge_version_json(&parent, game_dir, ctx, visited)
}

pub fn asset_downloads_from_local_index(
    ctx: &AppContext,
    asset_index: &Value,
) -> (Option<FileDownload>, Vec<FileDownload>) {
    let mut assets = Vec::new();
    if !asset_index.is_object() {
        return (None, assets);
    }
    let Some(index_id) = asset_index["id"].as_str().map(String::from) else {
        return (None, assets);
    };
    let layout = asset_index_layout(&index_id);
    let index_file = FileDownload {
        url: asset_index["url"].as_str().unwrap_or("").to_string(),
        sha1: asset_index["sha1"].as_str().map(String::from),
        size: asset_index["size"].as_u64().unwrap_or(0),
        path: format!("indexes/{}.json", index_id),
        extract: None,
    };

    let index_path = ctx.assets_dir().join("indexes").join(format!("{}.json", index_id));
    if let Ok(objects) = crate::game::validator::load_local_index(&index_path) {
        for (virtual_path, obj) in objects {
            if obj.hash.len() < 2 {
                continue;
            }
            let url = format!("{}/{}/{}", RESOURCE_BASE, &obj.hash[..2], obj.hash);
            assets.push(FileDownload {
                url,
                sha1: Some(obj.hash.clone()),
                size: obj.size,
                path: asset_store_path(layout, &virtual_path, &obj.hash),
                extract: None,
            });
        }
    }
    (Some(index_file), assets)
}

pub fn build_local_manifest(
    ctx: &AppContext,
    game_dir: &Path,
    version_json: &Value,
) -> Result<VersionJsonManifest, String> {
    let version_id = version_json["id"]
        .as_str()
        .ok_or("版本 JSON 缺少 id")?
        .to_string();
    let mut visited = vec![version_id.clone()];
    let merged = merge_version_json(version_json, game_dir, ctx, &mut visited)?;
    let (libraries, natives) = collect_libraries_and_natives(&merged);

    let client_jar = merged["downloads"]["client"].as_object().map(|client| FileDownload {
        url: client.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        sha1: client.get("sha1").and_then(|v| v.as_str()).map(String::from),
        size: client.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
        path: format!("{}.jar", merged["id"].as_str().unwrap_or(&version_id)),
        extract: None,
    });

    let (asset_index, assets) = asset_downloads_from_local_index(ctx, &merged["assetIndex"]);

    let mut log_config = None;
    if let Some(file) = merged["logging"]["client"]["file"].as_object() {
        if let Some(id) = file.get("id").and_then(|v| v.as_str()) {
            log_config = Some(FileDownload {
                url: file.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                sha1: file.get("sha1").and_then(|v| v.as_str()).map(String::from),
                size: file.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                path: format!("log_configs/{}", id),
                extract: None,
            });
        }
    }

    Ok(VersionJsonManifest {
        version_id,
        client_jar,
        libraries,
        assets,
        natives,
        asset_index,
        log_config,
    })
}

pub fn fabric_libraries_from_profile(profile: &Value) -> Vec<FileDownload> {
    collect_libraries_and_natives(profile).0
}

pub fn profile_main_class(profile: &Value) -> Option<String> {
    profile["mainClass"]
        .as_str()
        .or_else(|| profile["mainClass"]["client"].as_str())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_ctx(tag: &str) -> (PathBuf, AppContext) {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("wecraft-vp-{}-{}-{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let ctx = AppContext::new(base.join("work"), base.join("games"));
        ctx.ensure_dirs().unwrap();
        (base, ctx)
    }

    #[test]
    fn maven_path_uses_standard_repository_layout() {
        assert_eq!(
            maven_path_from_name("net.fabricmc:fabric-loader:0.16.9").unwrap(),
            "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
        );
        assert_eq!(
            maven_path_from_name("org.lwjgl:lwjgl:3.3.3:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar"
        );
        assert_eq!(
            maven_path_from_name("com.example:demo:1.0@zip").unwrap(),
            "com/example/demo/1.0/demo-1.0.zip"
        );
        assert!(maven_path_from_name("broken").is_none());
        assert!(maven_path_from_name("a::1.0").is_none());
    }

    #[test]
    fn library_key_ignores_version_for_override() {
        assert_eq!(library_key("org.ow2.asm:asm:9.2"), library_key("org.ow2.asm:asm:9.7.1"));
        assert_ne!(library_key("org.ow2.asm:asm:9.2"), library_key("org.ow2.asm:asm-tree:9.7.1"));
    }

    #[test]
    fn merge_chain_overrides_child_libs_and_resolves_urls() {
        let (base, ctx) = temp_ctx("merge");
        let game_dir = base.join("games/versions/g1");
        std::fs::create_dir_all(&game_dir).unwrap();
        let vanilla = json!({
            "id": "1.20.1",
            "mainClass": "net.minecraft.client.main.Main",
            "downloads": { "client": { "url": "https://example.com/client.jar", "sha1": "abc", "size": 100 } },
            "arguments": { "jvm": ["-Dp"], "game": ["--username", "${auth_player_name}"] },
            "libraries": [
                { "name": "org.ow2.asm:asm:9.2", "downloads": { "artifact": { "url": "https://example.com/asm9.2.jar", "path": "org/ow2/asm/asm/9.2/asm-9.2.jar", "size": 10 } } },
                { "name": "com.mojang:only-parent:1.0", "downloads": { "artifact": { "url": "https://example.com/op.jar", "path": "com/mojang/only-parent/1.0/only-parent-1.0.jar", "size": 20 } } }
            ]
        });
        std::fs::write(game_dir.join("1.20.1.json"), serde_json::to_string(&vanilla).unwrap()).unwrap();

        let fabric = json!({
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": { "jvm": ["-DFabricMcEmu=net.minecraft.client.main.Main"], "game": ["--fabric"] },
            "libraries": [
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/", "sha1": "f0ed", "size": 126 }
            ]
        });
        let merged = merge_version_json(&fabric, &game_dir, &ctx, &mut vec!["fabric-loader-0.16.9-1.20.1".into()]).unwrap();
        assert_eq!(merged["id"], "fabric-loader-0.16.9-1.20.1");
        assert_eq!(merged["mainClass"], "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert!(merged.get("inheritsFrom").is_none());

        let libs = merged["libraries"].as_array().unwrap();
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0]["name"], "org.ow2.asm:asm:9.7.1");
        assert_eq!(libs[1]["name"], "com.mojang:only-parent:1.0");

        let (lib_files, _) = collect_libraries_and_natives(&merged);
        let paths: Vec<&str> = lib_files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["org/ow2/asm/asm/9.7.1/asm-9.7.1.jar", "com/mojang/only-parent/1.0/only-parent-1.0.jar"]);
        assert_eq!(lib_files[0].url, "https://maven.fabricmc.net/org/ow2/asm/asm/9.7.1/asm-9.7.1.jar");
        assert_eq!(lib_files[0].sha1.as_deref(), Some("f0ed"));
        assert_eq!(merged["downloads"]["client"]["url"], "https://example.com/client.jar");

        let jvm = merged["arguments"]["jvm"].as_array().unwrap();
        assert_eq!(jvm.len(), 2);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn merge_detects_cycles_and_pops_visited_on_error() {
        let (base, ctx) = temp_ctx("cycle");
        let game_dir = base.join("game");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("a.json"), r#"{"id":"a","inheritsFrom":"b"}"#).unwrap();
        std::fs::write(game_dir.join("b.json"), r#"{"id":"b","inheritsFrom":"a"}"#).unwrap();
        let a: Value = serde_json::from_str(r#"{"id":"a","inheritsFrom":"b"}"#).unwrap();
        let mut visited = vec!["a".to_string()];
        assert!(merge_version_json(&a, &game_dir, &ctx, &mut visited).is_err());
        assert_eq!(visited, vec!["a".to_string()]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn merge_falls_back_to_shared_versions_dir() {
        let (base, ctx) = temp_ctx("shared");
        let game_dir = base.join("games/versions/custom-game");
        std::fs::create_dir_all(&game_dir).unwrap();
        let shared_dir = ctx.versions_dir().join("1.20.1");
        std::fs::create_dir_all(&shared_dir).unwrap();
        std::fs::write(shared_dir.join("1.20.1.json"), r#"{"id":"1.20.1","mainClass":"mc.Main","libraries":[]}"#).unwrap();

        let child = json!({ "id": "child", "inheritsFrom": "1.20.1", "libraries": [] });
        let merged = merge_version_json(&child, &game_dir, &ctx, &mut vec!["child".into()]).unwrap();
        assert_eq!(merged["mainClass"], "mc.Main");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rules_still_apply_to_maven_style_libraries() {
        let profile = json!({
            "id": "fabric",
            "libraries": [
                {
                    "name": "only.osx:lib:1.0",
                    "url": "https://maven.fabricmc.net/",
                    "rules": [{ "action": "disallow", "os": { "name": "osx" } }]
                },
                { "name": "ok.lib:yes:2.0", "sha1": "s", "size": 42 }
            ]
        });
        let rules: Vec<crate::download::models::Rule> =
            serde_json::from_value(profile["libraries"][0]["rules"].clone()).unwrap();
        assert!(!crate::download::utils::rules_allow(&rules));
        let libs = fabric_libraries_from_profile(&profile);
        assert_eq!(libs.len(), 1);
        assert_eq!(libs[0].path, "ok/lib/yes/2.0/yes-2.0.jar");
        assert_eq!(libs[0].url, "https://repo.maven.apache.org/maven2/ok/lib/yes/2.0/yes-2.0.jar");
    }
}
