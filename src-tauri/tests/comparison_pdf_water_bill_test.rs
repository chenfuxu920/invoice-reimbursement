//! 水单页：住宿超过 1 天补充的水单（图片/PDF）必须插在对应发票页之后。
//!
//! 断言四件事：
//! 1. 图片水单 → 单独成页，紧跟在该发票页后面，图片以 XObject 形式嵌入
//! 2. PDF 水单 → 逐页矢量嵌入，页序不变
//! 3. 多份水单按用户添加顺序依次排开
//! 4. 水单文件缺失/格式不支持时跳过该份，不中断整份对照单生成

use std::path::Path;

use invoice_reimbursement_lib::models::invoice::{HotelDetail, Invoice, InvoiceCategory, InvoiceSource};
use invoice_reimbursement_lib::models::match_result::{MatchResult, MatchType};
use invoice_reimbursement_lib::pdf::comparison_image_pdf_generator;
use lopdf::{Dictionary, Object, Stream};

/// 生成 8x8 的最小 JPEG，覆盖 DCTDecode 原样内嵌分支
fn write_tiny_jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(8, 8, |x, y| {
        image::Rgb([(x * 30) as u8, (y * 30) as u8, 128])
    });
    let dyn_img = image::DynamicImage::ImageRgb8(img);
    let file = std::fs::File::create(path).unwrap();
    let mut writer = std::io::BufWriter::new(file);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 85)
        .encode_image(&dyn_img)
        .unwrap();
}

/// 造一张最小的合法单页 PDF 当发票源文件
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
        hotel_detail: Some(HotelDetail {
            check_in: chrono::NaiveDate::from_ymd_opt(2026, 5, 17),
            check_out: chrono::NaiveDate::from_ymd_opt(2026, 5, 19),
            nights: 2,
            nightly_rate: 240.0,
        }),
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

/// 取第 n 页的图像 XObject 尺寸（无图片返回 None）
fn image_xobject_size(doc: &lopdf::Document, page_no: u32) -> Option<(i64, i64)> {
    let page_id = *doc.get_pages().get(&page_no)?;
    let page = doc.get_object(page_id).ok()?.as_dict().ok()?;
    let mut res_obj = page.get(b"Resources").ok()?.clone();
    for _ in 0..4 {
        match res_obj {
            Object::Reference(id) => res_obj = doc.get_object(id).ok()?.clone(),
            Object::Dictionary(ref d) => {
                let xo = d.get(b"XObject").ok()?.clone();
                return xobject_size(doc, xo);
            }
            _ => return None,
        }
    }
    None
}

/// 取对象的字典（Stream 取其内嵌字典）
fn as_dict_of(obj: &Object) -> Option<&Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn xobject_size(doc: &lopdf::Document, xo: Object) -> Option<(i64, i64)> {
    let mut xo = xo;
    for _ in 0..4 {
        match xo {
            Object::Reference(id) => xo = doc.get_object(id).ok()?.clone(),
            Object::Dictionary(ref d) => {
                let first = d.iter().next()?.1.clone();
                let img = match first {
                    Object::Reference(id) => doc.get_object(id).ok()?.clone(),
                    other => other,
                };
                let dict = as_dict_of(&img)?;
                return Some((
                    dict.get(b"Width").ok()?.as_i64().ok()?,
                    dict.get(b"Height").ok()?.as_i64().ok()?,
                ));
            }
            _ => return None,
        }
    }
    None
}

/// 页面内容流是否以绘制图片（Do）为主，用于区分水单页与发票页
fn page_draws_image(doc: &lopdf::Document, page_no: u32) -> bool {
    let page_id = match doc.get_pages().get(&page_no) {
        Some(id) => *id,
        None => return false,
    };
    let contents = doc
        .get_object(page_id)
        .ok()
        .and_then(|p| p.as_dict().ok())
        .and_then(|p| p.get(b"Contents").ok())
        .cloned();
    let contents = match contents {
        Some(c) => c,
        None => return false,
    };
    let mut body = Vec::new();
    let mut stack = vec![contents];
    while let Some(o) = stack.pop() {
        match o {
            Object::Reference(id) => {
                if let Ok(obj) = doc.get_object(id) {
                    stack.push(obj.clone());
                }
            }
            Object::Stream(mut s) => {
                let _ = s.decompress();
                body.extend(s.content);
            }
            Object::Array(arr) => stack.extend(arr.into_iter().rev()),
            _ => {}
        }
    }
    body.windows(3).any(|w| w == b" Do")
}

#[test]
fn image_water_bill_gets_own_page_after_invoice() {
    let dir = std::env::temp_dir().join(format!("wb_case_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.png");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png(&water_bill);

    // 基线：没有水单时只有一张发票页
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[make_match(&invoice_pdf, vec![])],
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();
    let base_pages = lopdf::Document::load(&out).unwrap().get_pages().len();
    assert_eq!(base_pages, 1, "没有水单时对照单应只有 1 页");

    // 加上水单后：发票页 + 水单页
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
    let doc = lopdf::Document::load(&out).unwrap();
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 2, "发票 1 页 + 水单 1 页");

    // 第 1 页是发票（不画图片），第 2 页是水单（画图片，尺寸与源图一致）
    assert!(
        !page_draws_image(&doc, 1),
        "第 1 页应是发票页，不应含图片绘制指令"
    );
    assert!(
        page_draws_image(&doc, 2),
        "第 2 页应是水单页，内容流应有图片绘制指令 Do"
    );
    assert_eq!(
        image_xobject_size(&doc, 2),
        Some((64, 48)),
        "水单页嵌入的图片尺寸应与源图一致"
    );

    // 水单页要有 CJK 标注文字（"水单"），否则打印后分不清是哪张票的水单
    let page_id = *pages.get(&2).unwrap();
    let stream_text = {
        let page = doc.get_object(page_id).unwrap().as_dict().unwrap();
        let contents = page.get(b"Contents").unwrap().clone();
        let mut body = Vec::new();
        let mut stack = vec![contents];
        while let Some(o) = stack.pop() {
            match o {
                Object::Reference(id) => stack.push(doc.get_object(id).unwrap().clone()),
                Object::Stream(mut s) => {
                    let _ = s.decompress();
                    body.extend(s.content);
                }
                Object::Array(arr) => stack.extend(arr.into_iter().rev()),
                _ => {}
            }
        }
        String::from_utf8_lossy(&body).to_string()
    };
    assert!(
        stream_text.contains("BT"),
        "水单页应含标注文字（BT/Tj 文本对象），实际内容流:\n{}",
        &stream_text[..stream_text.len().min(300)]
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn jpeg_water_bill_embeds_without_reencode() {
    let dir = std::env::temp_dir().join(format!("wb_jpeg_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.jpg");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_tiny_jpeg(&water_bill);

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

    let doc = lopdf::Document::load(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 2, "JPEG 水单也应单独成页");
    assert_eq!(
        image_xobject_size(&doc, 2),
        Some((8, 8)),
        "JPEG 水单应按原尺寸嵌入"
    );
    // DCTDecode：图片数据原样保留，不该被解码重编码
    let page_id = *doc.get_pages().get(&2).unwrap();
    let page = doc.get_object(page_id).unwrap().as_dict().unwrap();
    let res = match page.get(b"Resources").unwrap() {
        Object::Reference(id) => doc.get_object(*id).unwrap().clone(),
        other => other.clone(),
    };
    let xo = res.as_dict().unwrap().get(b"XObject").unwrap().clone();
    let xo_dict = match xo {
        Object::Reference(id) => doc.get_object(id).unwrap().clone(),
        other => other.clone(),
    };
    let first = xo_dict.as_dict().unwrap().iter().next().unwrap().1.clone();
    let img = match first {
        Object::Reference(id) => doc.get_object(id).unwrap().clone(),
        other => other,
    };
    assert_eq!(
        as_dict_of(&img).unwrap().get(b"Filter").unwrap(),
        &Object::Name(b"DCTDecode".to_vec()),
        "JPEG 应走 DCTDecode 原样内嵌"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn multiple_water_bills_keep_add_order_and_pdf_pages() {
    let dir = std::env::temp_dir().join(format!("wb_multi_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let img_a = dir.join("a.png");
    let pdf_b = dir.join("b.pdf");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png(&img_a);
    // PDF 水单造两页，验证逐页嵌入
    write_min_pdf(&pdf_b);
    {
        let mut doc = lopdf::Document::load(&pdf_b).unwrap();
        let pages_id = doc.catalog().unwrap().get(b"Pages").unwrap().as_reference().unwrap();
        let content_id = doc.add_object(Stream::new(Dictionary::new(), b"1 1 1 rg 0 0 595 842 re f".to_vec()));
        let resources_id = doc.add_object(lopdf::dictionary! {});
        let page2 = doc.add_object(lopdf::dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(595), Object::Integer(842)],
            "Contents" => content_id,
            "Resources" => resources_id
        });
        let pages = doc.get_object_mut(pages_id).unwrap().as_dict_mut().unwrap();
        let mut kids = pages.get(b"Kids").unwrap().as_array().unwrap().clone();
        kids.push(Object::Reference(page2));
        pages.set("Kids", kids);
        pages.set("Count", 2);
        doc.save(&pdf_b).unwrap();
    }

    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[make_match(
            &invoice_pdf,
            vec![
                img_a.to_string_lossy().to_string(),
                pdf_b.to_string_lossy().to_string(),
            ],
        )],
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    // 1 发票 + 1 图片水单 + 2 PDF 水单
    assert_eq!(doc.get_pages().len(), 4, "发票页 + 图片水单页 + PDF 水单 2 页");
    // 顺序：图片水单紧跟发票，PDF 水单随后
    assert!(page_draws_image(&doc, 2), "第 2 页应是图片水单");
    assert!(
        !page_draws_image(&doc, 3) && !page_draws_image(&doc, 4),
        "第 3、4 页应是 PDF 水单页（矢量，不画图片）"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn missing_or_unsupported_water_bill_is_skipped() {
    let dir = std::env::temp_dir().join(format!("wb_skip_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let bad = dir.join("not_exists.txt");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);

    // 文件不存在 + 格式不支持：都不能让导出失败，只是跳过
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &[make_match(
            &invoice_pdf,
            vec![
                bad.to_string_lossy().to_string(),
                dir.join("missing.png").to_string_lossy().to_string(),
            ],
        )],
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();
    let doc = lopdf::Document::load(&out).unwrap();
    assert_eq!(
        doc.get_pages().len(),
        1,
        "水单全部跳过时对照单仍应正常生成（只有发票页）"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn water_bill_paths_survive_serialization() {
    // 前端旧数据/最小 JSON 没有 water_bills 字段，反序列化必须默认为空
    let json = r#"{
        "id":"inv1","invoice_number":"","amount":100.0,
        "seller_name":"","item_name":"","date":"2025-01-01","travel_date":null,
        "category":"Hotel","source":{"type":"Manual"},
        "itineraries":[],"itinerary_file":null,"remarks":"",
        "hotel_detail":null,"departure_city":null,"arrival_city":null,
        "toll_travel_time":null
    }"#;
    let invoice: Invoice = serde_json::from_str(json).unwrap();
    assert!(invoice.water_bills.is_empty());

    // 带字段的能原样往返
    let json2 = r#"{
        "id":"inv1","invoice_number":"","amount":100.0,
        "seller_name":"","item_name":"","date":"2025-01-01","travel_date":null,
        "category":"Hotel","source":{"type":"Manual"},
        "itineraries":[],"itinerary_file":null,
        "water_bills":["C:\\a.jpg","C:\\b.pdf"],"remarks":"",
        "hotel_detail":null,"departure_city":null,"arrival_city":null,
        "toll_travel_time":null
    }"#;
    let invoice2: Invoice = serde_json::from_str(json2).unwrap();
    assert_eq!(invoice2.water_bills, vec!["C:\\a.jpg", "C:\\b.pdf"]);
    let back: serde_json::Value = serde_json::to_value(&invoice2).unwrap();
    assert_eq!(back["water_bills"].as_array().unwrap().len(), 2);
}
