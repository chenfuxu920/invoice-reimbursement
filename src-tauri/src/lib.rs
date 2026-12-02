pub mod commands;
pub mod library;
pub mod matching;
pub mod models;
pub mod ocr;
pub mod parser;
pub mod pdf;
pub mod platform;
pub mod state;
pub mod updater_portable;

use crate::models::reimbursement_config::{self, ReimbursementConfig};
use crate::pdf::comparison_generator;
use crate::pdf::comparison_html_generator;
use crate::pdf::comparison_image_pdf_generator;
use crate::pdf::comparison_xlsx_generator;
use crate::pdf::form_builder;
use crate::pdf::form_generator;
use crate::pdf::form_html_generator;
use crate::pdf::form_xlsx_generator;
use crate::pdf::invoice_pipeline::{self, ParseResult};
use matching::batch;
use matching::manual;
use models::invoice::{Invoice, Itinerary};
use models::match_result::{ItineraryPaymentPair, MatchResult};
use models::payment::PaymentRecord;
use ocr::OcrEngine;
use parser::alipay_parser;
use parser::itinerary_parser::{
    compute_incomplete_fields, parse_itinerary_text, parse_itinerary_with_coords,
};
use parser::wechat_parser;
use tauri::{Emitter, Manager};
use tokio::sync::Mutex as AsyncMutex;

// 应用状态
pub struct AppState {
    ocr_engine: AsyncMutex<OcrEngine>,
}

// OCR 健康检查命令
#[tauri::command]
async fn ocr_health(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    let engine = state.ocr_engine.lock().await;
    engine.health()
}

// OCR 图片识别命令
#[tauri::command]
async fn ocr_recognize_image(
    state: tauri::State<'_, AppState>,
    file_path: String,
) -> Result<serde_json::Value, String> {
    let mut engine = state.ocr_engine.lock().await;
    let result = engine.recognize_image(&file_path)?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

// OCR PDF 识别命令
#[tauri::command]
async fn ocr_recognize_pdf(
    state: tauri::State<'_, AppState>,
    file_path: String,
) -> Result<serde_json::Value, String> {
    let mut engine = state.ocr_engine.lock().await;
    let result = engine.recognize_pdf(&file_path)?;
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

// 下载 OCR 模型（识别扫描件/图片发票，完成后热替换引擎并通知前端）
#[tauri::command]
async fn download_ocr_models(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let models_dir = ocr::model_downloader::download_models(&app).await?;
    let dir_str = models_dir.to_string_lossy().to_string();
    let engine =
        OcrEngine::new(&dir_str).map_err(|e| format!("模型下载完成但初始化失败: {}", e))?;
    *state.ocr_engine.lock().await = engine;
    // 引擎已热替换，此时发出完成事件，前端健康检查可读到新引擎
    let _ = app.emit("ocr-download-complete", ());
    Ok(())
}

// 获取 OCR 模型下载配置
#[tauri::command]
async fn get_ocr_model_config(app: tauri::AppHandle) -> Result<ocr::OcrModelConfig, String> {
    Ok(ocr::model_downloader::load_config(&app))
}

// 设置 OCR 模型下载地址
#[tauri::command]
async fn set_ocr_model_config(app: tauri::AppHandle, model_base_url: String) -> Result<(), String> {
    let config = ocr::OcrModelConfig { model_base_url };
    ocr::model_downloader::save_config(&app, &config)
}

// 获取报销标准配置
#[tauri::command]
async fn get_reimbursement_config(app: tauri::AppHandle) -> Result<ReimbursementConfig, String> {
    Ok(reimbursement_config::load_config(&app))
}

// 获取当前生效的内置住宿标准（省份→城市层级，供设置页展示默认标准）
#[tauri::command]
async fn get_builtin_hotel_standards(
) -> Result<Vec<crate::models::reimbursement_config::ProvinceStandard>, String> {
    Ok(crate::models::hotel_standard::get_builtin_hotel_standards())
}

// 设置报销标准配置
#[tauri::command]
async fn set_reimbursement_config(
    app: tauri::AppHandle,
    config: ReimbursementConfig,
) -> Result<(), String> {
    let cfg = reimbursement_config::sanitize(config);
    reimbursement_config::save_config(&app, &cfg)?;
    reimbursement_config::apply_config(&cfg);
    Ok(())
}

// 发票识别与解析命令
#[tauri::command]
async fn recognize_invoice(
    state: tauri::State<'_, AppState>,
    file_path: String,
    file_type: String, // "image" | "pdf"
) -> Result<Invoice, String> {
    let mut engine = state.ocr_engine.lock().await;
    if file_type == "pdf" {
        invoice_pipeline::parse_invoice_from_pdf(&file_path, &mut engine, &Default::default())
    } else {
        invoice_pipeline::parse_invoice_from_image(&file_path, &mut engine)
    }
}

// 批量识别文件（发票+行程单），自动匹配行程单到发票
#[tauri::command]
async fn batch_recognize(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    file_paths: Vec<String>,
) -> Result<ParseResult, String> {
    let mut engine = state.ocr_engine.lock().await;
    let app2 = app.clone();
    Ok(invoice_pipeline::parse_all_from_files(
        &file_paths,
        &mut engine,
        &Default::default(),
        Some(&|i, t, name| {
            let _ = app2.emit(
                "recognize-progress",
                serde_json::json!({ "index": i, "total": t, "fileName": name }),
            );
        }),
    ))
}

// 水单识别：OCR + 解析出入住区间、金额、酒店名
// 单个文件失败不影响其余，返回带 error 字段的条目让界面展示
#[tauri::command]
async fn recognize_water_bills(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    file_paths: Vec<String>,
) -> Result<Vec<models::water_bill::WaterBill>, String> {
    let mut engine = state.ocr_engine.lock().await;
    let app2 = app.clone();
    let total = file_paths.len();
    let mut out = Vec::with_capacity(total);
    for (i, path) in file_paths.iter().enumerate() {
        let _ = app2.emit(
            "water-bill-progress",
            serde_json::json!({ "index": i, "total": total, "fileName": file_name_of(path) }),
        );
        let name = file_name_of(path);
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let texts = if is_image_path(path) {
                engine.recognize_image(path).map(|r| r.texts)
            } else {
                invoice_pipeline::extract_text_with_coords_or_fallback(path, &mut engine)
            };
            match texts {
                Ok(items) if !items.is_empty() => {
                    Ok(parser::water_bill_parser::parse_water_bill_texts(&items, &name, path))
                }
                Ok(_) => Err("未从文件里识别出任何文字".to_string()),
                Err(e) => Err(e),
            }
        }));
        match parsed {
            Ok(Ok(bill)) => out.push(bill),
            Ok(Err(e)) => out.push(failed_water_bill(path, &name, e)),
            Err(_) => out.push(failed_water_bill(
                path,
                &name,
                "解析过程出错".to_string(),
            )),
        }
    }
    Ok(out)
}

// 水单 ↔ 住宿发票匹配（纯函数，不落盘；返回带匹配结果的水单）
#[tauri::command]
async fn match_water_bills(
    water_bills: Vec<models::water_bill::WaterBill>,
    invoices: Vec<Invoice>,
) -> Result<Vec<models::water_bill::WaterBill>, String> {
    let mut bills = water_bills;
    matching::water_bill_matcher::match_water_bills(&mut bills, &invoices);
    Ok(bills)
}

fn file_name_of(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

fn is_image_path(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tiff")
}

fn failed_water_bill(path: &str, name: &str, error: String) -> models::water_bill::WaterBill {
    models::water_bill::WaterBill {
        id: uuid::Uuid::new_v4().to_string(),
        path: path.to_string(),
        name: name.to_string(),
        hotel_name: None,
        guest_name: None,
        room_number: None,
        check_in: None,
        check_out: None,
        nights: None,
        total_amount: None,
        date_source: Default::default(),
        confidence: 0.0,
        matched_invoice_id: None,
        match_level: Default::default(),
        match_reason: None,
        error: Some(error),
    }
}

// 行程单识别与解析命令
#[tauri::command]
async fn recognize_itinerary(
    state: tauri::State<'_, AppState>,
    file_path: String,
) -> Result<Vec<Itinerary>, String> {    let mut engine = state.ocr_engine.lock().await;

    let texts = invoice_pipeline::extract_text_with_coords_or_fallback(&file_path, &mut engine)?;

    // If text items have coordinates (from pdfplumber), use coord-based parsing
    let has_coords = texts.iter().any(|t| t.box_coords.is_some());
    let mut itineraries = if has_coords {
        let coord_result = parse_itinerary_with_coords(&texts);
        if !coord_result.is_empty() {
            coord_result
        } else {
            parse_itinerary_text(&texts)
        }
    } else {
        parse_itinerary_text(&texts)
    };

    compute_incomplete_fields(&mut itineraries);
    Ok(itineraries)
}

// 微信账单导入命令
#[tauri::command]
async fn import_wechat_bill(file_path: String) -> Result<Vec<PaymentRecord>, String> {
    wechat_parser::parse_wechat_bill(&file_path)
}

// 支付宝账单导入命令
#[tauri::command]
async fn import_alipay_bill(file_path: String) -> Result<Vec<PaymentRecord>, String> {
    alipay_parser::parse_alipay_bill(&file_path)
}

// 账单自动识别导入命令（微信/支付宝按内容自动判断）
#[tauri::command]
async fn import_bill(file_path: String) -> Result<Vec<PaymentRecord>, String> {
    parser::parse_bill_auto(&file_path)
}

// 自动批量匹配命令
#[tauri::command]
async fn auto_match(
    app: tauri::AppHandle,
    invoices: Vec<Invoice>,
    payments: Vec<PaymentRecord>,
    tolerance: f64,
) -> Result<serde_json::Value, String> {
    let result = batch::batch_match_with_progress(
        &invoices,
        &payments,
        tolerance,
        Some(&|i, t| {
            // batch_match_with_progress 的 i 是已处理数量（1-based），前端统一按 0-based index 展示
            let _ = app.emit(
                "match-progress",
                serde_json::json!({ "index": i.saturating_sub(1), "total": t }),
            );
        }),
    );
    Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
}

// 手动匹配命令
#[tauri::command]
async fn manual_match(
    invoice: Invoice,
    payments: Vec<PaymentRecord>,
    itinerary_payment_pairs: Vec<ItineraryPaymentPair>,
) -> Result<MatchResult, String> {
    Ok(manual::create_manual_match(
        invoice,
        payments,
        itinerary_payment_pairs,
    ))
}

// 生成报销表 PDF 命令
#[tauri::command]
async fn generate_form_pdf(
    match_results: Vec<MatchResult>,
    name: String,
    department: String,
    destination: String,
    travel_start: String,
    travel_end: String,
    companions: u32,
    hotel_level: String,
    output_path: String,
) -> Result<(), String> {
    let form = form_builder::build_reimbursement_form(
        &match_results,
        &name,
        &department,
        &destination,
        &travel_start,
        &travel_end,
        companions as usize,
        &hotel_level,
    );
    form_generator::generate_reimbursement_pdf(&form, &output_path).map_err(|e| e.to_string())
}

// 生成报销单 HTML 命令
#[tauri::command]
async fn generate_reimbursement_html(
    match_results: Vec<MatchResult>,
    name: String,
    department: String,
    destination: String,
    travel_start: String,
    travel_end: String,
    companions: u32,
    hotel_level: String,
    output_path: String,
) -> Result<String, String> {
    let form = form_builder::build_reimbursement_form(
        &match_results,
        &name,
        &department,
        &destination,
        &travel_start,
        &travel_end,
        companions as usize,
        &hotel_level,
    );
    form_html_generator::generate_reimbursement_html(&form, &output_path)
        .map_err(|e| e.to_string())?;
    Ok(output_path)
}

// 生成报销单 HTML 内容（不写文件，返回 HTML 字符串）
#[tauri::command]
async fn render_reimbursement_html(
    match_results: Vec<MatchResult>,
    name: String,
    department: String,
    destination: String,
    travel_start: String,
    travel_end: String,
    companions: u32,
    hotel_level: String,
) -> Result<String, String> {
    let form = form_builder::build_reimbursement_form(
        &match_results,
        &name,
        &department,
        &destination,
        &travel_start,
        &travel_end,
        companions as usize,
        &hotel_level,
    );
    Ok(form_html_generator::generate_reimbursement_html_string(
        &form,
    ))
}

// 预览报销表单（返回结构化数据，供前端实时显示可报销金额）
#[tauri::command]
async fn preview_reimbursement_form(
    match_results: Vec<MatchResult>,
    name: String,
    department: String,
    destination: String,
    travel_start: String,
    travel_end: String,
    companions: u32,
    hotel_level: String,
) -> Result<crate::models::reimbursement::ReimbursementForm, String> {
    Ok(form_builder::build_reimbursement_form(
        &match_results,
        &name,
        &department,
        &destination,
        &travel_start,
        &travel_end,
        companions as usize,
        &hotel_level,
    ))
}

// 生成报销单 Excel 命令
#[tauri::command]
async fn generate_reimbursement_xlsx(
    match_results: Vec<MatchResult>,
    name: String,
    department: String,
    destination: String,
    travel_start: String,
    travel_end: String,
    companions: u32,
    hotel_level: String,
    output_path: String,
) -> Result<String, String> {
    let form = form_builder::build_reimbursement_form(
        &match_results,
        &name,
        &department,
        &destination,
        &travel_start,
        &travel_end,
        companions as usize,
        &hotel_level,
    );
    form_xlsx_generator::generate_reimbursement_xlsx(&form, &match_results, &output_path)
        .map_err(|e| e.to_string())?;
    Ok(output_path)
}

// 全局导入结果
#[derive(serde::Serialize)]
struct GlobalImportResult {
    invoices: Vec<Invoice>,
    payments: Vec<PaymentRecord>,
    errors: Vec<[String; 2]>,
    /// 批次内去重命中的重复发票号列表
    duplicates: Vec<String>,
}

// 递归遍历目录收集所有文件（文件库入库、collect_files 共用）
pub(crate) fn collect_files_recursive(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    if let Ok(rd) = dir.read_dir() {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(collect_files_recursive(&path));
            } else if path.is_file() {
                files.push(path);
            }
        }
    }
    files
}

// 从混合路径列表中解析出所有支持的文件（展开目录、过滤扩展名）
// extensions 为空时默认使用发票相关扩展名
#[tauri::command]
fn collect_files(paths: Vec<String>, extensions: Option<Vec<String>>) -> Vec<String> {
    let default_exts = vec!["pdf".into(), "jpg".into(), "jpeg".into(), "png".into()];
    let exts = extensions.unwrap_or(default_exts);
    let mut result = Vec::new();

    for raw in &paths {
        let p = std::path::Path::new(raw);
        if p.is_dir() {
            for f in collect_files_recursive(p) {
                let ext = f
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if exts.iter().any(|e| e == &ext) {
                    result.push(f.to_string_lossy().to_string());
                }
            }
        } else if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if exts.iter().any(|e| e == &ext) {
                result.push(raw.clone());
            }
        }
    }

    result
}

// 全局导入命令：选择文件夹后递归处理所有文件
#[tauri::command]
async fn batch_global_import(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    dir_paths: Vec<String>,
) -> Result<GlobalImportResult, String> {
    let mut all_files = Vec::new();
    for dir_path in &dir_paths {
        let dir = std::path::Path::new(dir_path);
        if !dir.is_dir() {
            return Err(format!("路径不是有效目录: {}", dir_path));
        }
        all_files.extend(collect_files_recursive(dir));
    }

    let total = all_files
        .iter()
        .filter(|p| {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            matches!(
                ext.as_str(),
                "pdf" | "jpg" | "jpeg" | "png" | "xlsx" | "xls" | "csv"
            )
        })
        .count();
    let mut invoices = Vec::new();
    let mut payments = Vec::new();
    let mut errors = Vec::new();

    let mut engine = state.ocr_engine.lock().await;

    // PDF 延后到最后一并解析；进度用已处理计数器保证只增不减
    let mut pdf_files: Vec<String> = Vec::new();
    let mut processed = 0usize;

    for path in &all_files {
        let path_str = path.to_string_lossy().to_string();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        match ext.as_str() {
            "pdf" => {
                pdf_files.push(path_str);
            }
            "jpg" | "jpeg" | "png" => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let _ = app.emit(
                    "recognize-progress",
                    serde_json::json!({ "index": processed, "total": total, "fileName": name }),
                );
                match invoice_pipeline::parse_invoice_from_image(&path_str, &mut engine) {
                    Ok(inv) => invoices.push(inv),
                    Err(e) => errors.push([name, e]),
                }
                processed += 1;
            }
            "xlsx" | "xls" => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let _ = app.emit(
                    "recognize-progress",
                    serde_json::json!({ "index": processed, "total": total, "fileName": name }),
                );
                match parser::wechat_parser::parse_wechat_bill(&path_str) {
                    Ok(records) => payments.extend(records),
                    Err(e) => errors.push([name, e]),
                }
                processed += 1;
            }
            "csv" => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let _ = app.emit(
                    "recognize-progress",
                    serde_json::json!({ "index": processed, "total": total, "fileName": name }),
                );
                match parser::alipay_parser::parse_alipay_bill(&path_str) {
                    Ok(records) => payments.extend(records),
                    Err(e) => errors.push([name, e]),
                }
                processed += 1;
            }
            _ => {}
        }
    }

    // PDF 复用已有的 batch 解析逻辑（含发票→行程单→配对）
    let mut pdf_duplicates = Vec::new();
    if !pdf_files.is_empty() {
        let app2 = app.clone();
        let result = invoice_pipeline::parse_all_from_files(
            &pdf_files,
            &mut engine,
            &Default::default(),
            Some(&move |i, _t, name| {
                let _ = app2.emit(
                    "recognize-progress",
                    serde_json::json!({ "index": processed + i, "total": total, "fileName": name }),
                );
            }),
        );
        invoices.extend(result.invoices);
        pdf_duplicates = result.duplicates;
        for (name, err) in result.errors {
            errors.push([name, err]);
        }
    }

    // 对合并后的全部发票（图片+PDF）再做一次批次内去重，
    // 覆盖图片之间、图片与 PDF 之间的重复
    let mut duplicates = pdf_duplicates;
    duplicates.extend(parser::dedup::deduplicate_invoices(&mut invoices));

    Ok(GlobalImportResult {
        invoices,
        payments,
        errors,
        duplicates,
    })
}

// 生成对照单 HTML 命令
#[tauri::command]
async fn generate_comparison_html(
    state: tauri::State<'_, AppState>,
    match_results: Vec<MatchResult>,
    invoice_dir: String,
    output_dir: String,
) -> Result<String, String> {
    // 确保 PDFium 已初始化（生成图片需要）
    let _engine = state.ocr_engine.lock().await;
    comparison_html_generator::generate_comparison_html(
        &match_results,
        &invoice_dir,
        &output_dir,
        400,
    )
    .map_err(|e| e.to_string())
}

// 生成对照表 PDF 命令（原始发票页矢量嵌入 + 支付单号文字）
#[tauri::command]
async fn generate_comparison_image_pdf(
    state: tauri::State<'_, AppState>,
    match_results: Vec<MatchResult>,
    invoice_dir: String,
    output_path: String,
    destination: Option<String>,
) -> Result<(), String> {
    let mut engine = state.ocr_engine.lock().await;
    // 传 OCR 引擎：图片水单用它的文字朝向来决定摆正方向（模型缺失时自动退回几何规则）
    comparison_image_pdf_generator::generate_comparison_image_pdf_with_ocr(
        &match_results,
        &invoice_dir,
        &output_path,
        destination.as_deref(),
        Some(&mut *engine),
    )
    .map_err(|e| e.to_string())
}

// 渲染 PDF/图片预览：返回所有页面的图片路径
// dpi 可选：默认 150；水单等需要放大看明细的场景传更高值（上限 600）
#[tauri::command]
async fn render_pdf_preview(file_path: String, dpi: Option<u32>) -> Result<Vec<String>, String> {
    let dpi = dpi.unwrap_or(150).clamp(72, 600);
    use std::io::Read;
    let path = std::path::Path::new(&file_path);
    if !path.exists() {
        return Err(format!("文件不存在: {}", file_path));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tiff") {
        let mut file =
            std::fs::File::open(&file_path).map_err(|e| format!("无法打开文件: {}", e))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .map_err(|e| format!("读取文件失败: {}", e))?;
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
        let mime = if ext == "png" {
            "image/png"
        } else {
            "image/jpeg"
        };
        return Ok(vec![format!("data:{};base64,{}", mime, b64)]);
    }

    if ext == "pdf" {
        let tmp_dir =
            std::env::temp_dir().join(format!("invoice_preview_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("无法创建临时目录: {}", e))?;
        let tmp = tmp_dir.to_string_lossy().to_string();
        let paths =
            crate::pdf::image_embedder::render_pdf_all_pages_to_pngs(&file_path, &tmp, dpi)?;
        let mut results = Vec::new();
        for p in &paths {
            let mut file =
                std::fs::File::open(p).map_err(|e| format!("无法打开临时文件: {}", e))?;
            let mut buf = Vec::new();
            file.read_to_end(&mut buf)
                .map_err(|e| format!("读取临时文件失败: {}", e))?;
            use base64::Engine;
            let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
            results.push(format!("data:image/png;base64,{}", b64));
        }
        std::fs::remove_dir_all(&tmp_dir).ok();
        return Ok(results);
    }

    Err(format!("不支持的文件类型: {}", ext))
}

// 调试：提取 PDF 文字并返回三引擎坐标对比数据
#[tauri::command]
async fn debug_extract_texts(
    state: tauri::State<'_, AppState>,
    file_path: String,
    dpi: Option<u32>,
    normalize_columns: Option<bool>,
) -> Result<crate::pdf::debug_extract::DebugTextResult, String> {
    let dpi = dpi.unwrap_or(200);
    // 默认 false（与发票解析一致）；调试行程单缺线行时前端开关传 true
    let normalize_columns = normalize_columns.unwrap_or(false);
    let path = std::path::Path::new(&file_path);
    if !path.exists() {
        return Err(format!("文件不存在: {}", file_path));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext != "pdf" {
        return Err(format!("调试界面仅支持 PDF，收到: .{}", ext));
    }
    // OCR 引擎可能未初始化（模型未下载），传 Some 让后端自行降级
    let mut engine = state.ocr_engine.lock().await;
    let engine_ref: Option<&mut OcrEngine> = if engine.health().unwrap_or(false) {
        Some(&mut *engine)
    } else {
        None
    };
    crate::pdf::debug_extract::debug_extract_texts(&file_path, dpi, normalize_columns, engine_ref)
}

// 调用系统默认程序打开文件
#[tauri::command]
async fn open_file_with_system(file_path: String) -> Result<(), String> {
    let path = std::path::Path::new(&file_path);
    if !path.exists() {
        return Err(format!("文件不存在: {}", file_path));
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/c", "start", "", &file_path])
            .spawn()
            .map_err(|e| format!("无法打开文件: {}", e))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&file_path)
            .spawn()
            .map_err(|e| format!("无法打开文件: {}", e))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&file_path)
            .spawn()
            .map_err(|e| format!("无法打开文件: {}", e))?;
    }
    #[cfg(target_os = "android")]
    {
        // Android 没有「用系统默认程序打开本地文件」的通用能力，正确做法是
        // ACTION_VIEW + FileProvider 生成的 content:// URI：
        // ShareBridge.openFile 会先把 app 私有目录里的文件复制到 cacheDir/open-view，
        // 再用系统拉起 PDF 阅读器 / 图片查看器；没有可处理的应用时退化成分享面板。
        // 不能用 tauri-plugin-opener：它的 Android 实现只处理 URL，不处理本地文件路径。
        crate::platform::open_local_file(&file_path)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        Err("当前平台暂不支持用系统程序打开本地文件".to_string())
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        Ok(())
    }
}

// ── 移动端文件桥 ─────────────────────────────────────────────
// Android 的系统文件选择器只给 content:// URI，Rust 侧无法用 std::fs 直接打开。
// 前端在 Android 上用 WebView 的 <input type="file"> 读到字节后经下面这条命令落盘，
// 拿到真实路径再交给既有的解析命令。桌面端不会用到这几条命令。
// 设计说明见 platform/mod.rs 文件头。

// 把前端读到的文件内容落盘，返回后端可读的绝对路径（Android 输入通道）
// name 必须带扩展名：发票/行程单/账单的类型判定依赖后缀
#[tauri::command]
async fn stage_input_file_bytes(
    app: tauri::AppHandle,
    name: String,
    data_base64: String,
) -> Result<String, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.as_bytes())
        .map_err(|e| format!("文件内容解码失败: {}", e))?;
    platform::stage_input_file_bytes(&app, &name, &bytes)
}

// 返回导出目录绝对路径（Android 没有目录选择对话框，前端需要自己拼输出路径）
#[tauri::command]
async fn get_export_dir(app: tauri::AppHandle) -> Result<String, String> {
    platform::export_dir_string(&app)
}

// 选择文件夹并返回其中的文件路径（Android 输入通道）。
// 上游三条路都不支持目录选择，这里走 SAF：Kotlin 选目录 + 递归复制到 cache，再回传真实路径。
// 详见 platform/android_dir_picker.rs。桌面端走前端 plugin-dialog，不会调用此命令。
#[tauri::command]
async fn pick_input_directory() -> Result<Vec<String>, String> {
    // pick_directory 会阻塞等待用户操作（最长 180s），必须放到阻塞线程池，
    // 否则会占住 async runtime 的 worker 线程。
    tauri::async_runtime::spawn_blocking(platform::pick_input_directory)
        .await
        .map_err(|e| format!("目录选择任务失败: {e}"))?
}

// 导出文件发布给用户：桌面原型返回原路径；Android 走系统分享（见 platform/mod.rs）
#[tauri::command]
async fn publish_output_file(
    app: tauri::AppHandle,
    local_path: String,
    suggested_name: String,
) -> Result<String, String> {
    platform::publish_output_file(&app, &local_path, &suggested_name)
}

// ---------------------------------------------------------------- 文件库
//
// 「收集」与「解析」解耦：分享/选择/拖拽进来的文件先入文件库（落 app_data_dir，不会被
// 系统当缓存清掉），前端拿到 LibraryFile 列表后再决定解析哪几个。详见 library.rs。

/// 列出文件库（新的在前）
#[tauri::command]
async fn library_list(app: tauri::AppHandle) -> Result<Vec<library::LibraryFile>, String> {
    tauri::async_runtime::spawn_blocking(move || library::list(&app))
        .await
        .map_err(|e| format!("读取文件库失败: {}", e))
}

/// 把一批路径收进文件库；目录会递归展开，内容相同的文件自动去重
#[tauri::command]
async fn library_add(
    app: tauri::AppHandle,
    paths: Vec<String>,
    source: Option<String>,
) -> Result<library::AddResult, String> {
    let source = source.unwrap_or_else(|| "unknown".to_string());
    tauri::async_runtime::spawn_blocking(move || library::add_paths(&app, paths, &source))
        .await
        .map_err(|e| format!("入库任务失败: {}", e))?
}

/// 从文件库删除（连文件本体一起）
#[tauri::command]
async fn library_remove(app: tauri::AppHandle, ids: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || library::remove(&app, ids))
        .await
        .map_err(|e| format!("删除任务失败: {}", e))?
}

/// 批量导出原始文件的返回结果
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryExportResult {
    /// zip 绝对路径
    pub path: String,
    /// 实际打包的文件数
    pub count: usize,
    /// Android 是否已经弹了分享面板（桌面恒为 false，路径就是最终位置）
    pub shared: bool,
}

/// 批量导出原始文件：打包成 zip，再交给平台层发布（Android 分享 / 桌面落盘）
#[tauri::command]
async fn library_export_zip(
    app: tauri::AppHandle,
    ids: Vec<String>,
    zip_name: String,
) -> Result<LibraryExportResult, String> {
    let handle = app.clone();
    let (path, count) =
        tauri::async_runtime::spawn_blocking(move || library::export_zip(&handle, ids, &zip_name))
            .await
            .map_err(|e| format!("导出任务失败: {}", e))??;
    let file_name = std::path::Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("发票文件.zip")
        .to_string();
    let published = platform::publish_output_file(&app, &path, &file_name)?;
    Ok(LibraryExportResult {
        path,
        count,
        shared: published.starts_with("shared:"),
    })
}

/// 取走其它 App 分享进来的文件路径（Android；桌面恒为空）。取走即清空，不会重复处理。
#[tauri::command]
fn take_shared_files() -> Vec<String> {
    platform::take_shared_files()
}

// ---------------------------------------------------------------- 业务状态快照
//
// 前端把 store 序列化成 JSON 整体落盘，启动时原样还回去。详见 state.rs。

/// 读取状态快照（首次启动返回 null）
#[tauri::command]
async fn state_load(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || state::load(&app))
        .await
        .map_err(|e| format!("读取状态任务失败: {}", e))?
}

/// 保存状态快照（整体覆盖，原子写）
#[tauri::command]
async fn state_save(app: tauri::AppHandle, json: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || state::save(&app, &json))
        .await
        .map_err(|e| format!("保存状态任务失败: {}", e))?
}

/// 删除状态快照（彻底重置）
#[tauri::command]
async fn state_clear(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || state::clear(&app))
        .await
        .map_err(|e| format!("清除状态任务失败: {}", e))?
}

// 生成对照表 PDF 命令
#[tauri::command]
async fn generate_comparison_pdf(
    match_results: Vec<MatchResult>,
    unmatched_invoice_ids: Vec<String>,
    unmatched_payment_ids: Vec<String>,
    output_path: String,
) -> Result<(), String> {
    comparison_generator::generate_comparison_pdf(
        &match_results,
        &unmatched_invoice_ids,
        &unmatched_payment_ids,
        &output_path,
    )
    .map_err(|e| e.to_string())
}

// 生成完整信息对比 Excel 命令
#[tauri::command]
async fn generate_comparison_xlsx(
    match_results: Vec<MatchResult>,
    output_path: String,
) -> Result<String, String> {
    comparison_xlsx_generator::generate_comparison_xlsx(&match_results, &output_path)
        .map_err(|e| e.to_string())?;
    Ok(output_path)
}

// 多趟出差自动分趟命令：origin 为 None 自动分趟，Some 时以指定出发城市全量重分
#[tauri::command]
fn segment_trips(
    match_results: Vec<MatchResult>,
    origin: Option<String>,
) -> Result<matching::segment::SegmentResult, String> {
    Ok(matching::segment::segment_trips(
        &match_results,
        origin.as_deref(),
    ))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init());

    // updater 只在桌面注册：移动端没有自更新机制，而且它的 reqwest 用 `rustls-no-provider`，
    // Android 上缺 crypto provider 会在初始化构建 Client 时 panic。
    // 详见 Cargo.toml 里 `[target.'cfg(not(target_os = "android"))'.dependencies]` 的说明。
    #[cfg(not(target_os = "android"))]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .manage(AppState {
            ocr_engine: AsyncMutex::new(OcrEngine::uninitialized()),
        })
        .invoke_handler(tauri::generate_handler![
            ocr_health,
            ocr_recognize_image,
            ocr_recognize_pdf,
            download_ocr_models,
            get_ocr_model_config,
            set_ocr_model_config,
            get_reimbursement_config,
            set_reimbursement_config,
            get_builtin_hotel_standards,
            recognize_invoice,
            batch_recognize,
            recognize_itinerary,
            recognize_water_bills,
            match_water_bills,
            import_wechat_bill,
            import_alipay_bill,
            import_bill,
            auto_match,
            manual_match,
            generate_form_pdf,
            generate_comparison_pdf,
            generate_comparison_xlsx,
            generate_comparison_image_pdf,
            generate_comparison_html,
            generate_reimbursement_html,
            render_reimbursement_html,
            preview_reimbursement_form,
            generate_reimbursement_xlsx,
            collect_files,
            batch_global_import,
            render_pdf_preview,
            debug_extract_texts,
            open_file_with_system,
            stage_input_file_bytes,
            get_export_dir,
            pick_input_directory,
            library_list,
            library_add,
            library_remove,
            library_export_zip,
            take_shared_files,
            state_load,
            state_save,
            state_clear,
            publish_output_file,
            segment_trips,
            updater_portable::portable_check_update,
            updater_portable::portable_download_update,
            updater_portable::portable_install,
        ])
        .setup(|app| {
            let app_handle = app.handle().clone();

            // 初始化 OCR 引擎：优先用户下载的模型，其次打包内置模型
            let engine = match ocr::model_downloader::find_models_dir(&app_handle) {
                Some(dir) => {
                    let dir_str = dir.to_string_lossy().to_string();
                    match OcrEngine::new(&dir_str) {
                        Ok(e) => {
                            if e.health().unwrap_or(false) {
                                println!("OCR engine initialized from: {}", dir_str);
                            }
                            e
                        }
                        Err(e) => {
                            eprintln!("Warning: OCR init failed ({}): {}", dir_str, e);
                            OcrEngine::uninitialized()
                        }
                    }
                }
                None => {
                    eprintln!("OCR models not found. 可在首页点击「下载OCR模型」在线下载。");
                    OcrEngine::uninitialized()
                }
            };

            let state = app.state::<AppState>();
            *state.ocr_engine.blocking_lock() = engine;

            // 把 AppHandle 交给分享入口：JNI 回调要靠它 emit "library://shared" 事件
            platform::register_share_intent(&app_handle);

            // 加载报销标准配置到进程内全局状态（启动时生效）
            let cfg = reimbursement_config::load_config(&app_handle);
            reimbursement_config::apply_config(&cfg);

            #[cfg(debug_assertions)]
            {
                let window = app.get_webview_window("main").unwrap();
                window.open_devtools();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
