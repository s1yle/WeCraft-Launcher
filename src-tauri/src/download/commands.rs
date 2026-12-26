use crate::app_context::AppContext;
use crate::download::downloader::{ByteProgressCb, DownloadProgressTracker};
use crate::download::manager::DownloadManager;
use crate::download::models::DownloadTask;
use crate::ModLoaderType;
use crate::download::{
    DownloadOptions, DownloadResult, VERSION_MANIFEST_URL, VersionManifest,
    extract_jar, fetch_version_value, parse_version_json,
};
use crate::game::models::Game;
use crate::{GameManager, log_info};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tauri::{Emitter, State};
use tokio_util::sync::CancellationToken;

/// 获取所有下载任务列表
#[tauri::command]
pub fn get_download_tasks(download_manager: State<'_, DownloadManager>) -> Vec<DownloadTask> {
    download_manager.get_all_tasks()
}

/// 取消指定 ID 的下载任务（删除已下载的文件）
#[tauri::command]
pub fn cancel_download(
    task_id: String,
    download_manager: State<'_, DownloadManager>,
) -> Result<String, String> {
    log_info!("取消下载任务: {}", task_id);

    if let Some(task) = download_manager.get_task(&task_id) {
        if fs::remove_file(&task.path).is_ok() {
            download_manager.remove_task(&task_id);
            return Ok(format!("任务 {} 已取消", task_id));
        }
    }

    Err(format!("任务 {} 不存在", task_id))
}

/// 取消指定版本的整个部署流程（触发取消令牌，下载链路各环节立即中断）
#[tauri::command]
pub fn cancel_version_download(
    version_id: String,
    download_manager: State<'_, DownloadManager>,
) -> Result<String, String> {
    log_info!("请求取消版本下载: {}", version_id);

    let tokens = download_manager.cancellations.lock().unwrap();
    if let Some(token) = tokens.get(&version_id) {
        token.cancel();
        return Ok(format!("已请求取消版本 {} 的下载", version_id));
    }

    Err(format!("版本 {} 没有进行中的下载", version_id))
}

/// 清理所有已完成状态的下载任务
#[tauri::command]
pub fn clear_completed_tasks(
    download_manager: State<'_, DownloadManager>,
) -> Result<String, String> {
    log_info!("清理已完成任务");
    let tasks = download_manager.get_all_tasks();
    let mut removed = 0;

    for task in tasks {
        if task.status == "completed" {
            download_manager.remove_task(&task.id);
            removed += 1;
        }
    }

    Ok(format!("已清理 {} 个已完成任务", removed))
}

/// 获取 Minecraft 版本列表（从 Mojang API）
#[tauri::command]
pub async fn get_version_manifest() -> Result<VersionManifest, String> {
    log_info!("正在获取游戏版本列表...");

    let response = reqwest::get(VERSION_MANIFEST_URL)
        .await
        .map_err(|e| format!("获取版本列表失败: {}", e))?;

    let manifest: VersionManifest = response
        .json()
        .await
        .map_err(|e| format!("解析版本列表失败: {}", e))?;

    log_info!("成功获取 {} 个游戏版本", manifest.versions.len());
    Ok(manifest)
}

/// 获取指定版本的详细信息（原始 JSON，注册为 Tauri 命令）
#[tauri::command]
pub async fn get_version_detail(version_id: String) -> Result<serde_json::Value, String> {
    fetch_version_value(&version_id).await
}

fn ensure_supported_loader(loader: ModLoaderType) -> Result<(), String> {
    match loader {
        ModLoaderType::Vanilla | ModLoaderType::Fabric => Ok(()),
        other => Err(format!(
            "当前暂不支持自动安装 {} 加载器，请选择原版或 Fabric",
            other.as_str()
        )),
    }
}

fn decide_target_mc_version(existing_version: &str, requested_version: &str) -> Result<String, String> {
    let existing = existing_version.trim();
    let requested = requested_version.trim();
    if !existing.is_empty() && !requested.is_empty() && existing != requested {
        return Err(format!(
            "目标游戏的 Minecraft 版本（{}）与所选版本（{}）不一致",
            existing, requested
        ));
    }
    if !existing.is_empty() {
        Ok(existing.to_string())
    } else if !requested.is_empty() {
        Ok(requested.to_string())
    } else {
        Err("缺少 Minecraft 版本号".to_string())
    }
}

fn find_existing_game(gm: &GameManager, key: &str) -> Option<Game> {
    if let Some(g) = gm.get_game(key) {
        return Some(g);
    }
    gm.scan_games()
        .ok()?
        .into_iter()
        .find(|g| g.id == key || g.name == key)
}

fn write_text_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    let tmp = path.with_extension("json.wecraft-tmp");
    fs::write(&tmp, content).map_err(|e| format!("写入临时文件失败 {}: {}", tmp.display(), e))?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, content).map_err(|e| format!("写入文件失败 {}: {}", path.display(), e))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

/// 下载并部署版本到目标游戏（支持 Vanilla 与 Fabric；可新建或装入已有实例）
#[tauri::command]
pub async fn download(
    options: DownloadOptions,
    game_manager: State<'_, GameManager>,
    download_manager: State<'_, DownloadManager>,
    app_context: State<'_, AppContext>,
    app_handle: tauri::AppHandle,
) -> Result<DownloadResult, String> {
    let version_key = options.version_id.clone();
    let cancel_token = download_manager.register_cancellation(&version_key);
    let result = deploy_game_version(
        options,
        game_manager.inner(),
        download_manager.inner(),
        app_context.inner(),
        &app_handle,
        &version_key,
        &cancel_token,
    )
    .await;
    download_manager.unregister_cancellation(&version_key);
    result
}

pub(crate) async fn deploy_game_version(
    options: DownloadOptions,
    game_manager: &GameManager,
    download_manager: &DownloadManager,
    app_context: &AppContext,
    app_handle: &tauri::AppHandle,
    version_key: &str,
    cancel_token: &CancellationToken,
) -> Result<DownloadResult, String> {
    log_info!("========== 开始下载并部署 ==========");
    log_info!(
        "目标: {} | 版本: {} | 加载器: {:?}",
        options.game_name,
        options.version_id,
        options.loader_type
    );

    ensure_supported_loader(options.loader_type)?;

    let mut created_new_game = false;
    let (game_name, mc_version) = match options
        .target_existing_game
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(target_key) => {
            let existing = find_existing_game(game_manager, target_key)
                .ok_or_else(|| format!("目标游戏不存在: {}", target_key))?;
            let mc = decide_target_mc_version(&existing.version_id, &options.version_id)?;
            fs::create_dir_all(app_context.game_dir(&existing.name))
                .map_err(|e| format!("创建游戏目录失败: {}", e))?;
            (existing.name, mc)
        }
        None => {
            let name = options.game_name.trim().to_string();
            let mc = options.version_id.trim().to_string();
            if name.is_empty() || mc.is_empty() {
                return Err("游戏名称与 Minecraft 版本号不能为空".to_string());
            }
            game_manager
                .create_game(
                    &name,
                    &mc,
                    options.loader_type,
                    options.loader_version.clone(),
                    None,
                )
                .map_err(|e| format!("创建游戏失败: {}", e))?;
            created_new_game = true;
            (name, mc)
        }
    };

    let loader_version = options
        .loader_version
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if options.loader_type == ModLoaderType::Fabric && loader_version.is_none() {
        if created_new_game {
            let _ = game_manager.delete_game(&game_name, true);
        }
        return Err("安装 Fabric 必须指定加载器版本".to_string());
    }

    let game_dir: PathBuf = app_context.game_dir(&game_name);

    let result: Result<DownloadResult, String> = async {
        let vanilla_json_path = app_context.version_json_in_dir(&game_dir, &mc_version);
        super::version::download_version_json(&mc_version, &vanilla_json_path).await?;

        let version_detail: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&vanilla_json_path)
                .map_err(|e| format!("读取版本 JSON 失败: {}", e))?,
        )
        .map_err(|e| format!("解析版本 JSON 失败: {}", e))?;
        let manifest = parse_version_json(&version_detail).await?;

        let mut fabric_profile: Option<serde_json::Value> = None;
        let mut fabric_libs = Vec::new();
        if options.loader_type == ModLoaderType::Fabric {
            let lv = loader_version.as_deref().unwrap();
            let profile = crate::modloader::fetch_fabric_profile(&mc_version, lv).await?;
            let vanilla_paths: std::collections::HashSet<String> = manifest
                .libraries
                .iter()
                .map(|f| f.path.clone())
                .collect();
            let mut libs: Vec<_> = crate::version_profile::fabric_libraries_from_profile(&profile)
                .into_iter()
                .filter(|f| !f.url.trim().is_empty() && !vanilla_paths.contains(&f.path))
                .collect();
            libs.sort_by(|a, b| a.path.cmp(&b.path));
            libs.dedup_by(|a, b| a.path == b.path);
            fabric_libs = libs;
            fabric_profile = Some(profile);
        }

        let total_libraries = manifest.libraries.len() + fabric_libs.len();
        let total_assets = manifest.assets.len();
        let total_natives = manifest.natives.len();
        let has_client_jar = manifest.client_jar.is_some();
        let has_log_config = manifest.log_config.is_some();
        let mut completed = 0usize;
        let total_files = total_libraries
            + total_assets
            + total_natives
            + if has_client_jar { 1 } else { 0 }
            + if has_log_config { 1 } else { 0 };

        let total_bytes: u64 = manifest
            .libraries
            .iter()
            .chain(fabric_libs.iter())
            .chain(manifest.assets.iter())
            .chain(manifest.natives.iter())
            .map(|f| f.size)
            .sum::<u64>()
            + manifest.client_jar.as_ref().map_or(0, |f| f.size)
            + manifest.log_config.as_ref().map_or(0, |f| f.size);

        let tracker = Arc::new(DownloadProgressTracker::new(
            app_handle.clone(),
            version_key,
            total_bytes,
            total_files as u64,
        ));

        log_info!(
            "开始下载: libraries={}, fabric_libraries={}, assets={}, natives={}, client_jar={}",
            manifest.libraries.len(),
            fabric_libs.len(),
            total_assets,
            total_natives,
            has_client_jar
        );

        if let Some(ref client_jar) = manifest.client_jar {
            tracker.set_phase("downloading_client");
            let dest_path = app_context.version_jar_in_dir(&game_dir, &mc_version);
            if let Some(parent) = dest_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
            }

            let bytes_cb: ByteProgressCb = {
                let tracker = tracker.clone();
                Some(Arc::new(move |n| tracker.add_bytes(n)))
            };
            let downloaded = download_manager
                .download_file_if_needed(
                    &client_jar.url,
                    &dest_path,
                    client_jar.sha1.as_deref(),
                    Some(client_jar.size),
                    &bytes_cb,
                    Some(cancel_token),
                )
                .await?;

            if downloaded {
                log_info!("已下载客户端 jar: {}", dest_path.display());
                tracker.mark_file_done(&client_jar.path);
            } else {
                log_info!("客户端 jar 已存在（校验通过）: {}", dest_path.display());
                tracker.add_file(&client_jar.path, client_jar.size);
            }
            completed += 1;
        }

        for (files, dest_base, phase) in [
            (
                &manifest.libraries,
                app_context.libraries_dir(),
                "downloading_libraries",
            ),
            (
                &fabric_libs,
                app_context.libraries_dir(),
                "downloading_libraries",
            ),
            (
                &manifest.natives,
                app_context.libraries_dir(),
                "downloading_natives",
            ),
        ] {
            if files.is_empty() {
                continue;
            }
            download_manager.download_group_with_progress(
                files,
                &dest_base,
                phase,
                &tracker,
                &mut completed,
                Some(cancel_token),
            )
            .await?;
        }

        if !manifest.natives.is_empty() {
            let extract_start = Instant::now();
            let natives_dir = app_context.natives_dir();
            fs::create_dir_all(&natives_dir).map_err(|e| format!("创建 natives 目录失败: {}", e))?;
            for native in &manifest.natives {
                if cancel_token.is_cancelled() {
                    return Err("下载已取消".to_string());
                }
                let jar_path = app_context.libraries_dir().join(&native.path);
                extract_jar(
                    &jar_path,
                    &natives_dir,
                    native.extract.as_ref().and_then(|e| e.exclude.as_deref()),
                )?;
                log_info!("已解压原生库: {}", native.path);
            }
            log_info!(
                "[阶段耗时] natives 解压: {} 个原生库, 耗时 {}ms",
                manifest.natives.len(),
                extract_start.elapsed().as_millis()
            );
        }

        download_manager.download_group_with_progress(
            &manifest.assets,
            &app_context.assets_dir(),
            "downloading_assets",
            &tracker,
            &mut completed,
            Some(cancel_token),
        )
        .await?;

        if let Some(ref index) = manifest.asset_index {
            tracker.set_phase("downloading_index");
            let dest = app_context.assets_dir().join(&index.path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建索引目录失败: {}", e))?;
            }
            download_manager.download_file_if_needed(
                &index.url,
                &dest,
                index.sha1.as_deref(),
                Some(index.size),
                &None,
                Some(cancel_token),
            )
            .await?;
            log_info!("已下载资源索引: {}", index.path);
        }

        if let Some(ref log_config) = manifest.log_config {
            tracker.set_phase("downloading_log_config");
            let dest = app_context.assets_dir().join(&log_config.path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建日志配置目录失败: {}", e))?;
            }
            download_manager.download_file_if_needed(
                &log_config.url,
                &dest,
                log_config.sha1.as_deref(),
                Some(log_config.size),
                &None,
                Some(cancel_token),
            )
            .await?;
            log_info!("已下载 log4j 配置: {}", log_config.path);
            tracker.add_file(&log_config.path, log_config.size);
            completed += 1;
        }

        let mut active_json_id: Option<String> = None;
        if let Some(profile) = &fabric_profile {
            let profile_id = profile["id"]
                .as_str()
                .ok_or("Fabric profile 缺少 id")?
                .to_string();
            let pretty = serde_json::to_string_pretty(profile)
                .map_err(|e| format!("序列化 Fabric profile 失败: {}", e))?;
            let profile_json_path = app_context.version_json_in_dir(&game_dir, &profile_id);
            write_text_atomic(&profile_json_path, &pretty)?;
            active_json_id = Some(profile_id);
        }

        tracker.set_phase("validating");
        match crate::game::validator::validate_game_integrity(
            app_context,
            game_manager,
            &game_name,
            false,
        ) {
            Ok(v) if v.valid => log_info!("✅ 文件完整性校验通过: 检查 {} 项", v.checked),
            Ok(v) => log_info!("⚠️ 文件完整性校验未通过: 缺失 {} 项, 损坏 {} 项", v.missing, v.corrupt),
            Err(e) => log_info!("⚠️ 完整性校验执行失败（忽略）: {}", e),
        }

        let mut game = game_manager
            .get_game(&game_name)
            .ok_or_else(|| format!("游戏不存在：{}", game_name))?;
        let previous_json_id = game.version_json_id.clone();

        game.version_id = mc_version.clone();
        game.loader_type = options.loader_type;
        game.loader_version = if options.loader_type == ModLoaderType::Fabric {
            loader_version.clone()
        } else {
            None
        };
        game.version_json_id = active_json_id.clone();
        game_manager.save_record(&game).map_err(|e| e.to_string())?;

        if let Some(old_stem) = previous_json_id {
            if Some(&old_stem) != active_json_id.as_ref() && old_stem != mc_version {
                let _ = fs::remove_file(app_context.version_json_in_dir(&game_dir, &old_stem));
            }
        }

        app_handle
            .emit(
                "download-complete",
                serde_json::json!({
                    "game_name": &game_name,
                    "version_id": version_key,
                    "status": "success"
                }),
            )
            .ok();

        log_info!("========== 部署完成 ==========");

        Ok(DownloadResult {
            success: true,
            game_id: game.id.clone(),
            game_name: game_name.clone(),
            version: mc_version.clone(),
            deployed_files_count: completed,
            total_files_count: total_files,
            message: "版本已下载到游戏".to_string(),
        })
    }
    .await;

    if cancel_token.is_cancelled() {
        if created_new_game {
            log_info!("下载已取消，清理新建游戏目录: {}", game_name);
            let _ = game_manager.delete_game(&game_name, true);
        }
        return Err("下载已取消".to_string());
    }
    if result.is_err() && created_new_game {
        log_info!("下载失败，清理未完成的游戏目录: {}", game_name);
        let _ = game_manager.delete_game(&game_name, true);
    }

    result
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_loaders_are_rejected_explicitly() {
        assert!(ensure_supported_loader(ModLoaderType::Vanilla).is_ok());
        assert!(ensure_supported_loader(ModLoaderType::Fabric).is_ok());
        assert!(ensure_supported_loader(ModLoaderType::Forge).is_err());
        assert!(ensure_supported_loader(ModLoaderType::NeoForge).is_err());
        assert!(ensure_supported_loader(ModLoaderType::OptiFine).is_err());
    }

    #[test]
    fn target_mc_version_resolution_prevents_mismatch() {
        assert_eq!(decide_target_mc_version("1.20.1", "1.20.1").unwrap(), "1.20.1");
        assert_eq!(decide_target_mc_version("1.20.1", "").unwrap(), "1.20.1");
        assert_eq!(decide_target_mc_version("", "1.20.1").unwrap(), "1.20.1");
        assert!(decide_target_mc_version("1.20.1", "1.21.1").is_err());
        assert!(decide_target_mc_version("", "").is_err());
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_cleans_tmp() {
        let base = std::env::temp_dir().join(format!("wecraft-atomic-json-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let p = base.join("profile.json");
        write_text_atomic(&p, "{\"v\":1}").unwrap();
        write_text_atomic(&p, "{\"v\":2}").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "{\"v\":2}");
        assert!(!p.with_extension("json.wecraft-tmp").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
