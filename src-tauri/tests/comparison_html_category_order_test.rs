//! 对照单 HTML：各页发票同样按类别排序，与 PDF 版保持一致。
//!
//! 顺序：车、船票 → 飞机票 → 保险费 → 订（退、改签）票 → 市内交通费
//!       → 高速通行费 → 住宿费 → 餐饮费 → 其他
//!
//! 断言：输入故意打乱，导出的 HTML 中发票图片仍按类别顺序出现。

use std::path::Path;

use invoice_reimbursement_lib::models::invoice::{Invoice, InvoiceCategory, InvoiceSource};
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

#[test]
fn html_blocks_sorted_by_category() {
    let dir = std::env::temp_dir().join(format!("cmp_html_order_{}", std::process::id()));
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&out_dir).unwrap();

    // 故意打乱：住宿 → 其他 → 车船票 → 保险 → 飞机票
    let shuffled: Vec<(InvoiceCategory, &'static str)> = vec![
        (InvoiceCategory::Hotel, "hotel"),
        (InvoiceCategory::Other, "other"),
        (InvoiceCategory::Train, "train"),
        (InvoiceCategory::Insurance, "insurance"),
        (InvoiceCategory::Flight, "flight"),
    ];

    let mut results = Vec::new();
    for (i, (category, stem)) in shuffled.iter().enumerate() {
        let pdf = dir.join(format!("inv{i}_{stem}.pdf"));
        write_min_pdf(&pdf);
        results.push(make_match(category.clone(), &pdf));
    }

    let html_path =
        comparison_html_generator::generate_comparison_html(&results, "", &out_dir.to_string_lossy(), 30)
            .unwrap();
    let html = std::fs::read_to_string(&html_path).unwrap();

    let pos = |file: &str| {
        html.find(file)
            .unwrap_or_else(|| panic!("HTML 中应包含 {file}"))
    };
    // 输入顺序：0 hotel, 1 other, 2 train, 3 insurance, 4 flight
    let (train, flight, insurance, hotel, other) = (
        pos("inv2_train_p0.png"),
        pos("inv4_flight_p0.png"),
        pos("inv3_insurance_p0.png"),
        pos("inv0_hotel_p0.png"),
        pos("inv1_other_p0.png"),
    );
    assert!(
        train < flight && flight < insurance,
        "车船票应在飞机票之前，飞机票应在保险费之前"
    );
    assert!(
        insurance < hotel && hotel < other,
        "保险费应在住宿费之前，住宿费应在其他之前"
    );
}
