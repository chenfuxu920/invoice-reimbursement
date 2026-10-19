//! 对照表导出：市内交通的支付单号必须**逐行贴在对应行程旁边**，且与行程单文字同方向。
//!
//! 位置不重新解析：解析行程单时就记下每行的位置（`ItineraryRowPos`：页码 + 行范围 +
//! 行内容右边界，均存比例），导出时直接复用；退而求其次才出独立表格页。
//!
//! 断言：
//!   1. 页数 = 发票页 + 行程单页（有行坐标时不出现表格页）
//!   2. 每条支付单号落在它那条行程行所在的位置（按导出摆放矩阵换算核对）
//!   3. 标注文字与行程单同方向（内容流里的文字矩阵是旋转 90° 的 `0 1 1 0`）
//!   4. 未配上支付的行程不写任何字样
//!   5. 缺行坐标（旧数据 / OCR / 扫描件）→ 回退表格页，单号不丢
//!   6. HTML 版同样是「逐行标注」，且不出现表格页

use invoice_reimbursement_lib::models::invoice::{
    Invoice, InvoiceCategory, InvoiceSource, Itinerary, ItineraryRowPos,
};
use invoice_reimbursement_lib::models::match_result::{
    ItineraryPaymentPair, MatchResult, MatchType,
};
use invoice_reimbursement_lib::models::payment::{PaymentRecord, PaymentSource};
use invoice_reimbursement_lib::parser::itinerary_parser::parse_itinerary_from_tables_sized;
use invoice_reimbursement_lib::pdf::text_extractor::extract_pdf_column_aware_with_norm;
use invoice_reimbursement_lib::pdf::{comparison_html_generator, comparison_image_pdf_generator};
use lopdf::{Dictionary, Object, Stream};
use std::path::{Path, PathBuf};

const ITINERARY: &str = r"C:\Projects\rust-projects\invoice-reimbursement\data\行程单\滴滴\滴滴出行行程报销单A.pdf";
const INVOICE: &str =
    r"C:\Projects\rust-projects\invoice-reimbursement\data\市内交通\滴滴电子发票C.pdf";

/// 已配对的两笔支付单号（28 位微信单号）
const PAY_ID_1: &str = "4200002000000000000000000001";
const PAY_ID_3: &str = "4200002000000000000000000003";
/// 账单里有、但没配上任何行程的支付单号：不应出现在行程单页上（留空）
const PAY_ID_UNPAIRED: &str = "4200002000000000000000099999";

// 导出摆放参数，与 `comparison_image_pdf_generator` 保持一致（核对标注位置用）
const PAGE_W: f32 = 842.0;
const PAGE_H: f32 = 595.0;
const MM: f32 = 72.0 / 25.4;

/// 源页有效区域（CropBox 优先），与导出端 `src_page_box` 同规则
fn src_box_of(pdf: &str, page: u32) -> (f32, f32, f32, f32) {
    let doc = lopdf::Document::load(pdf).unwrap();
    let id = *doc.get_pages().get(&(page + 1)).unwrap();
    let dict = doc.get_object(id).unwrap().as_dict().unwrap();
    let key: &[u8] = if dict.get(b"CropBox").is_ok() {
        b"CropBox"
    } else {
        b"MediaBox"
    };
    let mb = dict.get(key).unwrap().as_array().unwrap();
    (
        mb[0].as_float().unwrap(),
        mb[1].as_float().unwrap(),
        mb[2].as_float().unwrap(),
        mb[3].as_float().unwrap(),
    )
}

/// 行在导出页上的水平范围 `(x_lo, x_hi)`——按导出端 90° 旋转摆放矩阵换算
fn export_x_range(src: (f32, f32, f32, f32), pos: &ItineraryRowPos) -> (f32, f32) {
    let margin = 8.0 * MM;
    let bottom_text_h = 20.0 * MM;
    let bw = src.2 - src.0;
    let bh = src.3 - src.1;
    let avail_w = PAGE_W - margin * 2.0;
    let avail_h = PAGE_H - margin * 2.0 - bottom_text_h;
    let s = (avail_w / bh).min(avail_h / bw);
    let e = PAGE_W / 2.0 + s * (src.3 + src.1) / 2.0;
    let y_top = src.3 - pos.top_ratio as f32 * bh;
    let y_bot = src.3 - pos.bottom_ratio as f32 * bh;
    // x' = e - s*y：行的上边界（PDF y 较大）落在导出页更靠左
    (e - s * y_top, e - s * y_bot)
}

/// 真实解析出的行程（带 `row_pos`）：走「pdfplumber 表格 + 页面尺寸」的同一条路径，
/// 正是导出端复用的那份数据。
fn parsed_itineraries(itin_pdf: &Path, take: usize) -> Vec<Itinerary> {
    let extraction = extract_pdf_column_aware_with_norm(&itin_pdf.to_string_lossy(), true)
        .expect("提取行程单失败");
    let mut itineraries =
        parse_itinerary_from_tables_sized(&extraction.tables, &extraction.page_sizes)
            .expect("表格路径应能解析出行程");
    itineraries.truncate(take);
    itineraries
}

/// 没有行坐标的行程（模拟旧数据 / OCR 路径 / 扫描件）
fn itinerary_without_pos(amount: f64) -> Itinerary {
    Itinerary {
        date_time: "04-22 21:10".to_string(),
        provider: "专车".to_string(),
        pickup: "天府机场".to_string(),
        dropoff: "跳伞塔".to_string(),
        amount,
        city: "成都市".to_string(),
        incomplete_fields: vec![],
        row_pos: None,
    }
}

fn payment(id: &str, transaction_id: &str, amount: f64) -> PaymentRecord {
    PaymentRecord {
        id: id.to_string(),
        transaction_id: transaction_id.to_string(),
        transaction_time: "2026-04-22 21:30:00".to_string(),
        amount,
        original_amount: amount,
        refund_amount: 0.0,
        discount: 0.0,
        merchant_name: "滴滴出行".to_string(),
        source: PaymentSource::Wechat,
        category: "交通出行".to_string(),
        payment_method: "零钱".to_string(),
    }
}

/// 3 条行程：第 1、3 条配上支付，第 2 条留空；另有一笔支付完全没配上行程。
fn make_match(
    invoice_pdf: &Path,
    itinerary_file: Option<String>,
    itineraries: Vec<Itinerary>,
) -> MatchResult {
    let payments = vec![
        payment("p1", PAY_ID_1, 195.37),
        payment("p3", PAY_ID_3, 47.20),
        payment("p_unpaired", PAY_ID_UNPAIRED, 88.88),
    ];
    let invoice = Invoice {
        water_bills: Vec::new(),
        id: "inv-city".to_string(),
        invoice_number: "26437000000190130662".to_string(),
        amount: 261.67,
        seller_name: "湖南滴滴出行科技有限公司".to_string(),
        item_name: "运输服务".to_string(),
        date: chrono::NaiveDate::from_ymd_opt(2026, 5, 17).unwrap(),
        travel_date: None,
        travel_time: None,
        category: InvoiceCategory::CityTransport,
        source: InvoiceSource::Pdf(invoice_pdf.to_string_lossy().to_string()),
        itineraries,
        itinerary_file,
        remarks: String::new(),
        hotel_detail: None,
        departure_city: None,
        arrival_city: None,
        toll_travel_time: None,
    };
    MatchResult {
        invoice_id: invoice.id.clone(),
        invoice,
        payment_ids: payments.iter().map(|p| p.id.clone()).collect(),
        payments,
        match_type: MatchType::ManualConfirmed,
        confidence: 1.0,
        amount_diff: 0.0,
        itinerary_payment_pairs: vec![
            ItineraryPaymentPair {
                itinerary_index: 0,
                payment_id: "p1".to_string(),
            },
            ItineraryPaymentPair {
                itinerary_index: 2,
                payment_id: "p3".to_string(),
            },
        ],
        shared_payment_ids: vec![],
        shared_from_invoice_id: None,
    }
}

/// 标注与行程单同向（沿竖直方向排列），pdfplumber 按坐标重建文字时会读成倒序，
/// 所以两种顺序都接受（PDF 内容流本身是正序，阅读器里复制出来的是正序）。
fn contains_mark(hay: &str, id: &str) -> bool {
    hay.contains(id) || hay.contains(&id.chars().rev().collect::<String>())
}

fn output_words(path: &Path) -> Vec<(String, f64, f64, f64, f64, u32)> {
    invoice_reimbursement_lib::pdf::text_extractor::extract_raw_words_debug(
        &path.to_string_lossy(),
    )
    .unwrap_or_else(|e| panic!("输出 PDF 文字提取失败: {e}"))
}

fn page_count(path: &Path) -> usize {
    lopdf::Document::load(path)
        .unwrap_or_else(|e| panic!("输出 PDF 打不开: {e}"))
        .get_pages()
        .len()
}

/// 输出 PDF 的内容流（解压拼接），用于核对文字方向
fn output_content(path: &Path) -> String {
    let doc = lopdf::Document::load(path).unwrap();
    let mut body: Vec<u8> = Vec::new();
    for (_, page_id) in doc.get_pages() {
        let contents = doc
            .get_object(page_id)
            .ok()
            .and_then(|p| p.as_dict().ok())
            .and_then(|p| p.get(b"Contents").ok())
            .cloned();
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
    }
    String::from_utf8_lossy(&body).to_string()
}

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

fn sample_paths() -> Option<(PathBuf, PathBuf)> {
    let itin = PathBuf::from(ITINERARY);
    let inv = PathBuf::from(INVOICE);
    if itin.exists() && inv.exists() {
        Some((itin, inv))
    } else {
        None
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn payment_marks_sit_on_their_own_itinerary_rows() {
    let Some((itin, inv)) = sample_paths() else {
        eprintln!("SKIP: 缺少样例 PDF");
        return;
    };
    let dir = temp_dir("payment_marks_rows");
    let out = dir.join("对照表.pdf");

    // 真实解析出的前 3 条行程（带行位置），与导出端复用的是同一份数据
    let itineraries = parsed_itineraries(&itin, 3);
    assert!(
        itineraries.iter().all(|i| i.row_pos.is_some()),
        "表格路径解析出的行程必须带行位置（否则导出无法逐行标注）"
    );

    let result = make_match(
        &inv,
        Some(itin.file_name().unwrap().to_string_lossy().to_string()),
        itineraries.clone(),
    );
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[result],
        &itin.parent().unwrap().to_string_lossy(),
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    // 1. 发票 1 页 + 行程单 2 页：有行坐标时不该再出表格页
    let pages = page_count(&out);
    assert_eq!(
        pages, 3,
        "应为 发票 1 页 + 行程单 2 页（有行坐标时不出表格页），实际 {pages} 页"
    );

    let words = output_words(&out);
    let all_text: String = words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join("");

    // 2. 已配对的单号都在，未配对的一个字都不写
    assert!(
        contains_mark(&all_text, PAY_ID_1),
        "应印出第 1 条行程的支付单号\n实际文字: {all_text}"
    );
    assert!(
        contains_mark(&all_text, PAY_ID_3),
        "应印出第 3 条行程的支付单号"
    );
    assert!(
        !contains_mark(&all_text, PAY_ID_UNPAIRED),
        "未配对行程不该写任何字样"
    );

    // 3. 标注落在它那条行程行所在的位置（按导出摆放矩阵换算核对）
    let src = src_box_of(ITINERARY, 0);
    let mark_x = |id: &str| -> f64 {
        words
            .iter()
            .find(|w| contains_mark(&w.0, id))
            .unwrap_or_else(|| panic!("输出里找不到标注 {id}"))
            .1
    };
    for (idx, pay_id) in [(0usize, PAY_ID_1), (2usize, PAY_ID_3)] {
        let pos = itineraries[idx].row_pos.as_ref().unwrap();
        let (x_lo, x_hi) = export_x_range(src, pos);
        let x = mark_x(pay_id);
        assert!(
            x >= x_lo as f64 - 1.0 && x <= x_hi as f64 + 1.0,
            "第 {} 条行程的支付单号 x={x:.1} 应落在该行位置 [{x_lo:.1}, {x_hi:.1}] 内",
            idx + 1
        );
    }

    // 4. 标注与行程单同方向且不镜像：文字矩阵是纯旋转（行列式 +1）的 `0 1 -1 0`。
    //    写成 `0 1 1 0`（行列式 -1）会得到左右颠倒的镜像文字。
    let content = output_content(&out);
    assert!(
        content.contains("0 1 -1 0"),
        "标注必须与行程单文字同方向（旋转 90° 的 Tm 矩阵 0 1 -1 0）"
    );
    assert!(
        !content.contains("0 1 1 0"),
        "不得使用镜像矩阵 0 1 1 0（会把单号文字翻面）"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn falls_back_to_table_page_without_row_pos() {
    // 扫描件行程单 / 旧数据：没有行坐标 → 回退表格页，单号不能丢
    let dir = temp_dir("payment_marks_fallback");
    let inv = dir.join("inv_city.pdf");
    let itin = dir.join("it_scan.pdf");
    write_min_pdf(&inv);
    write_min_pdf(&itin);
    let out = dir.join("对照表.pdf");

    let itineraries = vec![
        itinerary_without_pos(195.37),
        itinerary_without_pos(19.10),
        itinerary_without_pos(47.20),
    ];
    let result = make_match(&inv, Some("it_scan.pdf".to_string()), itineraries);
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[result],
        &dir.to_string_lossy(),
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let pages = page_count(&out);
    assert_eq!(
        pages, 3,
        "发票 + 行程单 + 兜底表格页，实际 {pages} 页（缺行坐标时必须兜底）"
    );
    let text: String = output_words(&out)
        .iter()
        .map(|w| w.0.as_str())
        .collect::<Vec<_>>()
        .join("");
    assert!(text.contains(PAY_ID_1), "兜底表格页必须保住支付单号");
}

#[test]
fn no_extra_page_when_nothing_is_matched() {
    let Some((itin, inv)) = sample_paths() else {
        eprintln!("SKIP: 缺少样例 PDF");
        return;
    };
    let dir = temp_dir("payment_marks_none");
    let out = dir.join("对照表.pdf");

    let mut result = make_match(
        &inv,
        Some(itin.file_name().unwrap().to_string_lossy().to_string()),
        parsed_itineraries(&itin, 3),
    );
    // 一条都没配上：没有单号可印，也不该再出「全空单号」的表格页
    result.payments.clear();
    result.payment_ids.clear();
    result.itinerary_payment_pairs.clear();

    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[result],
        &itin.parent().unwrap().to_string_lossy(),
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let pages = page_count(&out);
    assert_eq!(
        pages, 3,
        "发票 1 页 + 行程单 2 页，不得多出空表格页，实际 {pages} 页"
    );
    let text: String = output_words(&out)
        .iter()
        .map(|w| w.0.as_str())
        .collect::<Vec<_>>()
        .join("");
    assert!(
        !text.contains(PAY_ID_1) && !text.contains(PAY_ID_UNPAIRED),
        "没有支付单号可印时，页面上不该出现单号"
    );
}

#[test]
fn html_marks_are_positioned_on_rows_without_table() {
    let dir = temp_dir("payment_marks_html");
    let inv_dir = dir.join("invoices");
    let out_dir = dir.join("html");
    for d in [&inv_dir, &out_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let inv = inv_dir.join("inv_city.pdf");
    let itin = inv_dir.join("it_city.pdf");
    write_min_pdf(&inv);
    write_min_pdf(&itin);

    // 手工给 3 条行程配上行位置：HTML 与 PDF 复用同一份 `ItineraryRowPos`
    let mut itineraries = vec![
        itinerary_without_pos(195.37),
        itinerary_without_pos(19.10),
        itinerary_without_pos(47.20),
    ];
    for (i, it) in itineraries.iter_mut().enumerate() {
        it.row_pos = Some(ItineraryRowPos {
            page: 0,
            top_ratio: 0.20 + i as f64 * 0.05,
            bottom_ratio: 0.24 + i as f64 * 0.05,
            right_ratio: 0.85,
        });
    }
    let result = make_match(&inv, Some("it_city.pdf".to_string()), itineraries);

    let html_path = comparison_html_generator::generate_comparison_html(
        &[result],
        &inv_dir.to_string_lossy(),
        &out_dir.to_string_lossy(),
        30,
    )
    .unwrap();
    let html = std::fs::read_to_string(&html_path).unwrap();

    assert!(
        !html.contains("<table class=\"pay-table\""),
        "有行坐标时 HTML 不该出表格页\n{html}"
    );
    assert!(
        html.contains("row-mark") && html.contains(PAY_ID_1) && html.contains(PAY_ID_3),
        "HTML 应把支付单号标在对应行程行上"
    );
    assert!(
        !html.contains(PAY_ID_UNPAIRED),
        "HTML 未配对行程应留空，不写任何字样"
    );
    // 标注必须落在图片容器内（绝对定位），位置用百分比跟随图片缩放
    let img_pos = html.find("it_city_p0.png").expect("HTML 应包含行程单图片");
    let wrap_pos = html[..img_pos]
        .rfind("itinerary-wrap")
        .expect("图片应在定位容器内");
    let block = &html[wrap_pos..];
    assert!(
        block.contains("top:22.000%") || block.contains("top:22%"),
        "第 1 条标注应按行中心 (0.20+0.24)/2=22% 定位\n{block}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
