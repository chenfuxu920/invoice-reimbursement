//! 跨平台文件接入桥。
//!
//! ## 为什么需要这一层
//!
//! 桌面端前端用 `plugin-dialog` 选文件，拿到的是**真实绝对路径**（`C:\票据\x.pdf`），
//! Rust 侧 `std::fs` 直接可读，整条解析链路都按路径工作。
//!
//! Android 端完全不同的两件事：
//! 1. **输入**：系统文件选择器只给 `content://` URI，Rust 侧 `std::fs` 打不开，也没有稳定的
//!    公开 API 在不写 JNI 的情况下把它变成路径。因此 Android 走「前端读字节 → 后端落盘」：
//!    WebView 的 `<input type="file">` 拿到的 `File` 可以直接 `arrayBuffer()`，前端把它
//!    base64 后交给 [`stage_input_file_bytes`]，后端写到应用私有缓存目录，返回真实路径。
//!    之后所有既有解析命令（`recognize_invoice` 等）继续按路径工作，零改动。
//! 2. **输出**：Android 没有「另存为任意路径」的通用 UI，导出文件放在应用私有缓存目录，
//!    由前端决定后续动作（分享 / 提示路径）。
//!
//! 桌面端这些命令是恒等/直通实现，前端不会在桌面调用它们。

use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[cfg(target_os = "android")]
pub mod android_dir_picker;
#[cfg(target_os = "android")]
pub mod android_share;
#[cfg(target_os = "android")]
pub mod android_share_intent;

/// 取走其它 App 分享进来的文件（Android）。
///
/// - **Android**：MainActivity 收到 `ACTION_SEND` / `ACTION_SEND_MULTIPLE` / `ACTION_VIEW`
///   后由 Kotlin 把文件复制到 `cacheDir/share-inbox`，路径推进这里的队列，前端取走入库。
/// - **桌面**：没有系统分享面板，恒为空（桌面走「添加文件」按钮 / 拖拽）。
pub fn take_shared_files() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        android_share_intent::take_shared()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

/// 把 AppHandle 交给分享入口，让 JNI 回调能往前端发事件（Android）。
pub fn register_share_intent(app: &AppHandle) {
    #[cfg(target_os = "android")]
    {
        android_share_intent::set_app_handle(app.clone());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
    }
}

/// 拉起「选择文件夹」并返回其中的文件路径列表。
///
/// - **Android**：系统目录选择器（SAF `ACTION_OPEN_DOCUMENT_TREE`），Kotlin 递归遍历后
///   把允许的扩展名复制到 `cacheDir/imports`，这里拿到的是**真实文件路径**；
/// - **桌面**：前端直接走 `plugin-dialog` 的 `open({ directory: true })`，不会调到这里。
pub fn pick_input_directory() -> Result<Vec<String>, String> {
    #[cfg(target_os = "android")]
    {
        android_dir_picker::pick_directory()
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("桌面端不使用该命令，请走前端 plugin-dialog 选择目录".into())
    }
}

/// 把前端读到的文件内容落盘成后端可读的真实路径，返回绝对路径字符串。
///
/// - `name`：原始文件名（用于保留扩展名，发票/行程单/账单的类型判定依赖扩展名）
/// - `data`：文件原始字节
///
/// 落盘位置：`<app_cache_dir>/imports/<uuid>_<净化后的文件名>`。
/// 用 uuid 前缀避免同名覆盖。
///
/// 这只是**中转**：前端拿到路径后会立刻交给 `library_add` 入库（持久化到
/// `app_data_dir/library`），入库成功后文件库会把这份缓存副本删掉
/// （见 `library.rs` 的 `add_paths`）。所以这里不会像早期版本那样越积越多。
pub fn stage_input_file_bytes(app: &AppHandle, name: &str, data: &[u8]) -> Result<String, String> {
    let dir = imports_dir(app)?;
    let safe_name = sanitize_file_name(name);
    let file_name = format!("{}_{}", uuid::Uuid::new_v4(), safe_name);
    let path = dir.join(&file_name);
    std::fs::write(&path, data).map_err(|e| format!("写入导入文件失败({}): {}", path.display(), e))?;
    Ok(path.to_string_lossy().to_string())
}

/// 输入文件落盘的目录。Android 用应用缓存目录；桌面同样可用（调试/未来复用）。
pub fn imports_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("无法定位应用缓存目录: {}", e))?;
    let dir = base.join("imports");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建导入目录({}): {}", dir.display(), e))?;
    Ok(dir)
}

/// 导出文件的落盘目录。
pub fn exports_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("无法定位应用缓存目录: {}", e))?;
    let dir = base.join("exports");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建导出目录({}): {}", dir.display(), e))?;
    Ok(dir)
}

/// 让前端能拿到「导出目录」的绝对路径（Android 上没有目录选择对话框，
/// 前端需要自己拼输出路径）。
pub fn export_dir_string(app: &AppHandle) -> Result<String, String> {
    Ok(exports_dir(app)?.to_string_lossy().to_string())
}

/// 把后端生成的文件发布给用户。
///
/// - **桌面**：文件已经在用户通过「另存为」选定的位置，直接回原路径；
/// - **Android**：走系统分享面板（`ShareBridge.shareFile` → `FileProvider` + `ACTION_SEND`），
///   成功返回 `shared:<path>`，失败返回具体原因。
///   实现细节与为什么要走 Kotlin 桥见 `android_share.rs` 文件头。
pub fn publish_output_file(
    _app: &AppHandle,
    local_path: &str,
    suggested_name: &str,
) -> Result<String, String> {
    let path = Path::new(local_path);
    if !path.exists() {
        return Err(format!("导出文件不存在: {}", local_path));
    }

    #[cfg(target_os = "android")]
    {
        android_share::share_file(local_path, suggested_name)?;
        Ok(format!("shared:{}", local_path))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = suggested_name;
        Ok(local_path.to_string())
    }
}

/// 用系统里已安装的应用打开一个本地文件（发票详情页的「用系统打开」）。
///
/// - **Android**：`ACTION_VIEW` + `FileProvider` 生成的 `content://` URI，系统拉起能处理
///   该 MIME 的应用（PDF 阅读器 / 图片查看器）；没有可处理的应用时退化成分享面板。
///   文件在应用私有目录时会先复制到 `cacheDir/open-view`，原因见 `android_share.rs`。
/// - **桌面**：直接在 `lib.rs` 的 `open_file_with_system` 里 `cmd /c start` / `open` /
///   `xdg-open`，不会调用到这里。
pub fn open_local_file(path: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android_share::open_file(path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        Err("桌面端走 lib.rs 的 open_file_with_system（cmd /c start 等）".into())
    }
}

/// 清理文件名里对文件系统不友好的字符，并兜底一个默认名。
///
/// Android 的 `content://` URI 常常拿不到像样的文件名（甚至是 `image%3A1000000033`），
/// 但扩展名对后续类型判定至关重要，所以这里保留最后一个 `.` 之后的后缀。
///
/// 文件库（`crate::library`）入库落盘、zip 内条目命名也复用它。
pub(crate) fn sanitize_file_name(name: &str) -> String {
    let trimmed = name.trim();
    let base = if trimmed.is_empty() { "import" } else { trimmed };
    // 去掉路径分隔符与控制字符，其余（含中文）保留
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_matches('_').to_string();
    if cleaned.is_empty() {
        "import".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_file_name;

    #[test]
    fn keeps_extension_and_chinese() {
        assert_eq!(sanitize_file_name("住宿发票 2026.pdf"), "住宿发票 2026.pdf");
    }

    #[test]
    fn strips_path_separators() {
        assert_eq!(sanitize_file_name("../../etc/passwd"), ".._.._etc_passwd");
    }

    #[test]
    fn empty_falls_back() {
        assert_eq!(sanitize_file_name("   "), "import");
    }

    #[test]
    fn keeps_content_uri_style_name() {
        // Android 有时给不到好名字，扩展名仍要保住
        assert_eq!(sanitize_file_name("image_1000000033.jpg"), "image_1000000033.jpg");
    }
}
