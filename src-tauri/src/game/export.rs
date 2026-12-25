use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::State;

use crate::app_context::AppContext;
use crate::game::GameManager;
use crate::game::models::Game;
use crate::ModLoaderType;

const OVERRIDES_DIRS: &[&str] = &["mods", "config", "resourcepacks", "shaderpacks", "scripts"];
const OVERRIDES_FILES: &[&str] = &["options.txt", "optionsof.txt", "optionsshaders.txt"];

#[derive(Debug, Clone, Serialize)]
pub struct ExportModpackInfo {
    pub output_path: String,
    pub size_bytes: u64,
    pub file_count: usize,
}

pub(crate) fn build_modrinth_index(game: &Game) -> Value {
    let mut dependencies = serde_json::Map::new();
    dependencies.insert("minecraft".to_string(), Value::String(game.version_id.clone()));
    if let Some(lv) = game.loader_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let key = match game.loader_type {
            ModLoaderType::Fabric => Some("fabric-loader"),
            ModLoaderType::Forge => Some("forge"),
            ModLoaderType::NeoForge => Some("neoforge"),
            _ => None,
        };
        if let Some(k) = key {
            dependencies.insert(k.to_string(), Value::String(lv.to_string()));
        }
    }

    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": game.version_id,
        "name": game.name,
        "files": [],
        "dependencies": Value::Object(dependencies),
    })
}

fn collect_override_files(game_dir: &Path, output_path: &Path, part_path: &Path) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();

    for file in OVERRIDES_FILES {
        let p = game_dir.join(file);
        if p.is_file() {
            out.push((p, format!("overrides/{}", file)));
        }
    }

    for dir in OVERRIDES_DIRS {
        let root = game_dir.join(dir);
        if !root.is_dir() {
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(cur) = stack.pop() {
            let Ok(entries) = fs::read_dir(&cur) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let p = entry.path();
                if ft.is_dir() {
                    stack.push(p);
                } else if ft.is_file() {
                    if p == output_path || p == part_path {
                        continue;
                    }
                    if let Ok(rel) = p.strip_prefix(game_dir) {
                        let rel_str = rel
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().to_string())
                            .collect::<Vec<_>>()
                            .join("/");
                        out.push((p, format!("overrides/{}", rel_str)));
                    }
                }
            }
        }
    }

    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

pub(crate) fn export_modpack_to(
    game_dir: &Path,
    game: &Game,
    output_path: &Path,
) -> Result<ExportModpackInfo, String> {
    if !game_dir.is_dir() {
        return Err(format!("游戏目录不存在: {}", game_dir.display()));
    }
    let lower_name = output_path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !(lower_name.ends_with(".mrpack") || lower_name.ends_with(".zip")) {
        return Err("导出文件扩展名必须为 .mrpack 或 .zip".to_string());
    }
    if game.version_id.trim().is_empty() {
        return Err("游戏缺少 Minecraft 版本号，无法导出整合包".to_string());
    }
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建导出目录失败: {}", e))?;
        }
    }

    let part_path = output_path.with_extension("mrpack.part");
    let index_json = serde_json::to_string_pretty(&build_modrinth_index(game))
        .map_err(|e| format!("序列化整合包索引失败: {}", e))?;
    let override_files = collect_override_files(game_dir, output_path, &part_path);

    let write_result = (|| -> Result<usize, String> {
        let file = fs::File::create(&part_path).map_err(|e| format!("创建导出临时文件失败: {}", e))?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("modrinth.index.json", options)
            .map_err(|e| format!("写入 modrinth.index.json 失败: {}", e))?;
        zip.write_all(index_json.as_bytes())
            .map_err(|e| format!("写入整合包索引失败: {}", e))?;

        let mut count = 1usize;
        for (src, zip_name) in &override_files {
            zip.start_file(zip_name.clone(), options)
                .map_err(|e| format!("创建压缩条目失败 {}: {}", zip_name, e))?;
            let mut f = fs::File::open(src)
                .map_err(|e| format!("读取待打包文件失败 {}: {}", src.display(), e))?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = f.read(&mut buf).map_err(|e| format!("读取文件失败: {}", e))?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n]).map_err(|e| format!("写入压缩流失败: {}", e))?;
            }
            count += 1;
        }

        let inner = zip.finish().map_err(|e| format!("完成整合包压缩失败: {}", e))?;
        inner.sync_all().map_err(|e| format!("刷写导出文件失败: {}", e))?;
        Ok(count)
    })();

    let file_count = match write_result {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };

    if output_path.exists() {
        fs::remove_file(output_path).map_err(|e| format!("替换已有导出文件失败: {}", e))?;
    }
    fs::rename(&part_path, output_path).map_err(|e| format!("重命名导出文件失败: {}", e))?;
    let size_bytes = fs::metadata(output_path)
        .map(|m| m.len())
        .map_err(|e| format!("读取导出文件大小失败: {}", e))?;

    Ok(ExportModpackInfo {
        output_path: output_path.to_string_lossy().to_string(),
        size_bytes,
        file_count,
    })
}

#[tauri::command]
pub async fn export_game_modpack(
    game_name: String,
    output_path: String,
    app_context: State<'_, AppContext>,
    game_manager: State<'_, GameManager>,
) -> Result<ExportModpackInfo, String> {
    if game_name.trim().is_empty() || game_name.contains('/') || game_name.contains('\\') {
        return Err(format!("非法游戏名称: {}", game_name));
    }
    let ctx = app_context.inner().clone();
    let gm = game_manager.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let game = gm
            .get_game(&game_name)
            .ok_or_else(|| format!("游戏不存在: {}", game_name))?;
        let game_dir = ctx.game_dir(&game.name);
        export_modpack_to(&game_dir, &game, &PathBuf::from(output_path))
    })
    .await
    .map_err(|e| format!("导出整合包任务失败: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn exports_valid_mrpack_with_overrides_and_excludes_saves() {
        let base = std::env::temp_dir().join(format!("wecraft-mrpack-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let ctx = AppContext::new(base.join("work"), base.join("games"));
        ctx.ensure_dirs().unwrap();
        let gm = GameManager::new(ctx.clone());
        let game = gm
            .create_game("pack-game", "1.20.1", ModLoaderType::Fabric, Some("0.16.9".to_string()), None)
            .unwrap();
        let game_dir = ctx.game_dir(&game.name);

        fs::create_dir_all(game_dir.join("mods/nested")).unwrap();
        fs::write(game_dir.join("mods/sodium.jar"), b"sodium-jar").unwrap();
        fs::write(game_dir.join("mods/nested/lib.jar"), b"lib-jar").unwrap();
        fs::create_dir_all(game_dir.join("config")).unwrap();
        fs::write(game_dir.join("config/sodium-options.json"), b"{}").unwrap();
        fs::write(game_dir.join("options.txt"), b"gamma:1.0").unwrap();
        fs::create_dir_all(game_dir.join("saves/world1")).unwrap();
        fs::write(game_dir.join("saves/world1/level.dat"), b"secret-save").unwrap();
        fs::create_dir_all(game_dir.join("logs")).unwrap();
        fs::write(game_dir.join("logs/latest.log"), b"noisy logs").unwrap();

        let out = base.join("export/pack.mrpack");
        let info = export_modpack_to(&game_dir, &game, &out).unwrap();
        assert!(info.output_path.ends_with("pack.mrpack"));
        assert!(info.size_bytes > 0);

        let file = fs::File::open(&out).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let mut names = Vec::new();
        for i in 0..zip.len() {
            names.push(zip.by_index(i).unwrap().name().to_string());
        }
        assert!(names.contains(&"modrinth.index.json".to_string()));
        assert!(names.contains(&"overrides/mods/sodium.jar".to_string()));
        assert!(names.contains(&"overrides/mods/nested/lib.jar".to_string()));
        assert!(names.contains(&"overrides/config/sodium-options.json".to_string()));
        assert!(names.contains(&"overrides/options.txt".to_string()));
        assert!(!names.iter().any(|n| n.contains("saves/") || n.contains(".wecraft_") || n.contains("logs/")));

        let mut index_entry = zip.by_name("modrinth.index.json").unwrap();
        let mut text = String::new();
        index_entry.read_to_string(&mut text).unwrap();
        let idx: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(idx["formatVersion"], 1);
        assert_eq!(idx["game"], "minecraft");
        assert_eq!(idx["versionId"], "1.20.1");
        assert_eq!(idx["dependencies"]["minecraft"], "1.20.1");
        assert_eq!(idx["dependencies"]["fabric-loader"], "0.16.9");

        assert!(export_modpack_to(&game_dir, &game, &base.join("bad.txt")).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
