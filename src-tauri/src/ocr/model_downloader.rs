use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};

/// 默认模型下载基址（GitHub Releases，可在前端设置中修改）
const DEFAULT_MODEL_BASE_URL: &str =
    "https://github.com/chenfuxu920/invoice-reimbursement/releases/download/ocr-models-v1";

/// OCR 运行所需的三个模型文件
const MODEL_FILES: &[&str] = &[
    "PP-OCRv5_mobile_det.mnn",
    "PP-OCRv5_mobile_rec.mnn",
    "ppocr_keys_v5.txt",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrModelConfig {
    pub model_base_url: String,
}

impl Default for OcrModelConfig {
    fn default() -> Self {
        Self {
            model_base_url: DEFAULT_MODEL_BASE_URL.to_string(),
        }
    }
}

/// 下载模型的存放目录：app_data_dir/models
/// 模型存放目录的候选列表（按优先级）。
///
/// 为什么要给多个候选而不是只用 `app.path().app_data_dir()`：
/// Android 上该 API 的返回值依赖 Tauri 的路径解析（实测在本项目里拿不到
/// `/data/data/<pkg>/files`），而模型路径是 OCR 能不能起来的关键，不能赌一个 API。
/// 这里额外兜底两个已知位置：
/// - `/data/data/<pkg>/files/models`（应用私有 files 目录，`adb run-as` 可写入，便于验证）
/// - `/storage/emulated/0/Android/data/<pkg>/files/models`（外部私有目录，普通文件管理器可见）
///
/// 注意包名归一化：`tauri.conf.json` 的 identifier 是 `com.invoice-reimbursement.app`
/// （带连字符），而 Android 的 applicationId 是 `com.invoice_reimbursement.app`（下划线）。
fn models_dir_candidates(app: &AppHandle) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(d) = app.path().app_data_dir() {
        out.push(d.join("models"));
    }
    #[cfg(target_os = "android")]
    {
        let pkg = app.config().identifier.replace('-', "_");
        out.push(PathBuf::from(format!("/data/data/{}/files/models", pkg)));
        out.push(PathBuf::from(format!(
            "/storage/emulated/0/Android/data/{}/files/models",
            pkg
        )));
        out.push(PathBuf::from(format!(
            "/sdcard/Android/data/{}/files/models",
            pkg
        )));
    }
    out
}

pub fn get_models_dir(app: &AppHandle) -> Option<PathBuf> {
    models_dir_candidates(app).into_iter().next()
}

/// 查找可用的模型目录，按优先级：
/// 1. 用户下载的模型（`app_data_dir/models` 及 Android 已知绝对路径，见 [`models_dir_candidates`]）
/// 2. 打包内置模型（`resource_dir/models`）
pub fn find_models_dir(app: &AppHandle) -> Option<PathBuf> {
    for dir in models_dir_candidates(app) {
        let ok = dir.join(MODEL_FILES[0]).exists();
        eprintln!("[ocr] probe models dir: {} -> exists={}", dir.display(), ok);
        if ok {
            return Some(dir);
        }
    }
    // 打包内置模型
    let resource = app.path().resource_dir().ok()?;
    let bundled = resource.join("models");
    if bundled.join(MODEL_FILES[0]).exists() {
        return Some(bundled);
    }
    None
}

/// 读取 OCR 配置（文件不存在或解析失败则返回默认）
pub fn load_config(app: &AppHandle) -> OcrModelConfig {
    let Some(dir) = app.path().app_data_dir().ok() else {
        return OcrModelConfig::default();
    };
    let path = dir.join("ocr-config.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 保存 OCR 配置
pub fn save_config(app: &AppHandle, config: &OcrModelConfig) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("ocr-config.json"), json).map_err(|e| e.to_string())
}

/// 下载 OCR 模型文件到 app_data_dir/models/，返回模型目录路径。
/// 通过 `ocr-download-progress` 事件报告进度。
/// 注意：`ocr-download-complete` 由调用方在引擎热替换完成后发出，避免前端过早健康检查读到旧引擎。
pub async fn download_models(app: &AppHandle) -> Result<PathBuf, String> {
    let config = load_config(app);
    let base_url = config.model_base_url.trim_end_matches('/');
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let models_dir = app_data.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| e.to_string())?;

    let total = MODEL_FILES.len();
    for (i, file) in MODEL_FILES.iter().enumerate() {
        let _ = app.emit(
            "ocr-download-progress",
            serde_json::json!({ "file": file, "index": i, "total": total }),
        );

        let url = format!("{}/{}", base_url, file);
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("下载 {} 失败: {}", file, e))?;
        if !resp.status().is_success() {
            return Err(format!(
                "下载 {} 失败: HTTP {}（请检查下载地址是否正确）",
                file,
                resp.status()
            ));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("读取 {} 失败: {}", file, e))?;
        std::fs::write(models_dir.join(file), &bytes)
            .map_err(|e| format!("写入 {} 失败: {}", file, e))?;
    }

    Ok(models_dir)
}
