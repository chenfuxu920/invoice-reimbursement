//! 对照单 PDF：各页发票按类别排序。
//!
//! 顺序：车、船票 → 飞机票 → 保险费 → 订（退、改签）票 → 市内交通费
//!       → 高速通行费 → 住宿费 → 餐饮费 → 其他
//!
//! 断言：输入故意打乱类别顺序，导出后页面仍按上述类别顺序排列；
//!       住宿类内部按住宿日期（入住日期）从早到晚排列，其余类别保持输入顺序（稳定排序）。

use std::path::Path;

use invoice_reimbursement_lib::models::invoice::{
    HotelDetail, Invoice, InvoiceCategory, InvoiceSource,
};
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

fn date(y: i32, m: u32, d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// 造一张住宿发票：`check_in` 为票面解析出的入住日期（None = 没解析出住宿日期），
/// `invoice_date` 为开票日期（住宿日期缺失时的兜底排序依据）。
fn make_hotel_match(
    pdf: &Path,
    check_in: Option<chrono::NaiveDate>,
    invoice_date: chrono::NaiveDate,
) -> MatchResult {
    let mut m = make_match(InvoiceCategory::Hotel, pdf);
    m.invoice.date = invoice_date;
    m.invoice.hotel_detail = Some(HotelDetail {
        check_in,
        check_out: check_in.map(|d| d + chrono::Duration::days(1)),
        nights: 1,
        nightly_rate: 100.0,
    });
    m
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

    // 同为住宿，两张发票用不同标记区分先后：都没有住宿日期、开票日期相同时，期望保持输入顺序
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
        "车船票排最前；住宿排序键相同（都无住宿日期、开票日期一致）时保持输入顺序"
    );
}

/// 住宿发票按住宿日期（入住日期）从早到晚排列：输入故意乱序，导出后页序必须升序。
#[test]
fn hotel_pages_sorted_by_check_in_date() {
    let dir = std::env::temp_dir().join(format!("cmp_hotel_date_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");

    let may19 = dir.join("h19.pdf");
    let may17 = dir.join("h17.pdf");
    let may20 = dir.join("h20.pdf");
    let train = dir.join("train.pdf");
    write_marked_pdf(&may19, "MARK_LODGE_B");
    write_marked_pdf(&may17, "MARK_LODGE_A");
    write_marked_pdf(&may20, "MARK_LODGE_C");
    write_marked_pdf(&train, "MARK_TRAIN");

    // 输入顺序：住宿 05-19 → 车票 → 住宿 05-20 → 住宿 05-17
    let results = vec![
        make_hotel_match(&may19, Some(date(2026, 5, 19)), date(2026, 5, 20)),
        make_match(InvoiceCategory::Train, &train),
        make_hotel_match(&may20, Some(date(2026, 5, 20)), date(2026, 5, 21)),
        make_hotel_match(&may17, Some(date(2026, 5, 17)), date(2026, 5, 18)),
    ];

    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &results,
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 4, "4 张发票应生成 4 页");
    assert_eq!(
        page_marks(
            &doc,
            &["MARK_TRAIN", "MARK_LODGE_A", "MARK_LODGE_B", "MARK_LODGE_C"]
        ),
        vec!["MARK_TRAIN", "MARK_LODGE_A", "MARK_LODGE_B", "MARK_LODGE_C"],
        "住宿发票页应按入住日期从早到晚排列（05-17 → 05-19 → 05-20），车船票仍在最前"
    );
}

/// 没解析出住宿日期的住宿发票：退回开票日期参与排序，不沉底、不乱序。
#[test]
fn hotel_without_check_in_uses_invoice_date() {
    let dir = std::env::temp_dir().join(format!("cmp_hotel_nodate_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");

    // 缺住宿日期但开票 05-20（晚于另一张的 05-18 入住）
    let no_check_in = dir.join("nodate.pdf");
    let dated = dir.join("dated.pdf");
    write_marked_pdf(&no_check_in, "MARK_LODGE_LATE");
    write_marked_pdf(&dated, "MARK_LODGE_EARLY");

    let results = vec![
        make_hotel_match(&no_check_in, None, date(2026, 5, 20)),
        make_hotel_match(&dated, Some(date(2026, 5, 18)), date(2026, 5, 18)),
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
        page_marks(&doc, &["MARK_LODGE_EARLY", "MARK_LODGE_LATE"]),
        vec!["MARK_LODGE_EARLY", "MARK_LODGE_LATE"],
        "住宿日期缺失时用开票日期排序：05-18 入住的开票 05-18，应排在开票 05-20 的缺日期发票之前"
    );
}

/// 同一天入住的多张住宿发票：保持输入的相对顺序（稳定排序）。
#[test]
fn same_check_in_date_keeps_input_order() {
    let dir = std::env::temp_dir().join(format!("cmp_hotel_same_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");

    let a = dir.join("a.pdf");
    let b = dir.join("b.pdf");
    write_marked_pdf(&a, "MARK_LODGE_FIRST");
    write_marked_pdf(&b, "MARK_LODGE_SECOND");

    let results = vec![
        make_hotel_match(&a, Some(date(2026, 5, 17)), date(2026, 5, 18)),
        make_hotel_match(&b, Some(date(2026, 5, 17)), date(2026, 5, 18)),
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
        page_marks(&doc, &["MARK_LODGE_FIRST", "MARK_LODGE_SECOND"]),
        vec!["MARK_LODGE_FIRST", "MARK_LODGE_SECOND"],
        "入住日期相同的住宿发票保持输入顺序"
    );
}
