//! 对照 HTML：市内交通发票与行程单 PDF 的配对必须靠发票显式关联的
//! `itinerary_file`，不能靠"目录里的第 N 个行程单"。
//!
//! 背景：对照材料改成"按类别 + 业务时间"排序后，发票在输出里的先后与目录扫描顺序
//! 无关；若仍按顺序取行程单，就会出现 A 发票配上 B 行程单的错配。
//!
//! 断言：两张市内交通发票按最早行程时间排序后，各自仍跟着自己关联的行程单。

use std::path::Path;

use invoice_reimbursement_lib::models::invoice::{Invoice, InvoiceCategory, InvoiceSource, Itinerary};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::comparison_html_generator;
use lopdf::{Dictionary, Object, Stream};

/// 造一张最小单页 PDF（HTML 版会把它渲染成 `<stem>_p0.png`）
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

fn itinerary(date_time: &str) -> Itinerary {
    Itinerary {
        date_time: date_time.to_string(),
        provider: "滴滴".to_string(),
        pickup: "A".to_string(),
        dropoff: "B".to_string(),
        amount: 30.0,
        city: String::new(),
        incomplete_fields: vec![],
    row_pos: None,
    }
}

fn make_match(stem: &str, invoice_pdf: &Path, itinerary_file: &str, earliest: &str) -> MatchResult {
    let invoice = Invoice {
        id: stem.to_string(),
        invoice_number: format!("NO_{stem}"),
        amount: 30.0,
        seller_name: "滴滴出行".to_string(),
        item_name: "网约车".to_string(),
        date: chrono::NaiveDate::from_ymd_opt(2026, 5, 20).unwrap(),
        travel_date: None,
        travel_time: None,
        category: InvoiceCategory::CityTransport,
        source: InvoiceSource::Pdf(invoice_pdf.to_string_lossy().to_string()),
        itineraries: vec![itinerary(earliest)],
        itinerary_file: Some(itinerary_file.to_string()),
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

#[test]
fn itinerary_pdf_follows_its_own_invoice_after_reordering() {
    let dir = std::env::temp_dir().join(format!("html_itinerary_pair_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let inv_dir = dir.join("invoices"); // 发票 PDF
    let itin_dir = dir.join("itineraries"); // 行程单 PDF（= invoice_dir）
    let out_dir = dir.join("html");
    for d in [&inv_dir, &itin_dir, &out_dir] {
        std::fs::create_dir_all(d).unwrap();
    }

    // 目录里两个行程单：按文件名排序 it_a.pdf < it_b.pdf
    let it_a = itin_dir.join("it_a.pdf");
    let it_b = itin_dir.join("it_b.pdf");
    write_min_pdf(&it_a);
    write_min_pdf(&it_b);

    // 发票 X（行程 05-16，排前）关联 it_b；发票 Y（行程 05-17，排后）关联 it_a
    let inv_x = inv_dir.join("inv_x.pdf");
    let inv_y = inv_dir.join("inv_y.pdf");
    write_min_pdf(&inv_x);
    write_min_pdf(&inv_y);

    // 输入顺序故意与排序结果相反：先 Y 后 X
    let results = vec![
        make_match("inv_y", &inv_y, "it_a.pdf", "05-17 09:00"),
        make_match("inv_x", &inv_x, "it_b.pdf", "05-16 09:00"),
    ];

    let html_path = comparison_html_generator::generate_comparison_html(
        &results,
        &itin_dir.to_string_lossy(),
        &out_dir.to_string_lossy(),
        30,
    )
    .unwrap();
    let html = std::fs::read_to_string(&html_path).unwrap();

    let pos = |file: &str| {
        html.find(file)
            .unwrap_or_else(|| panic!("HTML 中应包含 {file}\n{html}"))
    };
    let (x, y) = (pos("inv_x_p0.png"), pos("inv_y_p0.png"));
    let (a, b) = (pos("it_a_p0.png"), pos("it_b_p0.png"));

    assert!(x < y, "行程更早的发票 inv_x 应排在 inv_y 之前");
    assert!(
        x < b && b < y,
        "inv_x 后面必须紧跟它自己关联的 it_b.pdf 行程单（实际顺序 x={x}, b={b}, y={y}）"
    );
    assert!(
        y < a,
        "inv_y 后面必须紧跟它自己关联的 it_a.pdf 行程单（实际顺序 y={y}, a={a}）"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
