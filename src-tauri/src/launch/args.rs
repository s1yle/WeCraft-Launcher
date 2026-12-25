// src-tauri/src/launch/args.rs
// 启动参数构建：版本 JSON 继承合并与 ${...} 模板替换（继承合并复用 version_profile）

use std::collections::HashMap;
use std::path::PathBuf;

use crate::app_context::AppContext;
use crate::download::models::Rule;
use crate::download::utils::rules_allow;
use crate::launch::LaunchConfig;
use crate::log_info;
use crate::version_profile;

/// 展开 arguments 数组（支持带 rules 的对象元素）
fn expand_argument_list(
    args_value: &serde_json::Value,
    templates: &TemplateContext,
) -> Vec<String> {
    let mut result = Vec::new();

    if let Some(args) = args_value.as_array() {
        for arg in args {
            if let Some(text) = arg.as_str() {
                result.push(templates.replace(text));
            } else if let Some(obj) = arg.as_object() {
                let rules_value = obj.get("rules").cloned().unwrap_or(serde_json::Value::Null);
                let rules: Vec<Rule> = match serde_json::from_value(rules_value) {
                    Ok(rules) => rules,
                    Err(_) => Vec::new(),
                };

                if !rules_allow(&rules) {
                    continue;
                }

                match obj.get("value") {
                    Some(serde_json::Value::String(text)) => result.push(templates.replace(text)),
                    Some(serde_json::Value::Array(values)) => {
                        for value in values {
                            if let Some(text) = value.as_str() {
                                result.push(templates.replace(text));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    result
}

/// 模板上下文（用于 ${...} 替换）
struct TemplateContext {
    values: HashMap<String, String>,
}

impl TemplateContext {
    /// 执行 ${...} 模板替换
    fn replace(&self, input: &str) -> String {
        let mut result = String::with_capacity(input.len());
        let mut rest = input;

        while let Some(start) = rest.find("${") {
            result.push_str(&rest[..start]);
            let after = &rest[start + 2..];

            if let Some(end) = after.find('}') {
                let key = &after[..end];
                if let Some(value) = self.values.get(key) {
                    result.push_str(value);
                } else {
                    result.push_str("${");
                    result.push_str(key);
                    result.push('}');
                }
                rest = &after[end + 1..];
            } else {
                result.push_str("${");
                rest = after;
            }
        }

        result.push_str(rest);
        result
    }
}

/// 读取本地版本 JSON（含加载器继承链）并组装启动参数
/// access_token 由后端从账户管理器注入（token 绝不经过前端）
pub(super) fn build_launch_args(
    config: &LaunchConfig,
    ctx: &AppContext,
    access_token: Option<String>,
) -> Result<(String, Vec<String>), String> {
    log_info!("构建启动参数, LaunchConfig: {:?}", config);
    let game_dir = PathBuf::from(&config.game_dir);
    let json_stem = config
        .version_json
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&config.version);

    let version_json_path = ctx.version_json_in_dir(&game_dir, json_stem);

    if !version_json_path.is_file() {
        return Err(format!(
            "版本 JSON 不存在: {}（请先部署该版本）",
            version_json_path.display()
        ));
    }

    let raw = std::fs::read_to_string(&version_json_path)
        .map_err(|e| format!("读取版本 JSON 失败: {}", e))?;
    let version_json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析版本 JSON 失败: {}", e))?;

    let mut visited = vec![json_stem.to_string()];
    let merged = version_profile::merge_version_json(&version_json, &game_dir, ctx, &mut visited)?;

    let libraries_dir = ctx.libraries_dir();
    let assets_dir = ctx.assets_dir();
    let natives_dir = ctx.natives_dir();

    let game_jar = ctx.version_jar_in_dir(&game_dir, &config.version);

    let mut classpath: Vec<PathBuf> = Vec::new();
    for lib_file in version_profile::collect_libraries_and_natives(&merged).0 {
        classpath.push(libraries_dir.join(lib_file.path));
    }
    classpath.push(game_jar.clone());

    let missing: Vec<String> = classpath
        .iter()
        .filter(|p| !p.is_file())
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "以下库文件缺失，无法启动（请先在游戏管理中修复完整性）：\n{}",
            missing.join("\n")
        ));
    }

    let classpath_str = if cfg!(target_os = "windows") {
        classpath
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(";")
    } else {
        classpath
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(":")
    };

    let asset_index_id = merged["assetIndex"]["id"]
        .as_str()
        .unwrap_or(&config.version)
        .to_string();
    let version_type = config
        .version_type
        .clone()
        .or_else(|| merged["type"].as_str().map(|t| t.to_string()))
        .unwrap_or_else(|| "release".to_string());

    let user_type = match config.account_type.as_deref() {
        Some("microsoft") => "msa".to_string(),
        Some("offline") => "legacy".to_string(),
        Some("thirdparty") => "mojang".to_string(),
        _ => "mojang".to_string(),
    };

    let access_token = access_token.unwrap_or_else(|| "0".to_string());

    let mut template_values = HashMap::new();
    template_values.insert("auth_player_name".into(), config.username.clone());
    template_values.insert("version_name".into(), json_stem.to_string());
    template_values.insert(
        "game_directory".into(),
        game_dir.to_string_lossy().to_string(),
    );
    template_values.insert(
        "assets_root".into(),
        assets_dir.to_string_lossy().to_string(),
    );
    template_values.insert("assets_index_name".into(), asset_index_id.clone());
    template_values.insert("auth_uuid".into(), config.uuid.clone());
    template_values.insert("auth_access_token".into(), access_token);
    template_values.insert("user_type".into(), user_type);
    template_values.insert("version_type".into(), version_type);
    template_values.insert(
        "user_properties".into(),
        config
            .user_properties
            .clone()
            .unwrap_or_else(|| "{}".to_string()),
    );
    template_values.insert("classpath".into(), classpath_str.clone());
    template_values.insert(
        "natives_directory".into(),
        natives_dir.to_string_lossy().to_string(),
    );
    template_values.insert("launcher_name".into(), "wecraft".to_string());
    template_values.insert(
        "launcher_version".into(),
        env!("CARGO_PKG_VERSION").to_string(),
    );
    template_values.insert(
        "resolution_width".into(),
        config
            .resolution_width
            .map(|w| w.to_string())
            .unwrap_or_else(|| "854".to_string()),
    );
    template_values.insert(
        "resolution_height".into(),
        config
            .resolution_height
            .map(|h| h.to_string())
            .unwrap_or_else(|| "480".to_string()),
    );

    let templates = TemplateContext {
        values: template_values,
    };

    let mut jvm_args: Vec<String> = Vec::new();
    jvm_args.push(format!("-Xmx{}M", config.memory_mb));

    if let Some(logging_id) = merged["logging"]["client"]["file"]["id"].as_str() {
        let log_config = assets_dir.join("log_configs").join(logging_id);
        if log_config.exists() {
            jvm_args.push(format!(
                "-Dlog4j.configurationFile={}",
                log_config.to_string_lossy()
            ));
        }
    }

    if let Some(jvm_value) = merged["arguments"].get("jvm") {
        jvm_args.extend(expand_argument_list(jvm_value, &templates));
    }

    let has_java_library_path = jvm_args
        .iter()
        .any(|a| a.starts_with("-Djava.library.path"));
    if !has_java_library_path {
        jvm_args.push(format!(
            "-Djava.library.path={}",
            natives_dir.to_string_lossy()
        ));
    }

    jvm_args.push("-cp".to_string());
    jvm_args.push(classpath_str);

    jvm_args.extend(config.jvm_args.iter().cloned());

    let mut game_args: Vec<String> = Vec::new();
    if let Some(game_value) = merged["arguments"].get("game") {
        game_args.extend(expand_argument_list(game_value, &templates));
    } else if let Some(minecraft_args) = merged["minecraftArguments"].as_str() {
        game_args.extend(
            minecraft_args
                .split_whitespace()
                .map(|part| templates.replace(part)),
        );
    }

    game_args.extend(config.game_args.iter().cloned());

    if !config.fullscreen {
        if let Some(w) = config.resolution_width {
            game_args.push("--width".to_string());
            game_args.push(w.to_string());
        }
        if let Some(h) = config.resolution_height {
            game_args.push("--height".to_string());
            game_args.push(h.to_string());
        }
    }
    if config.fullscreen {
        game_args.push("--fullscreen".to_string());
    }

    let main_class = config
        .main_class
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| merged["mainClass"].as_str().map(|s| s.to_string()))
        .ok_or("版本 JSON 缺少 mainClass")?;

    log_info!("主类: {}", main_class);
    log_info!("资源索引: {}", asset_index_id);
    log_info!("classpath 条目数: {}", classpath.len());

    let mut all_args = Vec::with_capacity(jvm_args.len() + game_args.len() + 1);
    all_args.extend(jvm_args);
    all_args.push(main_class.clone());
    all_args.extend(game_args);

    Ok((main_class, all_args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fabric_profile_builds_knot_main_class_and_merged_classpath() {
        let base = std::env::temp_dir().join(format!("wecraft-args-fabric-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let ctx = AppContext::new(base.join("work"), base.join("games"));
        ctx.ensure_dirs().unwrap();
        let game_dir = ctx.game_dir("fabric-game");
        std::fs::create_dir_all(&game_dir).unwrap();

        let vanilla = json!({
            "id": "1.20.1",
            "mainClass": "net.minecraft.client.main.Main",
            "arguments": { "jvm": ["-Dvanilla.jvm=1"], "game": ["--username", "${auth_player_name}"] },
            "libraries": [
                { "name": "com.mojang:brigadier:1.1", "downloads": { "artifact": { "path": "com/mojang/brigadier/1.1/brigadier-1.1.jar" } } },
                { "name": "org.ow2.asm:asm:9.2", "downloads": { "artifact": { "path": "org/ow2/asm/asm/9.2/asm-9.2.jar" } } }
            ]
        });
        std::fs::write(game_dir.join("1.20.1.json"), vanilla.to_string()).unwrap();

        let profile = json!({
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": { "jvm": ["-DFabricMcEmu=net.minecraft.client.main.Main"], "game": ["--fabric-flag"] },
            "libraries": [
                { "name": "net.fabricmc:fabric-loader:0.16.9", "url": "https://maven.fabricmc.net/" },
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" }
            ]
        });
        std::fs::write(game_dir.join("fabric-loader-0.16.9-1.20.1.json"), profile.to_string()).unwrap();

        let files = [
            ctx.version_jar_in_dir(&game_dir, "1.20.1"),
            ctx.libraries_dir().join("com/mojang/brigadier/1.1/brigadier-1.1.jar"),
            ctx.libraries_dir().join("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar"),
            ctx.libraries_dir().join("net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"),
        ];
        for f in &files {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b"jar").unwrap();
        }

        let config = LaunchConfig {
            version: "1.20.1".to_string(),
            version_json: Some("fabric-loader-0.16.9-1.20.1".to_string()),
            game_dir: game_dir.to_string_lossy().to_string(),
            username: "Steve".to_string(),
            ..Default::default()
        };
        let (main_class, args) = build_launch_args(&config, &ctx, None).unwrap();
        assert_eq!(main_class, "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert!(args.iter().any(|a| a == "--fabric-flag"));

        let cp_idx = args.iter().position(|a| a == "-cp").unwrap();
        let cp = &args[cp_idx + 1];
        assert!(cp.contains("fabric-loader-0.16.9.jar"));
        assert!(cp.contains("asm-9.7.1.jar"));
        assert!(cp.contains("brigadier-1.1.jar"));
        assert!(!cp.contains("asm-9.2.jar"));
        assert!(cp.ends_with("1.20.1.jar"));

        let main_pos = args.iter().position(|a| a == &main_class).unwrap();
        let tail = &args[main_pos + 1..];
        assert!(tail.windows(2).any(|w| w[0] == "--username" && w[1] == "Steve"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
