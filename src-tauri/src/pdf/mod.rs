pub mod cjk_font;
pub mod comparison_generator;
pub mod comparison_html_generator;
pub mod comparison_image_pdf_generator;
pub mod comparison_xlsx_generator;
pub mod debug_extract;
pub mod export_order;
pub mod font_source;
pub mod form_builder;
pub mod form_generator;
pub mod form_html_generator;
pub mod form_xlsx_generator;
pub mod image_embedder;
pub mod invoice_pipeline;
// medpdf 两个基础函数的本地等价实现（去掉 fontconfig/freetype 传递依赖，Android 交叉编译需要）
pub mod medpdf_compat;
pub mod text_extractor;
pub mod water_bill;
mod xlsx_autofit;

pub use comparison_xlsx_generator::generate_comparison_xlsx;

/// 定位发票关联的行程单 PDF。
///
/// 行程单只按文件名记在 `invoice.itinerary_file` 上，而文件库把每个文件按内容哈希存进
/// 独立子目录（`library/blobs/<sha256 前 16 位>/<原名>`，见 `library.rs::ingest_one`），
/// 所以发票与行程单入库后**必然不在同一目录**。只做 `invoice_dir.join(文件名)` 会永远
/// 找不到行程单，对照表里就只剩发票页。按「绝对路径 → 发票同目录 → 库内哈希目录」依次
/// 查找，兼容新版解析（可存路径）、手工整理的文件夹（同目录）与文件库三种形态。
pub fn resolve_itinerary_pdf(
    invoice_dir: &str,
    itinerary_file: &str,
) -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};

    // 1) 已经是绝对路径（新版解析可以直接把完整路径存进 itinerary_file）
    let as_path = Path::new(itinerary_file);
    if as_path.is_absolute() && as_path.is_file() {
        return Some(as_path.to_path_buf());
    }

    // 2) 与发票同目录（手工整理的报销文件夹）
    let direct = Path::new(invoice_dir).join(itinerary_file);
    if direct.is_file() {
        return Some(direct);
    }

    // 3) 文件库：从发票目录向上找到 `blobs`，再在它下面的哈希子目录里找同名文件
    let file_name = as_path.file_name()?;
    let mut blobs: Option<PathBuf> = None;
    let mut cur = Some(Path::new(invoice_dir));
    while let Some(dir) = cur {
        if dir.file_name().map(|n| n == "blobs").unwrap_or(false) {
            blobs = Some(dir.to_path_buf());
            break;
        }
        cur = dir.parent();
    }
    let blobs = blobs?;

    let mut hits: Vec<PathBuf> = std::fs::read_dir(&blobs)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(file_name))
        .filter(|candidate| candidate.is_file())
        .collect();
    // 同名文件理论上只会有一份（同内容去重），真出现多份时按路径排序取第一个，保证确定性
    hits.sort();
    hits.into_iter().next()
}
pub use form_builder::build_reimbursement_form;
pub use form_xlsx_generator::generate_reimbursement_xlsx;
pub use image_embedder::{
    is_supported_image, render_pdf_all_pages_to_pngs, render_pdf_page_to_png,
};
pub use invoice_pipeline::{
    pair_invoices_with_itineraries, parse_all_from_dir, parse_invoice_from_image,
    parse_invoice_from_pdf, parse_itinerary_from_pdf, ExtractionConfig, ItineraryDoc, ParseResult,
};
