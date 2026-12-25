use base64::Engine as _;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tauri::State;

use crate::app_context::AppContext;

const MODS_SUBDIR: &str = "mods";
const RESOURCE_PACKS_SUBDIR: &str = "resourcepacks";
const SAVES_SUBDIR: &str = "saves";
const BACKUPS_SUBDIR: &str = "backups";
const MAX_META_BYTES: u64 = 1024 * 1024;
const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WALK_ENTRIES: usize = 200_000;

#[derive(Debug, Clone, Serialize)]
pub struct ModEntry {
    pub file_name: String,
    pub name: String,
    pub mod_id: Option<String>,
    pub version: Option<String>,
    pub enabled: bool,
    pub size: u64,
    pub modified_at: Option<i64>,
    pub loader_hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResourcePackEntry {
    pub file_name: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub size: u64,
    pub modified_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldEntry {
    pub folder_name: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: Option<i64>,
    pub is_running: bool,
    pub icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportSummary {
    pub imported: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldBackupInfo {
    pub file_name: String,
    pub backup_path: String,
    pub size_bytes: u64,
}

fn validate_game_name_arg(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(format!("非法游戏名称: {}", name));
    }
    Ok(name)
}

fn validate_entry_name(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.chars().any(|c| {
            matches!(c, '/' | '\\' | '\0' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return Err(format!("非法文件或目录名称: {}", name));
    }
    Ok(name)
}

fn resolve_game_dir(ctx: &AppContext, game_name: &str) -> Result<PathBuf, String> {
    validate_game_name_arg(game_name)?;
    let dir = ctx.game_dir(game_name);
    if !dir.is_dir() {
        return Err(format!("游戏目录不存在: {}", dir.display()));
    }
    Ok(dir)
}

fn modified_secs(meta: &fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

fn dir_size_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    let mut count = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            count += 1;
            if count > MAX_WALK_ENTRIES {
                return total;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                if let Ok(m) = entry.metadata() {
                    total += m.len();
                }
            }
        }
    }
    total
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建目录失败 {}: {}", dst.display(), e))?;
    let entries = fs::read_dir(src).map_err(|e| format!("读取目录失败 {}: {}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let ft = entry.file_type().map_err(|e| format!("读取文件类型失败: {}", e))?;
        if ft.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ft.is_file() {
            fs::copy(entry.path(), &target)
                .map_err(|e| format!("复制文件失败 {}: {}", entry.path().display(), e))?;
        }
    }
    Ok(())
}

fn write_text_atomic(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("wecraft-tmp");
    fs::write(&tmp, content).map_err(|e| format!("写入临时文件失败 {}: {}", tmp.display(), e))?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, content).map_err(|e| format!("写入文件失败 {}: {}", path.display(), e))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn json_version(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if s.is_empty() || s.contains("${") {
        None
    } else {
        Some(s)
    }
}

fn read_zip_entry_string(
    archive: &mut zip::ZipArchive<fs::File>,
    entry_name: &str,
) -> Option<String> {
    let mut entry = archive.by_name(entry_name).ok()?;
    if entry.size() > MAX_META_BYTES {
        return None;
    }
    let mut buf = String::new();
    entry
        .by_ref()
        .take(MAX_META_BYTES)
        .read_to_string(&mut buf)
        .ok()?;
    Some(buf)
}

fn unquote_toml(raw: &str) -> Option<String> {
    let s = raw.trim_start();
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut escaped = false;
        for ch in rest.chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        None
    } else if let Some(rest) = s.strip_prefix('\'') {
        rest.find('\'').map(|end| rest[..end].to_string())
    } else {
        let token: String = s.chars().take_while(|c| !c.is_whitespace() && *c != '#').collect();
        if token.is_empty() { None } else { Some(token) }
    }
}

fn parse_forge_mods_toml(content: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut in_first_mods = false;
    let mut seen_mods_header = false;
    let mut mod_id = None;
    let mut display_name = None;
    let mut version = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            if line.starts_with("[[mods]]") {
                if seen_mods_header {
                    break;
                }
                seen_mods_header = true;
                in_first_mods = true;
            } else if in_first_mods {
                break;
            }
            continue;
        }
        if !in_first_mods || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().trim_matches('"');
            let val = unquote_toml(v);
            match key {
                "modId" => mod_id = val,
                "displayName" => display_name = val,
                "version" => {
                    version = val.filter(|s| !s.contains("${"));
                }
                _ => {}
            }
        }
    }
    (mod_id, display_name, version)
}

fn clean_mod_display_name(file_name: &str) -> String {
    let mut s = file_name.to_string();
    if s.to_lowercase().ends_with(".disabled") {
        s.truncate(s.len() - ".disabled".len());
    }
    if s.to_lowercase().ends_with(".jar") {
        s.truncate(s.len() - ".jar".len());
    }
    s
}

fn read_mod_entry(dir: &Path, file_name: &str, meta: &fs::Metadata) -> ModEntry {
    let lower = file_name.to_lowercase();
    let enabled = lower.ends_with(".jar") && !lower.ends_with(".disabled");
    let path = dir.join(file_name);

    let mut mod_id = None;
    let mut display_name = None;
    let mut version = None;
    let mut loader_hint = "unknown".to_string();

    if let Ok(file) = fs::File::open(&path) {
        if let Ok(mut archive) = zip::ZipArchive::new(file) {
            if let Some(text) = read_zip_entry_string(&mut archive, "fabric.mod.json") {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    loader_hint = "fabric".to_string();
                    mod_id = v["id"].as_str().map(String::from);
                    display_name = v["name"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    version = json_version(&v["version"]);
                }
            } else if let Some(text) = read_zip_entry_string(&mut archive, "META-INF/mods.toml") {
                loader_hint = "forge".to_string();
                let (id, name, ver) = parse_forge_mods_toml(&text);
                mod_id = id;
                display_name = name;
                version = ver;
            }
        }
    }

    let fallback = clean_mod_display_name(file_name);
    ModEntry {
        file_name: file_name.to_string(),
        name: display_name.unwrap_or_else(|| fallback.clone()),
        mod_id,
        version,
        enabled,
        size: meta.len(),
        modified_at: modified_secs(meta),
        loader_hint,
    }
}

pub(crate) fn list_mods_at(game_dir: &Path) -> Result<Vec<ModEntry>, String> {
    let mods_dir = game_dir.join(MODS_SUBDIR);
    if !mods_dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&mods_dir)
        .map_err(|e| format!("读取模组目录失败 {}: {}", mods_dir.display(), e))?;
    let mut mods = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() || ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let lower = name.to_lowercase();
        if !(lower.ends_with(".jar") || lower.ends_with(".jar.disabled")) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            mods.push(read_mod_entry(&mods_dir, &name, &meta));
        }
    }
    mods.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(mods)
}

fn is_mod_file_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".jar") || lower.ends_with(".jar.disabled")
}

pub(crate) fn set_mod_enabled_at(
    game_dir: &Path,
    file_name: &str,
    enabled: bool,
) -> Result<(), String> {
    validate_entry_name(file_name)?;
    if !is_mod_file_name(file_name) {
        return Err(format!("不是有效的模组文件: {}", file_name));
    }
    let mods_dir = game_dir.join(MODS_SUBDIR);
    let src = mods_dir.join(file_name);
    if !src.is_file() {
        return Err(format!("模组文件不存在: {}", file_name));
    }

    let new_name = if enabled {
        if file_name.to_lowercase().ends_with(".disabled") {
            file_name[..file_name.len() - ".disabled".len()].to_string()
        } else {
            file_name.to_string()
        }
    } else if file_name.to_lowercase().ends_with(".disabled") {
        file_name.to_string()
    } else {
        format!("{}.disabled", file_name)
    };

    if new_name == file_name {
        return Ok(());
    }
    let dst = mods_dir.join(&new_name);
    if dst.exists() {
        return Err(format!("目标模组文件已存在，无法切换: {}", new_name));
    }
    fs::rename(&src, &dst).map_err(|e| format!("重命名模组失败: {}", e))
}

pub(crate) fn delete_mod_at(game_dir: &Path, file_name: &str) -> Result<(), String> {
    validate_entry_name(file_name)?;
    if !is_mod_file_name(file_name) {
        return Err(format!("拒绝删除非模组文件: {}", file_name));
    }
    let path = game_dir.join(MODS_SUBDIR).join(file_name);
    if !path.is_file() {
        return Err(format!("模组文件不存在: {}", file_name));
    }
    fs::remove_file(&path).map_err(|e| format!("删除模组失败: {}", e))
}

fn import_mods_at(game_dir: &Path, source_paths: &[PathBuf]) -> Result<ImportSummary, String> {
    let mods_dir = game_dir.join(MODS_SUBDIR);
    fs::create_dir_all(&mods_dir).map_err(|e| format!("创建模组目录失败: {}", e))?;
    let mut summary = ImportSummary { imported: 0, skipped: Vec::new() };

    for src in source_paths {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if validate_entry_name(&name).is_err() || !name.to_lowercase().ends_with(".jar") {
            summary.skipped.push(format!("{}（仅支持 .jar 文件）", name));
            continue;
        }
        if !src.is_file() {
            summary.skipped.push(format!("{}（文件不存在）", name));
            continue;
        }
        let dst = mods_dir.join(&name);
        if dst.exists() || mods_dir.join(format!("{}.disabled", name)).exists() {
            summary.skipped.push(format!("{}（同名模组已存在）", name));
            continue;
        }
        match fs::copy(src, &dst) {
            Ok(_) => summary.imported += 1,
            Err(e) => summary.skipped.push(format!("{}（复制失败: {}）", name, e)),
        }
    }
    Ok(summary)
}

fn parse_option_list(line: &str) -> Vec<String> {
    let value_part = line.split_once(':').map(|(_, v)| v).unwrap_or(line).trim();
    let Some(start) = value_part.find('[') else {
        return Vec::new();
    };
    let Some(end) = value_part.rfind(']') else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    let inner = &value_part[start + 1..end];
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in inner.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == ',' {
            tokens.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    let last = cur.trim().to_string();
    if !last.is_empty() {
        tokens.push(last);
    }
    tokens.retain(|t| !t.is_empty());
    tokens
}

fn serialize_option_list(tokens: &[String]) -> String {
    let items: Vec<String> = tokens
        .iter()
        .map(|t| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect();
    format!("[{}]", items.join(","))
}

pub(crate) fn update_resource_packs_text(
    text: &str,
    file_name: &str,
    enabled: bool,
) -> String {
    let sep = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let target = format!("file/{}", file_name);
    let mut lines: Vec<String> = text.split(sep).map(str::to_string).collect();
    let mut found_idx = None;

    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("resourcePacks:") {
            found_idx = Some(i);
            break;
        }
    }

    match found_idx {
        Some(i) => {
            let mut tokens = parse_option_list(&lines[i]);
            tokens.retain(|t| t != &target && t != file_name);
            if enabled {
                tokens.push(target);
            }
            lines[i] = format!("resourcePacks:{}", serialize_option_list(&tokens));
        }
        None => {
            if !enabled {
                return text.to_string();
            }
            let new_line = format!("resourcePacks:{}", serialize_option_list(&[target]));
            if lines.len() == 1 && lines[0].is_empty() {
                lines[0] = new_line;
            } else if lines.last().map(|l| l.is_empty()).unwrap_or(false) {
                lines.insert(lines.len() - 1, new_line);
            } else {
                lines.push(new_line);
            }
        }
    }
    lines.join(sep)
}

fn read_enabled_resource_packs(game_dir: &Path) -> Vec<String> {
    let options_path = game_dir.join("options.txt");
    let Ok(text) = fs::read_to_string(&options_path) else {
        return Vec::new();
    };
    for line in text.lines() {
        if line.trim_start().starts_with("resourcePacks:") {
            return parse_option_list(line);
        }
    }
    Vec::new()
}

fn write_enabled_resource_packs(game_dir: &Path, tokens_text: &str) -> Result<(), String> {
    write_text_atomic(&game_dir.join("options.txt"), tokens_text)
}

pub(crate) fn list_resource_packs_at(game_dir: &Path) -> Result<Vec<ResourcePackEntry>, String> {
    let packs_dir = game_dir.join(RESOURCE_PACKS_SUBDIR);
    let enabled_list = read_enabled_resource_packs(game_dir);
    if !packs_dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&packs_dir)
        .map_err(|e| format!("读取材质包目录失败 {}: {}", packs_dir.display(), e))?;
    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.starts_with('.') {
            continue;
        }
        let is_zip = ft.is_file() && file_name.to_lowercase().ends_with(".zip");
        let is_dir = ft.is_dir() && !file_name.eq_ignore_ascii_case("saves");
        if !(is_zip || is_dir) {
            continue;
        }
        let token = format!("file/{}", file_name);
        let enabled = enabled_list.iter().any(|t| t == &token || t == &file_name);
        let size = if is_zip {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        } else {
            dir_size_bytes(&entry.path())
        };
        let modified_at = entry.metadata().ok().and_then(|m| modified_secs(&m));
        let name = if is_zip && file_name.len() > 4 {
            file_name[..file_name.len() - 4].to_string()
        } else {
            file_name.clone()
        };
        packs.push(ResourcePackEntry {
            file_name,
            name,
            kind: if is_zip { "zip".to_string() } else { "folder".to_string() },
            enabled,
            size,
            modified_at,
        });
    }
    packs.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(packs)
}

pub(crate) fn set_resource_pack_enabled_at(
    game_dir: &Path,
    file_name: &str,
    enabled: bool,
) -> Result<(), String> {
    validate_entry_name(file_name)?;
    let pack_path = game_dir.join(RESOURCE_PACKS_SUBDIR).join(file_name);
    if !pack_path.exists() {
        return Err(format!("材质包不存在: {}", file_name));
    }
    let is_valid = (pack_path.is_file() && file_name.to_lowercase().ends_with(".zip")) || pack_path.is_dir();
    if !is_valid {
        return Err(format!("不支持的材质包类型: {}", file_name));
    }

    let options_path = game_dir.join("options.txt");
    let original = fs::read_to_string(&options_path).unwrap_or_default();
    let updated = update_resource_packs_text(&original, file_name, enabled);
    if updated != original || (!options_path.exists() && !updated.is_empty()) {
        write_enabled_resource_packs(game_dir, &updated)?;
    }
    Ok(())
}

pub(crate) fn delete_resource_pack_at(game_dir: &Path, file_name: &str) -> Result<(), String> {
    validate_entry_name(file_name)?;
    let pack_path = game_dir.join(RESOURCE_PACKS_SUBDIR).join(file_name);
    if pack_path.is_dir() {
        fs::remove_dir_all(&pack_path).map_err(|e| format!("删除材质包目录失败: {}", e))?;
    } else if pack_path.is_file() {
        if !file_name.to_lowercase().ends_with(".zip") {
            return Err(format!("拒绝删除非材质包文件: {}", file_name));
        }
        fs::remove_file(&pack_path).map_err(|e| format!("删除材质包失败: {}", e))?;
    } else {
        return Err(format!("材质包不存在: {}", file_name));
    }

    let options_path = game_dir.join("options.txt");
    if let Ok(original) = fs::read_to_string(&options_path) {
        let updated = update_resource_packs_text(&original, file_name, false);
        if updated != original {
            write_text_atomic(&options_path, &updated)?;
        }
    }
    Ok(())
}

fn import_resource_packs_at(game_dir: &Path, source_paths: &[PathBuf]) -> Result<ImportSummary, String> {
    let packs_dir = game_dir.join(RESOURCE_PACKS_SUBDIR);
    fs::create_dir_all(&packs_dir).map_err(|e| format!("创建材质包目录失败: {}", e))?;
    let mut summary = ImportSummary { imported: 0, skipped: Vec::new() };

    for src in source_paths {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let is_zip = src.is_file() && name.to_lowercase().ends_with(".zip");
        let is_dir = src.is_dir() && !src.is_symlink();
        if validate_entry_name(&name).is_err() || !(is_zip || is_dir) {
            summary.skipped.push(format!("{}（仅支持 .zip 或文件夹）", name));
            continue;
        }
        let dst = packs_dir.join(&name);
        if dst.exists() {
            summary.skipped.push(format!("{}（同名材质包已存在）", name));
            continue;
        }
        let res = if is_zip {
            fs::copy(src, &dst).map(|_| ()).map_err(|e| format!("复制失败: {}", e))
        } else {
            copy_dir_recursive(src, &dst)
        };
        match res {
            Ok(_) => summary.imported += 1,
            Err(e) => {
                let _ = if dst.is_dir() { fs::remove_dir_all(&dst) } else { fs::remove_file(&dst) };
                summary.skipped.push(format!("{}（{}）", name, e));
            }
        }
    }
    Ok(summary)
}

pub(crate) fn list_worlds_at(game_dir: &Path) -> Result<Vec<WorldEntry>, String> {
    let saves_dir = game_dir.join(SAVES_SUBDIR);
    if !saves_dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&saves_dir)
        .map_err(|e| format!("读取世界目录失败 {}: {}", saves_dir.display(), e))?;
    let mut worlds = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().to_string();
        if folder.starts_with('.') {
            continue;
        }
        let world_dir = entry.path();
        if !world_dir.join("level.dat").is_file() {
            continue;
        }
        let icon_path = world_dir.join("icon.png");
        let icon_data_url = fs::metadata(&icon_path)
            .ok()
            .filter(|m| m.len() <= MAX_ICON_BYTES)
            .and_then(|_| fs::read(&icon_path).ok())
            .map(|bytes| {
                format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(bytes)
                )
            });
        let modified_at = fs::metadata(world_dir.join("level.dat"))
            .ok()
            .and_then(|m| modified_secs(&m))
            .or_else(|| entry.metadata().ok().and_then(|m| modified_secs(&m)));
        let is_running = world_dir.join("session.lock").is_file();
        let size_bytes = dir_size_bytes(&world_dir);
        worlds.push(WorldEntry {
            name: folder.clone(),
            folder_name: folder,
            size_bytes,
            modified_at,
            is_running,
            icon_data_url,
        });
    }
    worlds.sort_by(|a, b| b.modified_at.unwrap_or(0).cmp(&a.modified_at.unwrap_or(0)));
    Ok(worlds)
}

fn collect_world_files(world_dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![world_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if let Ok(ft) = entry.file_type() {
                    if ft.is_symlink() {
                        continue;
                    }
                    if ft.is_dir() {
                        stack.push(entry.path());
                    } else if ft.is_file() {
                        files.push(entry.path());
                    }
                }
            }
        }
    }
    files.sort();
    files
}

pub(crate) fn create_world_backup_zip(world_dir: &Path, zip_path: &Path) -> Result<u64, String> {
    if !world_dir.is_dir() {
        return Err(format!("世界目录不存在: {}", world_dir.display()));
    }
    let folder_label = world_dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "world".to_string());
    if let Some(parent) = zip_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建备份目录失败: {}", e))?;
    }

    let part_path = zip_path.with_extension("zip.part");
    let write_result = (|| -> Result<(), String> {
        let file = fs::File::create(&part_path).map_err(|e| format!("创建备份临时文件失败: {}", e))?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        let files = collect_world_files(world_dir);
        for path in files {
            let rel = path
                .strip_prefix(world_dir)
                .map_err(|e| format!("计算相对路径失败: {}", e))?;
            let rel_str = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            let zip_name = format!("{}/{}", folder_label, rel_str);
            zip.start_file(zip_name, options)
                .map_err(|e| format!("写入 zip 条目失败: {}", e))?;
            let mut f = fs::File::open(&path).map_err(|e| format!("读取世界文件失败: {}", e))?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = f.read(&mut buf).map_err(|e| format!("读取文件流失败: {}", e))?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n]).map_err(|e| format!("压缩写入失败: {}", e))?;
            }
        }

        let inner_file = zip.finish().map_err(|e| format!("完成 zip 压缩失败: {}", e))?;
        inner_file.sync_all().map_err(|e| format!("刷写备份文件失败: {}", e))?;
        Ok(())
    })();

    if let Err(e) = write_result {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    if zip_path.exists() {
        fs::remove_file(zip_path).map_err(|e| format!("替换旧备份失败: {}", e))?;
    }
    fs::rename(&part_path, zip_path).map_err(|e| format!("重命名备份文件失败: {}", e))?;
    fs::metadata(zip_path)
        .map(|m| m.len())
        .map_err(|e| format!("读取备份大小失败: {}", e))
}

fn backup_world_at(game_dir: &Path, folder_name: &str) -> Result<WorldBackupInfo, String> {
    validate_entry_name(folder_name)?;
    let world_dir = game_dir.join(SAVES_SUBDIR).join(folder_name);
    if !world_dir.is_dir() || !world_dir.join("level.dat").is_file() {
        return Err(format!("不是有效的世界目录: {}", folder_name));
    }
    if world_dir.join("session.lock").is_file() {
        return Err("世界正在被游戏占用（存在 session.lock），请退出该世界后再备份".to_string());
    }
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let backup_file_name = format!("{}_{}.zip", folder_name, stamp);
    let zip_path = game_dir.join(BACKUPS_SUBDIR).join(&backup_file_name);
    let size_bytes = create_world_backup_zip(&world_dir, &zip_path)?;
    Ok(WorldBackupInfo {
        file_name: backup_file_name,
        backup_path: zip_path.to_string_lossy().to_string(),
        size_bytes,
    })
}

pub(crate) fn delete_world_at(game_dir: &Path, folder_name: &str) -> Result<(), String> {
    validate_entry_name(folder_name)?;
    let world_dir = game_dir.join(SAVES_SUBDIR).join(folder_name);
    if !world_dir.is_dir() || !world_dir.join("level.dat").is_file() {
        return Err(format!("拒绝删除非世界目录: {}", folder_name));
    }
    if world_dir.join("session.lock").is_file() {
        return Err("世界正在被游戏占用（存在 session.lock），请退出该世界后再删除".to_string());
    }
    fs::remove_dir_all(&world_dir).map_err(|e| format!("删除世界失败: {}", e))
}

async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("后台任务执行失败: {}", e))?
}

#[tauri::command]
pub async fn list_game_mods(
    game_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ModEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || list_mods_at(&resolve_game_dir(&ctx, &game_name)?)).await
}

#[tauri::command]
pub async fn set_game_mod_enabled(
    game_name: String,
    file_name: String,
    enabled: bool,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ModEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        set_mod_enabled_at(&dir, &file_name, enabled)?;
        list_mods_at(&dir)
    })
    .await
}

#[tauri::command]
pub async fn import_game_mods(
    game_name: String,
    source_paths: Vec<String>,
    app_context: State<'_, AppContext>,
) -> Result<ImportSummary, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        let paths: Vec<PathBuf> = source_paths.into_iter().map(PathBuf::from).collect();
        import_mods_at(&dir, &paths)
    })
    .await
}

#[tauri::command]
pub async fn delete_game_mod(
    game_name: String,
    file_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ModEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        delete_mod_at(&dir, &file_name)?;
        list_mods_at(&dir)
    })
    .await
}

#[tauri::command]
pub async fn list_resource_packs(
    game_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ResourcePackEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || list_resource_packs_at(&resolve_game_dir(&ctx, &game_name)?)).await
}

#[tauri::command]
pub async fn set_resource_pack_enabled(
    game_name: String,
    file_name: String,
    enabled: bool,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ResourcePackEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        set_resource_pack_enabled_at(&dir, &file_name, enabled)?;
        list_resource_packs_at(&dir)
    })
    .await
}

#[tauri::command]
pub async fn import_resource_packs(
    game_name: String,
    source_paths: Vec<String>,
    app_context: State<'_, AppContext>,
) -> Result<ImportSummary, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        let paths: Vec<PathBuf> = source_paths.into_iter().map(PathBuf::from).collect();
        import_resource_packs_at(&dir, &paths)
    })
    .await
}

#[tauri::command]
pub async fn delete_resource_pack(
    game_name: String,
    file_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<ResourcePackEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        delete_resource_pack_at(&dir, &file_name)?;
        list_resource_packs_at(&dir)
    })
    .await
}

#[tauri::command]
pub async fn list_game_worlds(
    game_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<WorldEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || list_worlds_at(&resolve_game_dir(&ctx, &game_name)?)).await
}

#[tauri::command]
pub async fn backup_game_world(
    game_name: String,
    folder_name: String,
    app_context: State<'_, AppContext>,
) -> Result<WorldBackupInfo, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || backup_world_at(&resolve_game_dir(&ctx, &game_name)?, &folder_name)).await
}

#[tauri::command]
pub async fn delete_game_world(
    game_name: String,
    folder_name: String,
    app_context: State<'_, AppContext>,
) -> Result<Vec<WorldEntry>, String> {
    let ctx = app_context.inner().clone();
    run_blocking(move || {
        let dir = resolve_game_dir(&ctx, &game_name)?;
        delete_world_at(&dir, &folder_name)?;
        list_worlds_at(&dir)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_game_dir(tag: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("wecraft-content-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&base);
        let game_dir = base.join("versions/test-game");
        fs::create_dir_all(&game_dir).unwrap();
        game_dir
    }

    fn make_jar(path: &Path, entries: &[(&str, &str)]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, content) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn rejects_path_traversal_and_reserved_chars() {
        for bad in ["../x.jar", "..", "a/b.jar", "a\\b.jar", "", " leading.jar", "x?.jar"] {
            assert!(validate_entry_name(bad).is_err(), "应拒绝: {}", bad);
        }
        assert!(validate_entry_name("我的世界 (1)").is_ok());
        assert!(validate_entry_name("sodium-0.6.0.jar").is_ok());
    }

    #[test]
    fn mods_list_extracts_fabric_and_forge_metadata() {
        let dir = temp_game_dir("mods-meta");
        let mods = dir.join("mods");
        make_jar(
            &mods.join("sodium.jar"),
            &[("fabric.mod.json", r#"{"schemaVersion":1,"id":"sodium","name":"Sodium","version":"0.6.0"}"#)],
        );
        make_jar(
            &mods.join("jei.jar.disabled"),
            &[("META-INF/mods.toml", "modLoader=\"javafml\"\n[[mods]]\nmodId=\"jei\"\nversion=\"15.0\"\ndisplayName=\"Just Enough Items\"\n\n[[mods]]\nmodId=\"other\"")],
        );
        make_jar(&mods.join("ver-placeholder.jar"), &[("META-INF/mods.toml", "[[mods]]\nmodId=\"ph\"\nversion=\"${file.jarVersion}\"")]);
        fs::write(mods.join("readme.txt"), b"ignore me").unwrap();

        let list = list_mods_at(&dir).unwrap();
        assert_eq!(list.len(), 3);
        let sodium = list.iter().find(|m| m.file_name == "sodium.jar").unwrap();
        assert_eq!(sodium.name, "Sodium");
        assert_eq!(sodium.mod_id.as_deref(), Some("sodium"));
        assert_eq!(sodium.version.as_deref(), Some("0.6.0"));
        assert_eq!(sodium.loader_hint, "fabric");
        assert!(sodium.enabled);

        let jei = list.iter().find(|m| m.file_name == "jei.jar.disabled").unwrap();
        assert_eq!(jei.name, "Just Enough Items");
        assert_eq!(jei.mod_id.as_deref(), Some("jei"));
        assert_eq!(jei.version.as_deref(), Some("15.0"));
        assert!(!jei.enabled);

        let ph = list.iter().find(|m| m.file_name == "ver-placeholder.jar").unwrap();
        assert_eq!(ph.version, None);
        let _ = fs::remove_dir_all(dir.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn mod_toggle_rename_and_collision_rules() {
        let dir = temp_game_dir("mods-toggle");
        let mods = dir.join("mods");
        make_jar(&mods.join("a.jar"), &[]);
        assert!(set_mod_enabled_at(&dir, "a.jar", false).is_ok());
        assert!(!mods.join("a.jar").exists());
        assert!(mods.join("a.jar.disabled").exists());
        assert!(set_mod_enabled_at(&dir, "a.jar.disabled", false).is_ok());
        assert!(set_mod_enabled_at(&dir, "a.jar.disabled", true).is_ok());
        assert!(mods.join("a.jar").exists());

        make_jar(&mods.join("b.jar"), &[]);
        make_jar(&mods.join("b.jar.disabled"), &[]);
        assert!(set_mod_enabled_at(&dir, "b.jar.disabled", true).is_err());
        assert!(mods.join("b.jar.disabled").exists());
        assert!(mods.join("b.jar").exists());

        assert!(delete_mod_at(&dir, "../a.jar").is_err());
        assert!(delete_mod_at(&dir, "a.jar").is_ok());
        assert!(!mods.join("a.jar").exists());
    }

    #[test]
    fn mod_import_copies_jars_and_skips_conflicts() {
        let dir = temp_game_dir("mods-import");
        let external = dir.parent().unwrap().join("external");
        make_jar(&external.join("one.jar"), &[]);
        make_jar(&external.join("two.jar"), &[]);
        fs::write(external.join("notes.txt"), b"no").unwrap();
        make_jar(&dir.join("mods/one.jar"), &[]);

        let summary = import_mods_at(
            &dir,
            &[
                external.join("one.jar"),
                external.join("two.jar"),
                external.join("notes.txt"),
            ],
        )
        .unwrap();
        assert_eq!(summary.imported, 1);
        assert_eq!(summary.skipped.len(), 2);
        assert!(dir.join("mods/two.jar").is_file());
    }

    #[test]
    fn options_txt_roundtrip_preserves_lines_and_crlf() {
        let text = "fov:90\r\nresourcePacks:[\"vanilla\",\"file/Old.zip\",\"programmer_art\"]\r\ngamma:1.0\r\n";
        let enabled = update_resource_packs_text(text, "Faithful.zip", true);
        assert!(enabled.contains("fov:90\r\n"));
        assert!(enabled.contains("gamma:1.0\r\n"));
        assert!(enabled.ends_with("\r\n"));
        assert!(enabled.contains("file/Old.zip"));
        assert!(enabled.contains("programmer_art"));

        let disabled = update_resource_packs_text(&enabled, "Old.zip", false);
        assert!(!disabled.contains("file/Old.zip"));
        assert!(disabled.contains("file/Faithful.zip"));

        let no_line = update_resource_packs_text("gamma:0.5\n", "New Pack.zip", true);
        assert!(no_line.starts_with("gamma:0.5\n"));
        assert!(no_line.contains("resourcePacks:[\"file/New Pack.zip\"]"));

        let no_trailing_nl = update_resource_packs_text("gamma:0.5", "New Pack.zip", true);
        assert_eq!(no_trailing_nl, "gamma:0.5\nresourcePacks:[\"file/New Pack.zip\"]");
    }

    #[test]
    fn resource_pack_toggle_delete_and_import_sync_options() {
        let dir = temp_game_dir("packs");
        fs::write(dir.join("options.txt"), "gamma:0.5\nresourcePacks:[\"vanilla\"]\n").unwrap();
        let packs = dir.join("resourcepacks");
        fs::create_dir_all(&packs).unwrap();
        fs::write(packs.join("rp.zip"), b"zipbytes").unwrap();
        fs::create_dir_all(packs.join("folder-pack")).unwrap();
        fs::write(packs.join("folder-pack/pack.mcmeta"), b"{}").unwrap();
        fs::write(packs.join("ignored.txt"), b"no").unwrap();

        let initial = list_resource_packs_at(&dir).unwrap();
        assert_eq!(initial.len(), 2);
        assert!(initial.iter().all(|p| !p.enabled));

        set_resource_pack_enabled_at(&dir, "rp.zip", true).unwrap();
        let after = list_resource_packs_at(&dir).unwrap();
        assert!(after.iter().find(|p| p.file_name == "rp.zip").unwrap().enabled);

        set_resource_pack_enabled_at(&dir, "folder-pack", true).unwrap();
        let both = list_resource_packs_at(&dir).unwrap();
        assert_eq!(both.iter().filter(|p| p.enabled).count(), 2);

        delete_resource_pack_at(&dir, "rp.zip").unwrap();
        let remaining = list_resource_packs_at(&dir).unwrap();
        assert_eq!(remaining.len(), 1);
        assert!(!fs::read_to_string(dir.join("options.txt")).unwrap().contains("file/rp.zip"));

        let external = dir.parent().unwrap().join("pack-source");
        make_jar(&external.join("newpack.zip"), &[("pack.mcmeta", "{}")]);
        let summary = import_resource_packs_at(&dir, &[external.join("newpack.zip")]).unwrap();
        assert_eq!(summary.imported, 1);
        assert!(dir.join("resourcepacks/newpack.zip").is_file());
    }

    #[test]
    fn worlds_list_icon_running_and_backup_zip() {
        let dir = temp_game_dir("worlds");
        let w1 = dir.join("saves/生存世界");
        fs::create_dir_all(w1.join("region")).unwrap();
        fs::write(w1.join("level.dat"), b"level-bytes").unwrap();
        fs::write(w1.join("region/r.0.0.mca"), b"region-data").unwrap();
        fs::write(w1.join("icon.png"), b"fake-png-bytes").unwrap();
        fs::create_dir_all(dir.join("saves/not-a-world")).unwrap();

        let worlds = list_worlds_at(&dir).unwrap();
        assert_eq!(worlds.len(), 1);
        assert_eq!(worlds[0].folder_name, "生存世界");
        assert_eq!(worlds[0].name, "生存世界");
        assert!(!worlds[0].is_running);
        assert!(worlds[0].icon_data_url.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(worlds[0].size_bytes > 0);

        let info = backup_world_at(&dir, "生存世界").unwrap();
        assert!(info.size_bytes > 0);
        assert!(info.file_name.ends_with(".zip"));
        let zip_file = fs::File::open(&info.backup_path).unwrap();
        let mut archive = zip::ZipArchive::new(zip_file).unwrap();
        let mut names = Vec::new();
        for i in 0..archive.len() {
            names.push(archive.by_index(i).unwrap().name().to_string());
        }
        assert!(names.contains(&"生存世界/level.dat".to_string()), "zip 条目: {:?}", names);
        assert!(names.contains(&"生存世界/region/r.0.0.mca".to_string()));

        fs::write(w1.join("session.lock"), b"lock").unwrap();
        assert!(backup_world_at(&dir, "生存世界").is_err());
        assert!(delete_world_at(&dir, "生存世界").is_err());
        fs::remove_file(w1.join("session.lock")).unwrap();

        assert!(delete_world_at(&dir, "not-a-world").is_err());
        assert!(delete_world_at(&dir, "../level.dat").is_err());
        assert!(delete_world_at(&dir, "生存世界").is_ok());
        assert!(!w1.exists());
    }
}
