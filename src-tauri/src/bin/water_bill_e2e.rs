//! 端到端验证工具：真实水单文件 + 真实住宿发票 → 识别 → 匹配。
//!
//! 用法：water_bill_e2e <水单文件...> -- <发票文件...>
//! 或：  water_bill_e2e --invoices <目录> <水单文件...>
use invoice_reimbursement_lib::models::water_bill::{WaterBill, WaterBillMatchLevel};
use invoice_reimbursement_lib::matching::water_bill_matcher::match_water_bills;
use invoice_reimbursement_lib::models::invoice::Invoice;
use invoice_reimbursement_lib::ocr::OcrEngine;
use invoice_reimbursement_lib::parser::water_bill_parser::parse_water_bill_texts;
use invoice_reimbursement_lib::pdf::invoice_pipeline::{self, ExtractionConfig};

fn file_name_of(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

fn is_image(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tiff")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut invoice_paths: Vec<String> = Vec::new();
    let mut bill_paths: Vec<String> = Vec::new();
    let mut after_sep = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            after_sep = true;
        } else if a == "--invoices" {
            i += 1;
            if let Some(dir) = args.get(i) {
                collect_dir(dir, &mut invoice_paths);
            }
        } else if after_sep {
            invoice_paths.push(a.clone());
        } else {
            bill_paths.push(a.clone());
        }
        i += 1;
    }
    if bill_paths.is_empty() {
        eprintln!("用法: water_bill_e2e <水单文件...> [--invoices <发票目录>] [-- <发票文件...>]");
        std::process::exit(1);
    }

    let mut engine = OcrEngine::new("models").expect("OCR 初始化失败");

    println!("══ 1. 水单识别 ══");
    let mut bills: Vec<WaterBill> = Vec::new();
    for p in &bill_paths {
        let texts = if is_image(p) {
            engine
                .recognize_image(p)
                .map(|r| r.texts)
                .unwrap_or_default()
        } else {
            invoice_pipeline::extract_text_with_coords_or_fallback(p, &mut engine)
                .unwrap_or_default()
        };
        let b = parse_water_bill_texts(&texts, &file_name_of(p), p);
        println!(
            "  {}  酒店={} 客人={} 房号={}",
            b.name,
            b.hotel_name.as_deref().unwrap_or("—"),
            b.guest_name.as_deref().unwrap_or("—"),
            b.room_number.as_deref().unwrap_or("—")
        );
        println!(
            "     区间={} ~ {}（{}晚，置信度 {:.0}%）  金额={}  依据={}",
            b.check_in.map(|d| d.to_string()).unwrap_or("?".into()),
            b.check_out.map(|d| d.to_string()).unwrap_or("?".into()),
            b.nights.map(|n| n.to_string()).unwrap_or("?".into()),
            b.confidence * 100.0,
            b.total_amount.map(|a| format!("{:.2}", a)).unwrap_or("?".into()),
            b.date_source.label_zh()
        );
        bills.push(b);
    }

    println!("\n══ 2. 住宿发票解析 ══");
    let mut invoices: Vec<Invoice> = Vec::new();
    for p in &invoice_paths {
        if let Ok(inv) =
            invoice_pipeline::parse_invoice_from_pdf(p, &mut engine, &ExtractionConfig::default())
        {
            if inv.category != invoice_reimbursement_lib::models::invoice::InvoiceCategory::Hotel {
                continue;
            }
            println!(
                "  {}  {:>9.2}  {}",
                file_name_of(p),
                inv.amount,
                inv.hotel_detail
                    .as_ref()
                    .map(|d| format!(
                        "{} ~ {} ({}晚)",
                        d.check_in.map(|c| c.to_string()).unwrap_or("?".into()),
                        d.check_out.map(|c| c.to_string()).unwrap_or("?".into()),
                        d.nights
                    ))
                    .unwrap_or("无入住明细".into())
            );
            invoices.push(inv);
        }
    }
    println!("  住宿发票共 {} 张", invoices.len());

    println!("\n══ 3. 自动匹配 ══");
    let auto = match_water_bills(&mut bills, &invoices);
    for b in &bills {
        let target = b
            .matched_invoice_id
            .as_ref()
            .and_then(|id| invoices.iter().find(|i| &i.id == id));
        println!(
            "  [{}] {} → {}",
            marker(&b.match_level),
            b.name,
            match target {
                Some(inv) => format!(
                    "{}（{} {:.2}，{:?}）",
                    file_name_of(match &inv.source {
                        invoice_reimbursement_lib::models::invoice::InvoiceSource::Pdf(p)
                        | invoice_reimbursement_lib::models::invoice::InvoiceSource::Photo(p) => p,
                        _ => "",
                    }),
                    inv.hotel_detail.as_ref().and_then(|d| d.check_in).map(|c| c.to_string()).unwrap_or("?".into()),
                    inv.amount,
                    inv.hotel_detail.as_ref().and_then(|d| d.check_out).map(|c| c.to_string()).unwrap_or("?".into()),
                ),
                None => "（无）".to_string(),
            }
        );
        if let Some(r) = &b.match_reason {
            println!("        依据：{}", r);
        }
    }
    println!(
        "\n  自动绑定 {} / {} 份（{}）",
        auto.len(),
        bills.len(),
        auto.iter()
            .map(|i| bills[*i].name.clone())
            .collect::<Vec<_>>()
            .join("、")
    );
}

fn marker(level: &WaterBillMatchLevel) -> &'static str {
    match level {
        WaterBillMatchLevel::ExactDateAndAmount => "强",
        WaterBillMatchLevel::ExactDate => "日期",
        WaterBillMatchLevel::OverlapWithAmount => "重叠+金额",
        WaterBillMatchLevel::AmountOnly => "金额",
        WaterBillMatchLevel::Overlap => "待确认",
        WaterBillMatchLevel::None => "未匹配",
    }
}

fn collect_dir(dir: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("pdf")) == Some(true) {
            out.push(p.to_string_lossy().to_string());
        }
    }
    out.sort();
}
