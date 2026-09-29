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
    write_png_wh(path, 64, 48);
}

fn write_png_wh(path: &Path, w: u32, h: u32) {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    img.save(path).unwrap();
}

/// 在 JPEG 的 SOI 之后插入 EXIF Orientation APP1 段，模拟手机原图
/// （TIFF 小端，IFD0 只有 Orientation(0x0112) 一个 SHORT 条目）
fn jpeg_with_exif_orientation(bytes: &[u8], orientation: u8) -> Vec<u8> {
    assert!(
        bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8,
        "应是 JPEG（SOI 开头）"
    );
    let tiff: [u8; 26] = [
        0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, // II + 42 + IFD0 在偏移 8
        0x01, 0x00, // IFD0 共 1 个条目
        0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, // Orientation SHORT count=1
        orientation, 0x00, 0x00, 0x00, // 值（SHORT 占低 2 字节）
        0x00, 0x00, 0x00, 0x00, // 无下一个 IFD
    ];
    let payload_len = 6 + tiff.len(); // "Exif\0\0" + TIFF
    let mut out = Vec::with_capacity(bytes.len() + 4 + payload_len);
    out.extend_from_slice(&bytes[..2]);
    out.push(0xFF);
    out.push(0xE1);
    out.extend_from_slice(&((payload_len + 2) as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&bytes[2..]);
    out
}

/// 拼出第 n 页的全部内容流文本（图片 / 文字 / 页码可能分属多个 stream）
fn page_content_text(doc: &lopdf::Document, page_no: u32) -> String {
    let page_id = match doc.get_pages().get(&page_no) {
        Some(id) => *id,
        None => return String::new(),
    };
    let contents = doc
        .get_object(page_id)
        .ok()
        .and_then(|p| p.as_dict().ok())
        .and_then(|p| p.get(b"Contents").ok())
        .cloned();
    let contents = match contents {
        Some(c) => c,
        None => return String::new(),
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
    String::from_utf8_lossy(&body).to_string()
}

/// 内容流里第一个 `cm` 变换矩阵的 6 个参数 (a,b,c,d,e,f)。
/// 水单页最先写入的就是图片摆放矩阵，其后才是标注/页码。
fn first_cm(doc: &lopdf::Document, page_no: u32) -> Option<[f32; 6]> {
    let text = page_content_text(doc, page_no);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (i, t) in tokens.iter().enumerate() {
        if *t == "cm" && i >= 6 {
            let mut m = [0f32; 6];
            let ok = tokens[i - 6..i]
                .iter()
                .enumerate()
                .all(|(k, s)| s.parse::<f32>().map(|v| m[k] = v).is_ok());
            if ok {
                return Some(m);
            }
        }
    }
    None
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
fn portrait_image_water_bill_rotates_head_left() {
    let dir = std::env::temp_dir().join(format!("wb_rotate_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.png");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png_wh(&water_bill, 48, 64); // 竖版水单（手机截图/竖拍回单）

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
    let m = first_cm(&doc, 2).expect("水单页应有图片摆放矩阵");
    let (a, b, c, d, e, f) = (m[0], m[1], m[2], m[3], m[4], m[5]);

    // 逆时针转 90°：(0, b, -|c|, 0, e, f)
    assert!(
        a.abs() < 0.01 && d.abs() < 0.01,
        "竖版水单应旋转 90°，实际 {m:?}"
    );
    assert!(b > 0.0 && c < 0.0, "旋转方向应使头部朝左（c<0），实际 {m:?}");
    // 长边在上：横向占位 |c|（= 视觉高×缩放）应大于纵向占位 b（= 视觉宽×缩放）
    assert!(
        c.abs() > b,
        "长边应转到水平方向，实际横向 {} 纵向 {}",
        c.abs(),
        b
    );
    // 头在左、尾在右：图像顶边 (v=1) 落在 x = c+e，底边 (v=0) 落在 x = e，
    // 两者应以页面中线 421 对称，且整幅图在页内
    let (page_w, page_h) = (842.0f32, 595.0f32);
    assert!(
        (e - (page_w / 2.0 + c.abs() / 2.0)).abs() < 0.5,
        "图像底边应在页面右半侧（头左尾右），实际 e={e}"
    );
    assert!(
        c + e > 0.0 && e < page_w && f > 0.0 && b + f < page_h,
        "旋转后的图片应完整落在页面内，实际 x=[{}, {}] y=[{}, {}]",
        c + e,
        e,
        f,
        b + f
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn landscape_image_water_bill_stays_upright() {
    let dir = std::env::temp_dir().join(format!("wb_landscape_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.png");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png(&water_bill); // 64×48 横版：长边本来就在上，不需要转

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
    let m = first_cm(&doc, 2).expect("水单页应有图片摆放矩阵");
    assert!(
        m[1].abs() < 0.01 && m[2].abs() < 0.01 && m[0] > 0.0 && m[3] > 0.0,
        "横版水单不应旋转，实际 {m:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn portrait_pdf_water_bill_rotates_like_image() {
    let dir = std::env::temp_dir().join(format!("wb_pdfrot_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.pdf");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_min_pdf(&water_bill); // 595×842 竖版 PDF 水单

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
    assert_eq!(doc.get_pages().len(), 2, "发票 1 页 + PDF 水单 1 页");

    // 发票页方向照旧：不旋转
    let inv = first_cm(&doc, 1).expect("发票页应有嵌入矩阵");
    assert!(
        inv[1].abs() < 0.01 && inv[0] > 0.0,
        "发票页不应旋转，实际 {inv:?}"
    );
    // PDF 水单页与图片水单同规则：逆时针转 90°，头左尾右
    let wb = first_cm(&doc, 2).expect("PDF 水单页应有嵌入矩阵");
    assert!(
        wb[0].abs() < 0.01 && wb[3].abs() < 0.01 && wb[1] > 0.0 && wb[2] < 0.0,
        "竖版 PDF 水单应逆时针转 90°（头左尾右），实际 {wb:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exif_orientation_decides_layout_before_rotation() {
    let dir = std::env::temp_dir().join(format!("wb_exif_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.jpg");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);

    // 像素是 64×48 横版，EXIF=8 表示需逆时针转 90° 才正立（视觉为 48×64 竖版），
    // 且存储方向下水单的头在右边缘(u=1)：方向必须折算进摆放矩阵，
    // 视觉竖版再逆时针转 90°，合成结果是整体掉头（a、d 为负），头部落到页面左侧。
    let img = image::RgbImage::from_fn(64, 48, |x, y| {
        image::Rgb([(x * 4) as u8, (y * 5) as u8, 128])
    });
    let mut raw = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut raw, 85)
        .encode_image(&image::DynamicImage::ImageRgb8(img))
        .unwrap();
    std::fs::write(&water_bill, jpeg_with_exif_orientation(&raw, 8)).unwrap();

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
    // EXIF 只影响摆放：像素数据原样内嵌，尺寸不变
    assert_eq!(
        image_xobject_size(&doc, 2),
        Some((64, 48)),
        "EXIF 方向不应改动图像数据"
    );
    let m = first_cm(&doc, 2).expect("水单页应有图片摆放矩阵");
    let (a, b, c, d, e, f) = (m[0], m[1], m[2], m[3], m[4], m[5]);
    // EXIF 8（逆时针 90° 摆正）叠加布局的逆时针 90° = 整体掉头，不应有斜切分量
    assert!(
        b.abs() < 0.01 && c.abs() < 0.01,
        "EXIF 与布局旋转合成后应是掉头（b、c 为 0），实际 {m:?}"
    );
    assert!(
        a < 0.0 && d < 0.0,
        "EXIF 方向应折算进矩阵（掉头即 a、d 为负），实际 {m:?}"
    );
    // 长边在上：横向占位 |a| 大于纵向占位 |d|
    assert!(
        a.abs() > d.abs(),
        "长边应转到水平方向，实际横向 {} 纵向 {}",
        a.abs(),
        d.abs()
    );
    // 头在左、尾在右：EXIF 8 的头部是存储右边缘(u=1)，尾部是左边缘(u=0)
    let head_x = a + c * 0.5 + e;
    let tail_x = c * 0.5 + e;
    assert!(
        head_x < tail_x,
        "水单头部应朝左，实际头 x={head_x} 尾 x={tail_x}"
    );
    // 图形完整落在页面内
    let (min_x, max_x) = ((a.min(0.0) + c.min(0.0) + e), (a.max(0.0) + c.max(0.0) + e));
    let (min_y, max_y) = ((b.min(0.0) + d.min(0.0) + f), (b.max(0.0) + d.max(0.0) + f));
    assert!(
        min_x > 0.0 && max_x < 842.0 && min_y > 0.0 && max_y < 595.0,
        "旋转后的图片应完整落在页面内，实际 x=[{min_x}, {max_x}] y=[{min_y}, {max_y}]"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn ocr_upright_correction_picks_rotation_by_text_direction() {
    use invoice_reimbursement_lib::pdf::water_bill::layout_rotation_cw;

    // 竖版水单（长边竖直）：长边在上优先 → 只能转 ±90°。
    // 正立（θ=0）→ 转 270°（逆 90°）让头部落到左边；倒立（θ=180）→ 转 90°，头部同样落到左边
    assert_eq!(layout_rotation_cw(true, 0), 270);
    assert_eq!(layout_rotation_cw(true, 180), 90);
    // 侧躺（θ=90/270）：±90° 都无法让头在左（头会落到上/下），回退到文字正立
    assert_eq!(layout_rotation_cw(true, 90), 90);
    assert_eq!(layout_rotation_cw(true, 270), 270);

    // 横版水单：长边已水平 → 只能转 0/180°。
    // 头部在左（θ=0 正立、θ=90 侧躺）→ 保持不动
    assert_eq!(layout_rotation_cw(false, 0), 0);
    assert_eq!(layout_rotation_cw(false, 90), 0);
    // 头部在右/在下（θ=270/180）→ 转 180°，头到左且文字正立
    assert_eq!(layout_rotation_cw(false, 270), 180);
    assert_eq!(layout_rotation_cw(false, 180), 180);
}

#[test]
fn ocr_corrected_water_bill_uses_ocr_rotation() {
    // 竖版水单（48×64），OCR 判定为「正立」(θ=0) → 仍按长边在上转 270°（逆 90°），
    // 与纯几何路径一致；这里验证 OCR 路径同样落到头部朝左。
    let dir = std::env::temp_dir().join(format!("wb_ocr_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let invoice_pdf = dir.join("invoice.pdf");
    let water_bill = dir.join("water_bill.png");
    let out = dir.join("out.pdf");
    write_min_pdf(&invoice_pdf);
    write_png_wh(&water_bill, 48, 64);

    let matches = vec![make_match(
        &invoice_pdf,
        vec![water_bill.to_string_lossy().to_string()],
    )];
    // 几何路径（None）
    comparison_image_pdf_generator::generate_comparison_image_pdf(
        &matches,
        "",
        &out.to_string_lossy(),
        None,
    )
    .unwrap();
    let geo = first_cm(&lopdf::Document::load(&out).unwrap(), 2).unwrap();

    // OCR 路径：θ=0 的竖版水单，结论应与几何路径一致
    let mut engine = invoice_reimbursement_lib::ocr::OcrEngine::uninitialized();
    // 未初始化引擎判不出方向 → 仍走几何规则
    assert_eq!(
        engine.upright_cw_rotation(&water_bill.to_string_lossy()),
        None
    );
    comparison_image_pdf_generator::generate_comparison_image_pdf_with_ocr(
        &matches,
        "",
        &out.to_string_lossy(),
        None,
        Some(&mut engine),
    )
    .unwrap();
    let ocr_none = first_cm(&lopdf::Document::load(&out).unwrap(), 2).unwrap();
    assert_eq!(
        ocr_none, geo,
        "OCR 判不出方向时应退回几何规则，结果不应变化"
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
