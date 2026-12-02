//! 行程原始素材打包导出。
//!
//! ## 为什么要有这一层
//!
//! 「文件库」（`library.rs`）回答的是「我收过哪些文件」，但报销要交付的是「这趟出差的
//! 原始票据」。手机上的文件是一条一条进来的（微信分享、文件管理器「用其他应用打开」、
//! SAF 选目录），落进文件库后就丢掉了「属于哪趟行程」这个视角。
//!
//! 这里按前端给的「素材引用清单」把原件重新归拢成一个 zip：
//!
//! ```text
//! 行程原始素材_成都_20260506-20260515.zip
//!   ├ 素材清单.txt          ← 行程信息 + 逐文件归类 + 缺失说明
//!   ├ 发票/...
//!   ├ 行程单/...
//!   ├ 水单/...
//!   └ 账单/...
//! ```
//!
//! ## 为什么解析放后端
//!
//! 三类引用的确定性不一样：发票原件有绝对路径（通常就是文件库里的 blob 路径）；
//! 行程单**只有文件名**（`itinerary_file` 来自 `doc.file_name`）；水单可能指向已经被
//! 系统清掉的缓存。所以统一规则：
//!
//! 1. 给了路径且文件还在 → 直接用；
//! 2. 否则按文件名回文件库索引里找（同名取最新入库的那份）；
//! 3. 都没有 → 记进 `missing`，不编造空包。
//!
//! 前端因此不必关心这些差异，也不用在两套语言里各实现一遍。

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::library::{self, LibraryFile, unique_entry_name};
use crate::platform;

/// zip 内允许的分类目录（白名单：前端传什么都不会写到别的目录去）
const FOLDERS: &[&str] = &["发票", "行程单", "水单", "账单"];

/// 归不进白名单的条目落这里，避免直接丢文件
const FALLBACK_FOLDER: &str = "其他";

/// 包内清单文件名
const MANIFEST_NAME: &str = "素材清单.txt";

/// 一条素材引用（前端收集，见 `src/composables/tripMaterials.ts`）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialEntry {
    /// 已知绝对路径，可为空（行程单只有文件名）
    pub path: Option<String>,
    /// 文件名：zip 内条目名，也是回文件库按名解析的依据
    pub name: String,
    /// 分类目录
    pub folder: String,
}

/// 解析后的一条素材
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMaterial {
    pub folder: String,
    pub name: String,
    pub path: PathBuf,
}

/// 导出结果（前端 `TripMaterialsExportResult`）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripMaterialsExportResult {
    /// zip 绝对路径
    pub path: String,
    /// 实际打包的文件数（不含清单）
    pub count: usize,
    /// 没找到原件的条目（中文说明）
    pub missing: Vec<String>,
    /// Android 是否已弹分享面板；桌面恒为 false
    pub shared: bool,
}

// ---------------------------------------------------------------- 解析

/// 把引用清单解析成真实文件，并收集缺失项。
///
/// 纯函数（不碰 AppHandle / 磁盘写入），便于单测覆盖各种失效组合。
pub fn resolve_entries(
    entries: &[MaterialEntry],
    library: &[LibraryFile],
) -> (Vec<ResolvedMaterial>, Vec<String>) {
    let mut materials: Vec<ResolvedMaterial> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();

    for entry in entries {
        let name = platform::sanitize_file_name(&entry.name);
        let folder = normalize_folder(&entry.folder);

        // 1) 路径还在就直接用
        let found = entry
            .path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file());

        // 2) 路径失效 / 没给路径 → 按文件名回文件库找
        let found = found.or_else(|| lookup_library(library, &name));

        let Some(path) = found else {
            missing.push(format!("{}（原件不在文件库中）", name));
            continue;
        };

        // 3) 同一份文件被多个条目引用（发票原件与行程单指向同一个 PDF）时只打一次
        if !used.insert(path_key(&path)) {
            continue;
        }
        materials.push(ResolvedMaterial { folder, name, path });
    }

    (materials, missing)
}

fn normalize_folder(folder: &str) -> String {
    let folder = folder.trim();
    if FOLDERS.contains(&folder) {
        folder.to_string()
    } else {
        FALLBACK_FOLDER.to_string()
    }
}

/// 按文件名回文件库索引里找。`library::list` 已按入库时间倒序，同名取最新的那份。
fn lookup_library(library: &[LibraryFile], name: &str) -> Option<PathBuf> {
    library
        .iter()
        .find(|f| f.name == name)
        .or_else(|| library.iter().find(|f| f.name.eq_ignore_ascii_case(name)))
        .map(|f| PathBuf::from(&f.path))
        .filter(|p| p.is_file())
}

/// 路径去重键：Windows 路径大小写不敏感，分隔符统一成正斜杠
fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// 另存为对话框只做筛选提示，用户手输的名字可能没有 `.zip`；导出的是压缩包，
/// 补上后缀免得用户双击时认不出类型。
fn ensure_zip_extension(path: PathBuf) -> PathBuf {
    let is_zip = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if is_zip {
        path
    } else {
        let mut with_ext = path;
        with_ext.set_extension("zip");
        with_ext
    }
}

// ---------------------------------------------------------------- 清单

/// 生成包内清单文本：行程摘要 + 按目录分组 + 缺失说明。
pub fn build_manifest(title: &str, materials: &[ResolvedMaterial], missing: &[String]) -> String {
    let mut out = String::new();
    out.push_str("行程原始素材清单\n");
    out.push_str("========================================\n");
    if !title.trim().is_empty() {
        out.push_str(title.trim());
        out.push('\n');
    }
    out.push_str(&format!(
        "导出时间：{}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M")
    ));
    out.push_str(&format!("打包文件：{} 个\n", materials.len()));

    for folder in FOLDERS.iter().copied().chain(std::iter::once(FALLBACK_FOLDER)) {
        let items: Vec<&ResolvedMaterial> = materials.iter().filter(|m| m.folder == folder).collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("\n[{}]\n", folder));
        for item in items {
            out.push_str(&format!("  {}\n", item.name));
        }
    }

    if !missing.is_empty() {
        out.push_str("\n未打包（原件已不在文件库）：\n");
        for item in missing {
            out.push_str(&format!("  - {}\n", item));
        }
    }

    out
}

// ---------------------------------------------------------------- 打包

/// 把素材写进 zip，按分类目录组织；清单放顶层。返回实际写入的文件数。
pub fn write_zip(
    materials: &[ResolvedMaterial],
    manifest: &str,
    zip_path: &Path,
) -> Result<usize, String> {
    let file = std::fs::File::create(zip_path)
        .map_err(|e| format!("创建压缩包失败({}): {}", zip_path.display(), e))?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    writer
        .start_file(MANIFEST_NAME, options)
        .map_err(|e| format!("写入清单失败: {}", e))?;
    writer
        .write_all(manifest.as_bytes())
        .map_err(|e| format!("写入清单失败: {}", e))?;

    let mut count = 0usize;
    for folder in FOLDERS.iter().copied().chain(std::iter::once(FALLBACK_FOLDER)) {
        // 同名去重按目录各自独立：发票/a.pdf 与 账单/a.pdf 不冲突
        let mut used: HashSet<String> = HashSet::new();
        for material in materials.iter().filter(|m| m.folder == folder) {
            let entry_name = unique_entry_name(&material.name, &mut used);
            writer
                .start_file(format!("{}/{}", folder, entry_name), options)
                .map_err(|e| format!("写入压缩包条目失败({}): {}", entry_name, e))?;
            let mut src = std::fs::File::open(&material.path)
                .map_err(|e| format!("读取 {} 失败: {}", material.name, e))?;
            std::io::copy(&mut src, &mut writer)
                .map_err(|e| format!("压缩 {} 失败: {}", material.name, e))?;
            count += 1;
        }
    }

    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败: {}", e))?;
    Ok(count)
}

// ---------------------------------------------------------------- 导出入口

/// 打包一趟行程的原始素材并交付给用户。
///
/// - `output_path` 有值（桌面选了另存为位置）→ 直接写到那里；
/// - 没有（Android）→ 写到应用导出目录，再走系统分享面板。
pub fn export(
    app: &AppHandle,
    entries: Vec<MaterialEntry>,
    zip_name: &str,
    title: &str,
    output_path: Option<String>,
) -> Result<TripMaterialsExportResult, String> {
    let library = library::list(app);
    let (materials, missing) = resolve_entries(&entries, &library);

    if materials.is_empty() {
        return Err(if missing.is_empty() {
            "这趟行程没有可打包的原始素材".to_string()
        } else {
            format!("原始素材都不在文件库里了（{} 个未找到）", missing.len())
        });
    }

    let target = match output_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        Some(path) => {
            let target = ensure_zip_extension(PathBuf::from(path));
            // 另存为给的路径一般在已存在的目录里；安卓导出目录也是后端建好的。
            // 这里兜底建一次父目录，避免「目录被删掉」时莫名其妙失败。
            if let Some(parent) = target.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("创建导出目录失败({}): {}", parent.display(), e))?;
                }
            }
            target
        }
        None => platform::exports_dir(app)?.join(platform::sanitize_file_name(zip_name)),
    };

    let manifest = build_manifest(title, &materials, &missing);
    let count = match write_zip(&materials, &manifest, &target) {
        Ok(count) => count,
        Err(e) => {
            // 不留半个坏包在用户目录里
            let _ = std::fs::remove_file(&target);
            return Err(e);
        }
    };

    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("行程原始素材.zip")
        .to_string();
    let published = platform::publish_output_file(app, &target.to_string_lossy(), &file_name)?;

    Ok(TripMaterialsExportResult {
        path: target.to_string_lossy().to_string(),
        count,
        missing,
        shared: published.starts_with("shared:"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trip_mat_{}_{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn lib_file(name: &str, path: &Path) -> LibraryFile {
        LibraryFile {
            id: format!("hash-{}", name),
            name: name.to_string(),
            path: path.to_string_lossy().to_string(),
            size: 1,
            hash: format!("hash-{}", name),
            kind: "invoice".to_string(),
            added_at: 1,
            source: "share".to_string(),
        }
    }

    #[test]
    fn prefers_existing_path_over_library_lookup() {
        let dir = temp_dir("prefer");
        let on_disk = write_file(&dir, "发票.pdf", b"invoice");
        // 文件库里也有一份同名的，但给的路径还在 → 应该用给的路径
        let other = write_file(&dir, "别处.pdf", b"other");
        let entries = vec![MaterialEntry {
            path: Some(on_disk.to_string_lossy().to_string()),
            name: "发票.pdf".to_string(),
            folder: "发票".to_string(),
        }];
        let library = vec![lib_file("发票.pdf", &other)];

        let (materials, missing) = resolve_entries(&entries, &library);
        assert!(missing.is_empty());
        assert_eq!(materials.len(), 1);
        assert_eq!(materials[0].path, on_disk);
        assert_eq!(materials[0].folder, "发票");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_library_when_path_is_gone() {
        // 行程单只给文件名；历史水单的缓存路径已失效 —— 都要能按名字找回来
        let dir = temp_dir("fallback");
        let in_library = write_file(&dir, "滴滴行程单.pdf", b"itinerary");
        let entries = vec![
            MaterialEntry {
                path: Some("/gone/cache/滴滴行程单.pdf".to_string()),
                name: "滴滴行程单.pdf".to_string(),
                folder: "行程单".to_string(),
            },
            MaterialEntry {
                path: None,
                name: "滴滴行程单.pdf".to_string(),
                folder: "水单".to_string(),
            },
        ];
        let library = vec![lib_file("滴滴行程单.pdf", &in_library)];

        let (materials, missing) = resolve_entries(&entries, &library);
        assert!(missing.is_empty());
        // 两条引用解析到同一个真实文件 → 只打一次（保留先出现的归类）
        assert_eq!(materials.len(), 1);
        assert_eq!(materials[0].folder, "行程单");
        assert_eq!(materials[0].path, in_library);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_missing_without_inventing_files() {
        let entries = vec![MaterialEntry {
            path: Some("/gone/cache/水单.jpg".to_string()),
            name: "水单.jpg".to_string(),
            folder: "水单".to_string(),
        }];
        let (materials, missing) = resolve_entries(&entries, &[]);
        assert!(materials.is_empty());
        assert_eq!(missing, vec!["水单.jpg（原件不在文件库中）".to_string()]);
    }

    #[test]
    fn folder_is_whitelisted() {
        assert_eq!(normalize_folder("发票"), "发票");
        assert_eq!(normalize_folder(" 水单 "), "水单");
        // 前端传什么都不能写到白名单以外的目录（含路径穿越）
        assert_eq!(normalize_folder("../../etc"), FALLBACK_FOLDER);
        assert_eq!(normalize_folder(""), FALLBACK_FOLDER);
    }

    #[test]
    fn zip_groups_by_folder_and_dedupes_entry_names() {
        let dir = temp_dir("zip");
        let a = write_file(&dir, "发票A.pdf", b"a");
        let b = write_file(&dir, "发票B.pdf", b"b");
        let zip_path = dir.join("素材.zip");

        let materials = vec![
            // 两个不同文件、同一个展示名 → zip 内不能互相覆盖
            ResolvedMaterial {
                folder: "发票".to_string(),
                name: "发票.pdf".to_string(),
                path: a,
            },
            ResolvedMaterial {
                folder: "发票".to_string(),
                name: "发票.pdf".to_string(),
                path: b,
            },
        ];
        let manifest = build_manifest("成都 · 2026-05-06 至 2026-05-15", &materials, &[]);
        let count = write_zip(&materials, &manifest, &zip_path).unwrap();
        assert_eq!(count, 2);

        let file = std::fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.contains(&MANIFEST_NAME.to_string()));
        assert!(names.contains(&"发票/发票.pdf".to_string()));
        assert!(names.contains(&"发票/发票(2).pdf".to_string()));

        let mut manifest_text = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name(MANIFEST_NAME).unwrap(),
            &mut manifest_text,
        )
        .unwrap();
        assert!(manifest_text.contains("成都 · 2026-05-06 至 2026-05-15"));
        assert!(manifest_text.contains("[发票]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_lists_missing_entries() {
        let manifest = build_manifest(
            "成都",
            &[],
            &["水单.jpg（原件不在文件库中）".to_string()],
        );
        assert!(manifest.contains("打包文件：0 个"));
        assert!(manifest.contains("未打包（原件已不在文件库）："));
        assert!(manifest.contains("水单.jpg（原件不在文件库中）"));
    }

    #[test]
    fn zip_extension_is_added_when_user_omits_it() {
        assert_eq!(
            ensure_zip_extension(PathBuf::from("C:/out/行程原始素材"))
                .file_name()
                .unwrap(),
            "行程原始素材.zip"
        );
        assert_eq!(
            ensure_zip_extension(PathBuf::from("C:/out/素材.ZIP"))
                .file_name()
                .unwrap(),
            "素材.ZIP"
        );
        // 别的后缀会被替换成 .zip（导出的是压缩包，不是用户输入的那个格式）
        assert_eq!(
            ensure_zip_extension(PathBuf::from("C:/out/素材.pdf"))
                .file_name()
                .unwrap(),
            "素材.zip"
        );
    }
}
