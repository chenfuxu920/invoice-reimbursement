//! 对账单/对照材料三者同序：对照 PDF、对照 HTML、信息对照单 XLSX。
//!
//! 规则：先按发票类别（车、船票 → 飞机票 → 保险费 → 订（退、改签）票 → 市内交通费
//!       → 高速通行费 → 住宿费 → 餐补 → 其他），同类别内按业务时间从早到晚：
//!       车船票/飞机票看票面出行日期，高速通行费看通行时间，住宿费看入住日期，
//!       市内交通看最早行程时间，其余看开票日期。
//!
//! 断言：同一组乱序输入，三种导出的顺序完全一致且符合上述规则。

use std::path::Path;

use calamine::{open_workbook_auto, Reader};
use invoice_reimbursement_lib::models::invoice::{
    HotelDetail, Invoice, InvoiceCategory, InvoiceSource, Itinerary,
};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::{
    comparison_html_generator, comparison_image_pdf_generator, comparison_xlsx_generator,
};
use lopdf::{Dictionary, Object, Stream};

/// 造一张最小单页 PDF，内容流里埋一个唯一标记（PDF 会原样保留内容流）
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

fn d(y: i32, m: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// 造一张发票：发票号码 = `mark`（PDF 内容流标记、HTML 图片名、XLSX 发票号都用它）
fn make_invoice(category: InvoiceCategory, mark: &str, invoice_date: chrono::NaiveDate) -> Invoice {
    Invoice {
        id: mark.to_string(),
        invoice_number: mark.to_string(),
        amount: 100.0,
        seller_name: "测试销售方".to_string(),
        item_name: "测试项目".to_string(),
        date: invoice_date,
        travel_date: None,
        travel_time: None,
        category,
        source: InvoiceSource::Manual,
        itineraries: vec![],
        itinerary_file: None,
        water_bills: vec![],
        remarks: String::new(),
        hotel_detail: None,
        departure_city: None,
        arrival_city: None,
        toll_travel_time: None,
    }
}

fn make_match(invoice: Invoice) -> MatchResult {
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

/// 覆盖各类别业务时间字段的乱序样本 + 期望顺序
const EXPECTED: &[&str] = &[
    "INV_TRAIN_0517",   // 车船票：出行日期 05-17
    "INV_TRAIN_0518",   // 车船票：出行日期 05-18
    "INV_FLIGHT_0516",  // 飞机票：出行日期 05-16（类别在车船票之后）
    "INV_CITY_0516",    // 市内交通：最早行程 05-16
    "INV_TOLL_0518",    // 高速通行费：通行时间 05-18
    "INV_HOTEL_0517",   // 住宿费：入住 05-17
    "INV_HOTEL_0519",   // 住宿费：入住 05-19
    "INV_MEAL_0518",    // 餐补：开票日期 05-18
];

/// 故意乱序：住宿 → 餐补 → 车票(晚) → 通行费 → 市内交通 → 住宿(早) → 机票 → 车票(早)
fn build_samples(dir: &Path) -> Vec<MatchResult> {
    let mut results = Vec::new();

    // 每张发票配一张独立的合成 PDF（发票影像页），发票号码同时是内容流标记
    let mut push = |mut inv: Invoice| {
        let pdf = dir.join(format!("{}.pdf", inv.invoice_number));
        write_marked_pdf(&pdf, &inv.invoice_number);
        inv.source = InvoiceSource::Pdf(pdf.to_string_lossy().to_string());
        results.push(make_match(inv));
    };

    // 1. 住宿 05-19（开票 05-20）
    let mut hotel_late = make_invoice(InvoiceCategory::Hotel, "INV_HOTEL_0519", d(2026, 5, 20));
    hotel_late.hotel_detail = Some(HotelDetail {
        check_in: Some(d(2026, 5, 19)),
        check_out: Some(d(2026, 5, 20)),
        nights: 1,
        nightly_rate: 100.0,
    });
    push(hotel_late);

    // 2. 餐补 05-18
    push(make_invoice(
        InvoiceCategory::Meal,
        "INV_MEAL_0518",
        d(2026, 5, 18),
    ));

    // 3. 车船票：开票 05-20，出行 05-18
    let mut train_late = make_invoice(InvoiceCategory::Train, "INV_TRAIN_0518", d(2026, 5, 20));
    train_late.travel_date = Some(d(2026, 5, 18));
    push(train_late);

    // 4. 高速通行费：开票 05-20，通行 05-18
    let mut toll = make_invoice(InvoiceCategory::Toll, "INV_TOLL_0518", d(2026, 5, 20));
    toll.toll_travel_time = Some(d(2026, 5, 18).and_hms_opt(10, 0, 0).unwrap());
    push(toll);

    // 5. 市内交通：开票 05-20，最早行程 05-16
    let mut city = make_invoice(InvoiceCategory::CityTransport, "INV_CITY_0516", d(2026, 5, 20));
    city.itineraries = vec![Itinerary {
        date_time: "05-16 09:00".to_string(),
        provider: "滴滴".to_string(),
        pickup: "A".to_string(),
        dropoff: "B".to_string(),
        amount: 30.0,
        city: String::new(),
        incomplete_fields: vec![],
    row_pos: None,
    }];
    push(city);

    // 6. 住宿 05-17（开票 05-18）
    let mut hotel_early = make_invoice(InvoiceCategory::Hotel, "INV_HOTEL_0517", d(2026, 5, 18));
    hotel_early.hotel_detail = Some(HotelDetail {
        check_in: Some(d(2026, 5, 17)),
        check_out: Some(d(2026, 5, 18)),
        nights: 1,
        nightly_rate: 100.0,
    });
    push(hotel_early);

    // 7. 飞机票：开票 05-19，出行 05-16
    let mut flight = make_invoice(InvoiceCategory::Flight, "INV_FLIGHT_0516", d(2026, 5, 19));
    flight.travel_date = Some(d(2026, 5, 16));
    push(flight);

    // 8. 车船票：开票 05-20，出行 05-17
    let mut train_early = make_invoice(InvoiceCategory::Train, "INV_TRAIN_0517", d(2026, 5, 20));
    train_early.travel_date = Some(d(2026, 5, 17));
    push(train_early);

    results
}

/// 对照 PDF：逐页读出内容流里的发票标记（空白页/表格页返回空串）
fn pdf_marks(path: &Path) -> Vec<String> {
    let doc = lopdf::Document::load(path).unwrap();
    let mut marks = Vec::new();
    for page_no in 1..=doc.get_pages().len() as u32 {
        let page_id = doc.get_pages()[&page_no];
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
                Some(Object::Array(arr)) => stack.extend(arr.into_iter().rev().map(Some)),
                _ => {}
            }
        }
        let text = String::from_utf8_lossy(&body);
        let mark = EXPECTED
            .iter()
            .find(|m| text.contains(*m))
            .map(|m| m.to_string())
            .unwrap_or_default();
        marks.push(mark);
    }
    marks.retain(|m| !m.is_empty());
    marks
}

/// 对照 HTML：按出现顺序取发票图片名（`<发票号码>_p0.png`）对应的标记
fn html_marks(path: &Path) -> Vec<String> {
    let html = std::fs::read_to_string(path).unwrap();
    let mut marks: Vec<(usize, String)> = Vec::new();
    for mark in EXPECTED {
        if let Some(pos) = html.find(&format!("{mark}_p0.png")) {
            marks.push((pos, mark.to_string()));
        }
    }
    marks.sort();
    marks.into_iter().map(|(_, m)| m).collect()
}

/// 信息对照单 XLSX：读出「发票号码」列（跳过标题/表头/合计行）
fn xlsx_marks(path: &Path) -> Vec<String> {
    let mut workbook = open_workbook_auto(path).unwrap();
    let range = workbook.worksheet_range("完整信息对照单").unwrap();
    range
        .rows()
        .skip(2)
        .filter_map(|row| row.get(1).map(|c| c.to_string()))
        .filter(|s| s.starts_with("INV_"))
        .collect()
}

#[test]
fn all_three_exports_share_the_same_order() {
    let dir = std::env::temp_dir().join(format!("statement_order_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out_dir = dir.join("html");
    std::fs::create_dir_all(&out_dir).unwrap();

    let results = build_samples(&dir);

    // 1. 对照 PDF
    let pdf_path = dir.join("对照表含图片.pdf");
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &results,
        "",
        &pdf_path.to_string_lossy(),
        None,
    )
    .unwrap();
    let pdf_order = pdf_marks(&pdf_path);
    assert_eq!(pdf_order, EXPECTED, "对照 PDF 页序应按类别 → 业务时间");

    // 2. 对照 HTML
    let html_path =
        comparison_html_generator::generate_comparison_html(&results, "", &out_dir.to_string_lossy(), 30)
            .unwrap();
    let html_order = html_marks(Path::new(&html_path));
    assert_eq!(html_order, EXPECTED, "对照 HTML 页序应与对照 PDF 一致");

    // 3. 信息对照单 XLSX
    let xlsx_path = dir.join("信息对照单.xlsx");
    comparison_xlsx_generator::generate_comparison_xlsx(&results, &xlsx_path.to_string_lossy())
        .unwrap();
    let xlsx_order = xlsx_marks(&xlsx_path);
    assert_eq!(xlsx_order, EXPECTED, "信息对照单行序应与对照 PDF / HTML 一致");

    let _ = std::fs::remove_dir_all(&dir);
}
