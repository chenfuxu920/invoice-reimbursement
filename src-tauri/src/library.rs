//! 文件库（Library）：把用户「收进来」的原始文件长期存住。
//!
//! ## 为什么要有这一层
//!
//! 之前是「选文件 → 立刻解析 → 结果只在内存里」，关掉 App 就全没了，而且回答不了
//! 「我到底收过哪些文件」。文件库把原始文件落到**应用私有数据目录**（不是 cacheDir，
//! cache 会被系统清），并记一份 `index.json`，于是：
//!
//! - 分享 / 选择 / 拖拽进来的文件都是**先入库**，收集与解析解耦；
//! - 重启 App 后文件还在，可批量导出原始文件、可重新解析；
//! - 前端能按类型 / 来源 / 时间筛选。
//!
//! ## 存储布局
//!
//! ```text
//! <app_data_dir>/
//!   library/
//!     index.json                       ← 文件元数据（本模块维护）
//!     blobs/<sha256 前 16 位>/<原文件名>  ← 文件本体
//!   state.json                         ← 业务状态快照（见 state.rs）
//! ```
//!
//! 目录名用**内容哈希**：同一份文件被分享多次、改名、放在不同目录，都只存一份。
//! 文件名保留原样（`<hash>` 目录已经隔离了重名），这样 UI 和批量导出都是用户认得的名字。
//!
//! ## 职责边界
//!
//! 本模块只管「文件在不在」：id / 名字 / 路径 / 大小 / 哈希 / 类型 / 入库时间 / 来源。
//! **解析状态、发票内容、匹配结果属于业务状态**，由前端维护并落到 `state.json`
//! （见 `state.rs`）—— 这样「删了文件」和「解析失败」是两个互相独立的概念。

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tauri::Manager;

use crate::platform;

/// 支持的扩展名（与前端 `ACCEPT_TICKETS` 保持一致）
const ALLOWED_EXT: &[&str] = &[
    "pdf", "ofd", "xml", "xlsx", "xls", "csv", "jpg", "jpeg", "png", "bmp", "tif", "tiff", "webp",
];

/// 账单类扩展名：Excel/CSV 走账单解析，其余走发票解析
const BILL_EXT: &[&str] = &["xlsx", "xls", "csv"];

/// 内容哈希取前多少个十六进制字符当目录名（16 字符 = 64 bit，几千份文件不会碰撞）
const HASH_DIR_LEN: usize = 16;

/// 文件库中的一份原始文件
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFile {
    /// 稳定 id，等于内容哈希 —— 天然去重
    pub id: String,
    /// 原文件名（UI 展示、批量导出用）
    pub name: String,
    /// 文件本体绝对路径
    pub path: String,
    /// 字节数
    pub size: u64,
    /// 内容哈希（与 id 相同，单独留字段便于前端阅读）
    pub hash: String,
    /// invoice | bill —— 按扩展名初判，前端可再修正
    pub kind: String,
    /// 入库时间（毫秒时间戳）
    pub added_at: i64,
    /// share | picker | directory | drop | unknown
    pub source: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryIndex {
    #[serde(default)]
    files: Vec<LibraryFile>,
}

/// 一次入库的结果
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    /// 新增的文件
    pub added: Vec<LibraryFile>,
    /// 库里已有（内容相同）而复用的文件
    pub existing: Vec<LibraryFile>,
    /// 跳过的项（不支持的扩展名 / 读不了），带原因
    pub skipped: Vec<String>,
}

// ---------------------------------------------------------------- 路径

fn library_root(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法定位应用数据目录: {}", e))?;
    let dir = base.join("library");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建文件库目录({}): {}", dir.display(), e))?;
    Ok(dir)
}

fn blobs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = library_root(app)?.join("blobs");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建文件库存储目录({}): {}", dir.display(), e))?;
    Ok(dir)
}

fn index_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(library_root(app)?.join("index.json"))
}

// ---------------------------------------------------------------- 索引读写

fn load_index(app: &AppHandle) -> LibraryIndex {
    let Ok(path) = index_path(app) else {
        return LibraryIndex::default();
    };
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 原子写索引：先写 `.tmp` 再 rename，避免进程被杀时留下半个 JSON 把整个库读废。
fn save_index(app: &AppHandle, index: &LibraryIndex) -> Result<(), String> {
    let path = index_path(app)?;
    let json = serde_json::to_string_pretty(index)
        .map_err(|e| format!("序列化文件库索引失败: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("写入文件库索引失败: {}", e))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("替换文件库索引失败: {}", e))
}

// ---------------------------------------------------------------- 对外接口

/// 列出文件库（新的在前）。实体已被外部删掉的条目会被剔除，避免 UI 出现点不开的死条目。
pub fn list(app: &AppHandle) -> Vec<LibraryFile> {
    let mut files = load_index(app).files;
    files.retain(|f| Path::new(&f.path).is_file());
    files.sort_by(|a, b| b.added_at.cmp(&a.added_at));
    files
}

/// 把一批路径收进文件库。
///
/// 路径可以是文件也可以是目录（目录会递归展开）。内容相同的文件只存一份，
/// 已在库里的会被放进 `existing` 而不是重复复制。
pub fn add_paths(app: &AppHandle, paths: Vec<String>, source: &str) -> Result<AddResult, String> {
    let blobs = blobs_dir(app)?;
    // 缓存目录下的文件是「分享 / 选择器」的中转副本，入库后就没用了（末尾统一删）
    let cache_root = app.path().app_cache_dir().ok();
    let mut index = load_index(app);
    let mut result = AddResult::default();

    // 先把目录展开成文件列表
    let mut candidates: Vec<PathBuf> = Vec::new();
    for raw in &paths {
        let p = Path::new(raw);
        if p.is_dir() {
            candidates.extend(crate::collect_files_recursive(p));
        } else if p.is_file() {
            candidates.push(p.to_path_buf());
        } else {
            result.skipped.push(format!("{}（路径不存在）", raw));
        }
    }

    for src in candidates {
        ingest_one(&blobs, &mut index, &mut result, &src, source);
        // 中转副本入库后就删掉，否则 cacheDir 里会留一份永远没人用的拷贝
        if let Some(cache) = cache_root.as_ref() {
            if src.starts_with(cache) {
                let _ = std::fs::remove_file(&src);
            }
        }
    }

    if !result.added.is_empty() {
        save_index(app, &index)?;
    }
    Ok(result)
}

/// 处理单个文件：按内容哈希去重后复制进存储目录。失败只记进 `skipped`，不影响同批其它文件。
fn ingest_one(
    blobs: &Path,
    index: &mut LibraryIndex,
    result: &mut AddResult,
    src: &Path,
    source: &str,
) {
    let raw_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !ALLOWED_EXT.contains(&ext.as_str()) {
        result.skipped.push(format!("{}（不支持的类型）", raw_name));
        return;
    }

    let (hash, size) = match sha256_file(src) {
        Ok(v) => v,
        Err(e) => {
            result.skipped.push(format!("{}（{}）", raw_name, e));
            return;
        }
    };

    // 同一份内容已经在库里 → 直接复用，不再复制
    if let Some(hit) = index.files.iter().find(|f| f.hash == hash).cloned() {
        if !result.existing.iter().any(|f| f.id == hit.id) {
            result.existing.push(hit);
        }
        return;
    }

    let safe_name = platform::sanitize_file_name(&raw_name);
    let dir = blobs.join(&hash);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        result
            .skipped
            .push(format!("{}（创建存储目录失败: {}）", raw_name, e));
        return;
    }
    let dst = dir.join(&safe_name);
    if let Err(e) = std::fs::copy(src, &dst) {
        result.skipped.push(format!("{}（复制失败: {}）", raw_name, e));
        return;
    }

    let file = LibraryFile {
        id: hash.clone(),
        name: safe_name,
        path: dst.to_string_lossy().to_string(),
        size,
        hash,
        kind: if BILL_EXT.contains(&ext.as_str()) {
            "bill"
        } else {
            "invoice"
        }
        .to_string(),
        added_at: chrono::Utc::now().timestamp_millis(),
        source: source.to_string(),
    };
    index.files.push(file.clone());
    result.added.push(file);
}

/// 从文件库删除（连文件本体一起删）。返回实际删除的条目数。
pub fn remove(app: &AppHandle, ids: Vec<String>) -> Result<usize, String> {
    let mut index = load_index(app);
    let id_set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut removed = 0usize;
    index.files.retain(|f| {
        if !id_set.contains(f.id.as_str()) {
            return true;
        }
        // 同内容只存一份，所以整个 hash 目录删掉即可
        if let Some(parent) = Path::new(&f.path).parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
        removed += 1;
        false
    });
    save_index(app, &index)?;
    Ok(removed)
}

/// 把选中的原始文件打包成 zip，写到导出目录。返回 (zip 绝对路径, 实际打包的文件数)。
pub fn export_zip(
    app: &AppHandle,
    ids: Vec<String>,
    zip_name: &str,
) -> Result<(String, usize), String> {
    let dir = platform::exports_dir(app)?;
    let path = dir.join(platform::sanitize_file_name(zip_name));
    let index = load_index(app);
    let id_set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let selected: Vec<&LibraryFile> = index
        .files
        .iter()
        .filter(|f| id_set.contains(f.id.as_str()))
        .collect();
    if selected.is_empty() {
        return Err("没有选中任何文件".to_string());
    }

    let file = std::fs::File::create(&path).map_err(|e| format!("创建压缩包失败: {}", e))?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut used: HashSet<String> = HashSet::new();
    let mut count = 0usize;
    for f in selected {
        if !Path::new(&f.path).is_file() {
            continue;
        }
        let entry = unique_entry_name(&f.name, &mut used);
        writer
            .start_file(entry, options)
            .map_err(|e| format!("写入压缩包条目失败: {}", e))?;
        let mut src =
            std::fs::File::open(&f.path).map_err(|e| format!("读取 {} 失败: {}", f.name, e))?;
        std::io::copy(&mut src, &mut writer).map_err(|e| format!("压缩 {} 失败: {}", f.name, e))?;
        count += 1;
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败: {}", e))?;

    if count == 0 {
        let _ = std::fs::remove_file(&path);
        return Err("选中文件的本体都已丢失，无法导出".to_string());
    }
    Ok((path.to_string_lossy().to_string(), count))
}

// ---------------------------------------------------------------- 内部工具

/// zip 里同名条目会互相覆盖：第二份起改名为 `名字(2).pdf`
///
/// 文件库批量导出与行程素材打包（`trip_materials.rs`）共用这一份实现，
/// 保证两处的重名规则一致。
pub(crate) fn unique_entry_name(name: &str, used: &mut HashSet<String>) -> String {
    if used.insert(name.to_string()) {
        return name.to_string();
    }
    let dot = name.rfind('.').filter(|i| *i > 0);
    let (stem, ext) = match dot {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    for n in 2..10_000 {
        let candidate = format!("{}({}){}", stem, n, ext);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    let fallback = format!("{}_{}{}", stem, chrono::Utc::now().timestamp_millis(), ext);
    used.insert(fallback.clone());
    fallback
}

/// 流式算 SHA-256，只取前 `HASH_DIR_LEN` 个十六进制字符当目录名。
fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("打开失败: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("读取失败: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let digest = hasher.finalize();
    let hex: String = digest
        .iter()
        .take(HASH_DIR_LEN / 2)
        .map(|b| format!("{:02x}", b))
        .collect();
    Ok((hex, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_entry_names_dedupe() {
        let mut used = HashSet::new();
        assert_eq!(unique_entry_name("发票.pdf", &mut used), "发票.pdf");
        assert_eq!(unique_entry_name("发票.pdf", &mut used), "发票(2).pdf");
        assert_eq!(unique_entry_name("发票.pdf", &mut used), "发票(3).pdf");
        assert_eq!(unique_entry_name("无后缀", &mut used), "无后缀");
        assert_eq!(unique_entry_name("无后缀", &mut used), "无后缀(2)");
    }

    #[test]
    fn hash_is_stable_for_same_content() {
        let dir = std::env::temp_dir().join(format!("lib_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.pdf");
        let b = dir.join("b.pdf");
        std::fs::write(&a, b"invoice-content").unwrap();
        std::fs::write(&b, b"invoice-content").unwrap();
        let (ha, sa) = sha256_file(&a).unwrap();
        let (hb, sb) = sha256_file(&b).unwrap();
        assert_eq!(ha, hb, "同内容不同名字应算出同一个哈希");
        assert_eq!(sa, sb);
        assert_eq!(ha.len(), HASH_DIR_LEN);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_keeps_name_readable() {
        // 入库落盘复用的是 platform::sanitize_file_name，这里只确认它没有把中文吃掉
        assert_eq!(
            platform::sanitize_file_name("成都博朗君悦 2566.55.pdf"),
            "成都博朗君悦 2566.55.pdf"
        );
    }
}
