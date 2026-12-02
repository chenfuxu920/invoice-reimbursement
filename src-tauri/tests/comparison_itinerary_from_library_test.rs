//! 对照表导出：行程单必须能从**文件库的哈希目录**里找到。
//!
//! 文件库把每个文件按内容哈希存进独立子目录（`library/blobs/<sha256 前 16 位>/<原名>`，
//! 见 `src/library.rs` 的 `ingest_one`），所以发票与行程单入库后**必然不在同一目录**。
//! 而行程单只按文件名记在 `invoice.itinerary_file` 上，导出端若只做
//! `invoice_dir.join(文件名)`，就永远找不到行程单 → 对照 PDF 里只剩发票页。
//!
//! 断言：
//!   1. 行程单在库内另一个哈希目录时，仍要嵌入行程单页，不能退回「只有发票页」
//!   2. 行程单与发票同目录的老数据（手工整理的文件夹）行为不变
//!   3. `itinerary_file` 已经是绝对路径时直接用，不再拼接

use invoice_reimbursement_lib::models::invoice::{
    Invoice, InvoiceCategory, InvoiceSource, Itinerary,
};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::comparison_image_pdf_generator;
use lopdf::{Dictionary, Object, Stream};
use std::fs;
use std::path::{Path, PathBuf};

/// 造一张最小单页 PDF（无文字层，模拟扫描件行程单）
fn write_min_pdf(path: &Path) {
    let mut doc = lopdf::Document::with_version("1.5");
    let pages_id = doc.add_object(lopdf::dictionary! {
        "Type" => "Pages",
        "Kids" => vec![Object::Integer(0)],
        "Count" => 1
    });
    let content_id = doc.add_object(Stream::new(
        Dictionary::new(),
        b"1 1 1 rg 0 0 595 842 re f".to_vec(),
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

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn page_count(path: &Path) -> usize {
    lopdf::Document::load(path)
        .unwrap_or_else(|e| panic!("输出 PDF 打不开: {e}"))
        .get_pages()
        .len()
}

fn itinerary(amount: f64) -> Itinerary {
    Itinerary {
        date_time: "05-17 09:30".to_string(),
        provider: "滴滴快车".to_string(),
        pickup: "长沙南站".to_string(),
        dropoff: "五一广场".to_string(),
        amount,
        city: "长沙市".to_string(),
        incomplete_fields: vec![],
        row_pos: None,
    }
}

/// `payments` 为空 → 没有任何支付单号，导出只该有「发票页 + 行程单页」两页
fn make_match(invoice_pdf: &Path, itinerary_file: String) -> MatchResult {
    let invoice = Invoice {
        water_bills: Vec::new(),
        id: "inv-city".to_string(),
        invoice_number: "26437000000190130662".to_string(),
        amount: 35.6,
        seller_name: "湖南滴滴出行科技有限公司".to_string(),
        item_name: "运输服务".to_string(),
        date: chrono::NaiveDate::from_ymd_opt(2026, 5, 17).unwrap(),
        travel_date: None,
        travel_time: None,
        category: InvoiceCategory::CityTransport,
        source: InvoiceSource::Pdf(invoice_pdf.to_string_lossy().to_string()),
        itineraries: vec![itinerary(35.6)],
        itinerary_file: Some(itinerary_file),
        remarks: String::new(),
        hotel_detail: None,
        departure_city: None,
        arrival_city: None,
        toll_travel_time: None,
    };
    MatchResult {
        invoice_id: invoice.id.clone(),
        invoice,
        payment_ids: vec![],
        payments: vec![],
        match_type: MatchType::Unmatched,
        confidence: 1.0,
        amount_diff: 0.0,
        itinerary_payment_pairs: vec![],
        shared_payment_ids: vec![],
        shared_from_invoice_id: None,
    }
}

fn export(match_result: MatchResult, invoice_dir: &Path, out: &Path) {
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[match_result],
        &invoice_dir.to_string_lossy(),
        &out.to_string_lossy(),
        None,
    )
    .unwrap();
}

/// 手机/新桌面版的实际形状：文件全在文件库，发票与行程单各占一个哈希目录。
#[test]
fn itinerary_in_another_library_blob_is_still_embedded() {
    let root = temp_dir("itin_other_blob");
    let blobs = root.join("library").join("blobs");
    let inv_dir = blobs.join("a1b2c3d4e5f60718");
    let itin_dir = blobs.join("0f1e2d3c4b5a6978");
    fs::create_dir_all(&inv_dir).unwrap();
    fs::create_dir_all(&itin_dir).unwrap();
    let invoice_pdf = inv_dir.join("滴滴电子发票C.pdf");
    let itinerary_name = "滴滴出行行程报销单A.pdf".to_string();
    write_min_pdf(&invoice_pdf);
    write_min_pdf(&itin_dir.join(&itinerary_name));

    let out = root.join("对照表.pdf");
    // 前端 invoiceDirFrom() 推出的就是**发票**所在目录，行程单不在里面
    export(make_match(&invoice_pdf, itinerary_name), &inv_dir, &out);

    assert_eq!(
        page_count(&out),
        2,
        "行程单在文件库另一个哈希目录时也必须嵌入（发票 1 页 + 行程单 1 页）"
    );
}

/// 老数据 / 手工整理：发票与行程单同在一个文件夹，行为不能变。
#[test]
fn itinerary_in_same_dir_still_embedded() {
    let root = temp_dir("itin_same_dir");
    let invoice_pdf = root.join("滴滴电子发票C.pdf");
    let itinerary_name = "滴滴出行行程报销单A.pdf".to_string();
    write_min_pdf(&invoice_pdf);
    write_min_pdf(&root.join(&itinerary_name));

    let out = root.join("对照表.pdf");
    export(make_match(&invoice_pdf, itinerary_name), &root, &out);

    assert_eq!(page_count(&out), 2, "同目录行程单应照旧嵌入");
}

/// `itinerary_file` 存的是完整路径时（新版解析可以这么存）直接用。
#[test]
fn absolute_itinerary_path_is_used_directly() {
    let root = temp_dir("itin_abs_path");
    let inv_dir = root.join("library").join("blobs").join("1111222233334444");
    let itin_dir = root.join("library").join("blobs").join("5555666677778888");
    fs::create_dir_all(&inv_dir).unwrap();
    fs::create_dir_all(&itin_dir).unwrap();
    let invoice_pdf = inv_dir.join("滴滴电子发票C.pdf");
    let itinerary_pdf = itin_dir.join("滴滴出行行程报销单A.pdf");
    write_min_pdf(&invoice_pdf);
    write_min_pdf(&itinerary_pdf);

    let out = root.join("对照表.pdf");
    export(
        make_match(&invoice_pdf, itinerary_pdf.to_string_lossy().to_string()),
        &inv_dir,
        &out,
    );

    assert_eq!(page_count(&out), 2, "绝对路径应直接被采用");
}

/// 行程单真的不存在时，不能凭空多页（保持原有「找不到就跳过」）。
#[test]
fn missing_itinerary_file_adds_no_page() {
    let root = temp_dir("itin_missing");
    let invoice_pdf = root.join("滴滴电子发票C.pdf");
    write_min_pdf(&invoice_pdf);

    let out = root.join("对照表.pdf");
    export(
        make_match(&invoice_pdf, "不存在的行程单.pdf".to_string()),
        &root,
        &out,
    );

    assert_eq!(page_count(&out), 1, "找不到行程单时只应有发票页");
}
