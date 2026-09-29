//! 对照单 PDF：各页发票按类别排序。
//!
//! 顺序：车、船票 → 飞机票 → 保险费 → 订（退、改签）票 → 市内交通费
//!       → 高速通行费 → 住宿费 → 餐饮费 → 其他
//!
//! 断言：输入故意打乱类别顺序，导出后页面仍按上述类别顺序排列；
//!       同类别内保持输入顺序（稳定排序）。

use std::path::Path;

use invoice_reimbursement_lib::models::invoice::{Invoice, InvoiceCategory, InvoiceSource};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::comparison_image_pdf_generator;
use lopdf::{Dictionary, Object, Stream};

/// 造一张最小单页 PDF，内容流里埋一个唯一类别标记（PDF 注释，原样随内容流拷贝）
fn write_marked_pdf(path: &Path, mark: &str) {
    let mut doc = lopdf::Document::with_version("1.5");
    let pages_id = doc.add_object(lopdf::dictionary! {
        "Type" => "Pages",
        "Kids" => vec![Object::Integer(0)],
        "Count" => 1
    });
    let content = format!("1 1 1 rg 0 0 595 842 re f\n% {mark}\n");
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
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

fn make_match(category: InvoiceCategory, pdf: &Path) -> MatchResult {
    let invoice = Invoice {
        id: format!("inv_{}", pdf.file_stem().unwrap().to_string_lossy()),
        invoice_number: "26512000002038107556".to_string(),
        amount: 100.0,
        seller_name: "测试销售方".to_string(),
        item_name: "测试项目".to_string(),
        date: chrono::NaiveDate::from_ymd_opt(2026, 5, 17).unwrap(),
        travel_date: None,
        travel_time: None,
        category,
        source: InvoiceSource::Pdf(pdf.to_string_lossy().to_string()),
        itineraries: vec![],
        itinerary_file: None,
        water_bills: vec![],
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
        match_type: MatchType::OneToOne,
        confidence: 1.0,
        amount_diff: 0.0,
        itinerary_payment_pairs: vec![],
        shared_payment_ids: vec![],
        shared_from_invoice_id: None,
    }
}

/// 收集某一页的全部内容流字节（解压后拼接）
fn page_content(doc: &lopdf::Document, page_no: u32) -> Vec<u8> {
    let page_id = match doc.get_pages().get(&page_no) {
        Some(id) => *id,
        None => return Vec::new(),
    };
    let contents = doc
        .get_object(page_id)
        .ok()
        .and_then(|p| p.as_dict().ok())
        .and_then(|p| p.get(b"Contents").ok())
        .cloned();
    let mut body = Vec::new();
    let mut stack = vec![contents];
    while let Some(o) = stack.pop() {
        match o {
            Some(Object::Reference(id)) => {
                if let Ok(obj) = doc.get_object(id) {
                    stack.push(Some(obj.clone()));
                }
            }
            Some(Object::Stream(mut s)) => {
                let _ = s.decompress();
                body.extend(s.content);
            }
            Some(Object::Array(arr)) => {
                stack.extend(arr.into_iter().rev().map(Some));
            }
            _ => {}
        }
    }
    body
}

/// 逐页读出埋在内容流里的类别标记（在 `marks` 中按顺序取第一个命中的）
fn page_marks(doc: &lopdf::Document, marks: &[&str]) -> Vec<String> {
    (1..=doc.get_pages().len() as u32)
        .map(|n| {
            let body = page_content(doc, n);
            for mark in marks {
                if body.windows(mark.len()).any(|w| w == mark.as_bytes()) {
                    return mark.to_string();
                }
            }
            String::new()
        })
        .collect()
}

/// 全部类别标记（顺序仅用于命中消歧，不表达期望顺序）
const ALL_MARKS: &[&str] = &[
    "MARK_TRAIN",
    "MARK_FLIGHT",
    "MARK_INSURANCE",
    "MARK_TICKET_CHANGE",
    "MARK_CITY_TRANSPORT",
    "MARK_TOLL",
    "MARK_HOTEL",
    "MARK_LODGING",
    "MARK_MEAL",
    "MARK_OTHER",
];

#[test]
fn invoice_pages_sorted_by_category() {
    let dir = std::env::temp_dir().join(format!("cmp_order_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");

    // 故意打乱输入顺序：住宿 → 其他 → 市内交通 → 车船票 → 餐饮 → 高速 → 保险 → 退改签 → 飞机票
    let shuffled: Vec<(InvoiceCategory, &'static str)> = vec![
        (InvoiceCategory::Hotel, "MARK_HOTEL"),
        (InvoiceCategory::Other, "MARK_OTHER"),
        (InvoiceCategory::CityTransport, "MARK_CITY_TRANSPORT"),
        (InvoiceCategory::Train, "MARK_TRAIN"),
        (InvoiceCategory::Meal, "MARK_MEAL"),
        (InvoiceCategory::Toll, "MARK_TOLL"),
        (InvoiceCategory::Insurance, "MARK_INSURANCE"),
        (InvoiceCategory::TicketChange, "MARK_TICKET_CHANGE"),
        (InvoiceCategory::Flight, "MARK_FLIGHT"),
    ];

    let mut results = Vec::new();
    for (i, (category, mark)) in shuffled.iter().enumerate() {
        let pdf = dir.join(format!("inv_{i}.pdf"));
        write_marked_pdf(&pdf, mark);
        results.push(make_match(category.clone(), &pdf));
    }

    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &results,
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 9, "9 张发票应生成 9 页");

    assert_eq!(
        page_marks(&doc, ALL_MARKS),
        vec![
            "MARK_TRAIN",
            "MARK_FLIGHT",
            "MARK_INSURANCE",
            "MARK_TICKET_CHANGE",
            "MARK_CITY_TRANSPORT",
            "MARK_TOLL",
            "MARK_HOTEL",
            "MARK_MEAL",
            "MARK_OTHER",
        ],
        "对照单页面应按类别排序"
    );
}

#[test]
fn same_category_keeps_input_order() {
    let dir = std::env::temp_dir().join(format!("cmp_order_stable_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");

    // 同为住宿，两张发票用不同标记区分先后：期望保持输入顺序
    let first = dir.join("first.pdf");
    let second = dir.join("second.pdf");
    let train = dir.join("train.pdf");
    write_marked_pdf(&first, "MARK_HOTEL");
    write_marked_pdf(&second, "MARK_LODGING");
    write_marked_pdf(&train, "MARK_TRAIN");

    let results = vec![
        make_match(InvoiceCategory::Hotel, &first),
        make_match(InvoiceCategory::Hotel, &second),
        make_match(InvoiceCategory::Train, &train),
    ];

    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &results,
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    assert_eq!(
        page_marks(&doc, &["MARK_TRAIN", "MARK_HOTEL", "MARK_LODGING"]),
        vec!["MARK_TRAIN", "MARK_HOTEL", "MARK_LODGING"],
        "车船票排最前，同类别（住宿）内保持输入顺序"
    );
}
