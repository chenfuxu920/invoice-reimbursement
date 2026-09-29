//! 调试工具：dump 任意票据文件（图片 / PDF）的 OCR 文本。
//!
//! 发票 PDF 走 pdfplumber 优先、OCR 回退（与正式解析同路径），图片直接 OCR。
//! 用法：dump_doc_ocr <path> [--invoice]
use invoice_reimbursement_lib::models::invoice::Invoice;
use invoice_reimbursement_lib::ocr::OcrEngine;
use invoice_reimbursement_lib::pdf::invoice_pipeline;

fn is_image(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tiff")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("用法: dump_doc_ocr <path> [--invoice]");
        std::process::exit(1);
    }
    let path = &args[1];
    let want_invoice = args.iter().any(|a| a == "--invoice");

    let mut engine = OcrEngine::new("models").expect("OCR init failed");

    if want_invoice && !is_image(path) {
        match invoice_pipeline::parse_invoice_from_pdf(
            path,
            &mut engine,
            &invoice_pipeline::ExtractionConfig::default(),
        ) {
            Ok(inv) => {
                print_invoice(&inv);
                return;
            }
            Err(e) => eprintln!("(发票解析失败: {}，以下为原始文本)", e),
        }
    }

    let texts = if is_image(path) {
        engine
            .recognize_image(path)
            .map(|r| r.texts)
            .unwrap_or_default()
    } else {
        match invoice_pipeline::extract_text_with_coords_or_fallback(path, &mut engine) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("提取失败: {}", e);
                return;
            }
        }
    };

    println!("=== 文本项 ({} 条) ===", texts.len());
    for (i, item) in texts.iter().enumerate() {
        let xy = item
            .box_coords
            .as_ref()
            .and_then(|v| {
                let pts = v.get("points")?.as_array()?;
                let xs: Vec<f64> = pts.iter().filter_map(|p| p.get("x")?.as_f64()).collect();
                let ys: Vec<f64> = pts.iter().filter_map(|p| p.get("y")?.as_f64()).collect();
                if xs.is_empty() || ys.is_empty() {
                    return None;
                }
                let cx = (xs.iter().cloned().fold(f64::INFINITY, f64::min)
                    + xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
                    / 2.0;
                let cy = (ys.iter().cloned().fold(f64::INFINITY, f64::min)
                    + ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
                    / 2.0;
                let w = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
                    - xs.iter().cloned().fold(f64::INFINITY, f64::min);
                let h = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
                    - ys.iter().cloned().fold(f64::INFINITY, f64::min);
                Some(format!("({:.0},{:.0} {:.0}x{:.0})", cx, cy, w, h))
            })
            .unwrap_or_else(|| "(-,-)".to_string());
        println!("  [{}] {} {} conf:{:.2}", i, xy, item.text, item.confidence);
    }
}

fn print_invoice(inv: &Invoice) {
    println!("=== 发票 ===");
    println!("销售方: {}", inv.seller_name);
    println!("金额: {:.2}", inv.amount);
    println!("类别: {:?}", inv.category);
    println!("开票日期: {}", inv.date);
    println!("备注: {}", inv.remarks);
    match &inv.hotel_detail {
        Some(d) => println!(
            "住宿明细: 入住={:?} 离店={:?} 晚数={} 单价={:.2}",
            d.check_in.map(|c| c.to_string()),
            d.check_out.map(|c| c.to_string()),
            d.nights,
            d.nightly_rate
        ),
        None => println!("住宿明细: 无"),
    }
}
