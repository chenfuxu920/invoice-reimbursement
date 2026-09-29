//! 对照单 PDF：每一页右下角都要有页码（`第N页/共M页`）。
//!
//! 断言两件事：
//! 1. 每页都能提取到本页页码文字，且页数与总页数一致
//! 2. 页码落在右下角（右边距对齐、贴近页底），不侵入票面版心

use invoice_reimbursement_lib::models::invoice::{
    Invoice, InvoiceCategory, InvoiceSource,
};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::comparison_image_pdf_generator;
use lopdf::{Dictionary, Object, Stream};
use std::path::Path;

/// 造一张最小的合法单页 PDF 当发票源文件（纯矢量、无文字）
fn write_min_pdf(path: &Path) {
    let mut doc = lopdf::Document::with_version("1.5");
    let pages_id = doc.add_object(lopdf::dictionary! {
        "Type" => "Pages",
        "Kids" => vec![Object::Integer(0)],
        "Count" => 1
    });
    let content_id = doc.add_object(Stream::new(
        Dictionary::new(),
        b"1 1 1 rg 0 0 595 842 re f\n0 0 0 RG 2 w 50 50 m 300 300 l S".to_vec(),
    ));
    let resources_id = doc.add_object(lopdf::dictionary! {});
    let page_id = doc.add_object(lopdf::dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(595), Object::Integer(842)],
        "Contents" => content_id,
        "Resources" => resources_id
    });
    {
        let pages = doc.get_object_mut(pages_id).unwrap().as_dict_mut().unwrap();
        pages.set("Kids", vec![Object::Reference(page_id)]);
    }
    let catalog_id = doc.add_object(lopdf::dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).unwrap();
}

fn write_png(path: &Path) {
    let img = image::RgbImage::from_fn(64, 48, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    img.save(path).unwrap();
}

fn make_match(pdf: &Path, water_bills: Vec<String>) -> MatchResult {
    let invoice = Invoice {
        id: "inv1".to_string(),
        invoice_number: "26512000002038107556".to_string(),
        amount: 480.0,
        seller_name: "华住酒店".to_string(),
        item_name: "住宿费".to_string(),
        date: chrono::NaiveDate::from_ymd_opt(2026, 5, 17).unwrap(),
        travel_date: None,
        travel_time: None,
        category: InvoiceCategory::Hotel,
        source: InvoiceSource::Pdf(pdf.to_string_lossy().to_string()),
        itineraries: vec![],
        itinerary_file: None,
        water_bills,
        remarks: String::new(),
        hotel_detail: None,
        departure_city: None,
        arrival_city: None,
        toll_travel_time: None,
    };
    MatchResult {
        invoice_id: "inv1".to_string(),
        invoice,
        payment_ids: vec![],
        payments: vec![],
        match_type: MatchType::OneToOne,
        confidence: 1.0,
        amount_diff: 0.0,
        itinerary_payment_pairs: vec![],
        shared_payment_ids: vec![],
        shared_from_invoice_id: None,
    }
}

/// 提取每页文字（按页号聚合，忽略词间切分差异）
fn page_texts(path: &str) -> Vec<(u32, String)> {
    let words = invoice_reimbursement_lib::pdf::text_extractor::extract_raw_words_debug(path)
        .unwrap_or_else(|e| panic!("输出 PDF 文字提取失败: {e}"));
    let mut pages: Vec<(u32, String)> = Vec::new();
    for (text, _, _, _, _, page_no) in words {
        match pages.iter_mut().find(|(p, _)| *p == page_no) {
            Some((_, s)) => s.push_str(&text),
            None => pages.push((page_no, text)),
        }
    }
    pages.sort_by_key(|(p, _)| *p);
    pages
}

#[test]
fn every_page_has_bottom_right_page_number() {
    let dir = std::env::temp_dir().join(format!("pgnum_case_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.png");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png(&water_bill);

    // 2 页：发票页 + 水单页
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[make_match(
            &invoice_pdf,
            vec![water_bill.to_string_lossy().to_string()],
        )],
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let texts = page_texts(&out.to_string_lossy());
    assert_eq!(texts.len(), 2, "发票页 + 水单页共 2 页，实际 {:?}", texts);

    let total = texts.len();
    for (i, (page_no, text)) in texts.iter().enumerate() {
        let label = format!("第{}页/共{}页", i + 1, total);
        assert!(
            text.contains(&label),
            "第 {} 页应包含页码 `{label}`，实际提取到 `{text}`",
            page_no
        );
    }

    // 页码位置：右下角（右边距 8mm 内、贴页底）
    let words = invoice_reimbursement_lib::pdf::text_extractor::extract_raw_words_debug(
        &out.to_string_lossy(),
    )
    .unwrap();
    let mut found = 0;
    for (text, _, top, x1, bottom, page_no) in &words {
        if !text.contains('第') {
            continue;
        }
        found += 1;
        assert!(
            *x1 > 750.0,
            "第 {page_no} 页页码应右对齐到右边距（x1={x1} 应 > 750，页宽 842）"
        );
        assert!(
            *top > 540.0 && *bottom < 595.0,
            "第 {page_no} 页页码应贴页底（top={top}, bottom={bottom}，页高 595）"
        );
    }
    assert_eq!(found, 2, "两页都应有页码文字");

    std::fs::remove_dir_all(&dir).ok();
}
