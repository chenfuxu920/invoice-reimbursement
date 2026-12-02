use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;

use lopdf::{Object, ObjectId, Stream};
// 本地等价实现（原 medpdf::create_blank_page / insert_content_stream）。
// 换掉 medpdf 是因为它的 font-kit 传递依赖会拉 fontconfig/freetype，Android 目标无法交叉编译；
// 这两个函数本身与字体无关，行为逐行对齐上游。见 pdf/medpdf_compat.rs 文件头说明。
use super::medpdf_compat::{create_blank_page, insert_content_stream};

use super::cjk_font;
use crate::models::hotel_standard::get_hotel_nightly_rate_std;
use crate::models::invoice::{InvoiceCategory, InvoiceSource, ItineraryRowPos};
use crate::models::match_result::MatchResult;

const PAGE_W: f32 = 842.0; // A4 横版 pt (297mm)
const PAGE_H: f32 = 595.0; // A4 横版 pt (210mm)
const MM: f32 = 72.0 / 25.4;

/// 支付单号标注的字号上限/下限（pt）。行程单正文经 90° 旋转缩放到导出页后约 5.8pt，
/// 标注取同一量级即可：与票面文字同方向、同样看得清，也不用把行程单缩小。
const MARK_MAX_SIZE: f32 = 7.0;
const MARK_MIN_SIZE: f32 = 4.5;
/// 折行时两行之间的间距系数（× 字号）
const MARK_LINE_STEP: f32 = 1.3;
/// 单号最多折几段：1 行放不下就折行，段数上限（超过就回退表格页）
const MARK_MAX_LINES: usize = 3;

/// 行程单页上一条「贴着行程行」的支付单号标注（位置与字号在规划阶段算好，绘制阶段直接用）。
#[derive(Clone)]
struct RowMark {
    /// 各段文本：单号一行放不下时折成两段（旋转视角下第二段在第一段「下方」，
    /// 顺着行程单本身的阅读方向，看起来就是换行）
    lines: Vec<String>,
    /// 字号 pt
    size: f32,
    /// 文字起点：基线从这里沿 +y' 延伸（与行程单同方向，逆时针 90°），字顶朝 +x'
    x: f32,
    y: f32,
}

enum PageSpec {
    /// 原始 PDF 页矢量嵌入（发票 / 行程单 / PDF 水单页）
    Invoice {
        pdf: String,
        page: u32, // 0-based 页码
        /// 竖版源页逆时针转 90° 摆成横版（长边在上、头部朝左、尾部朝右）
        rotate: bool,
        payment: String,
        over_std: Option<String>,
        /// 行程单页专有：逐行支付单号标注（空 = 该页不标注）
        row_marks: Vec<RowMark>,
    },
    /// 手动空发票：虚线框 + 提示
    Blank { payment: String },
    /// 市内交通行程表格
    Table {
        rows: Vec<(usize, f64, String)>,
        total: Option<f64>,
    },
    /// 水单图片页：紧跟对应住宿费发票之后
    WaterBill {
        image: String,
        caption: String,
        /// OCR 判定的文字朝向（顺时针转多少度后文字正立）；None = 没判出来，走几何规则
        upright_cw: Option<u16>,
    },
}

fn build_payment_text(result: &MatchResult) -> String {
    let has_table = matches!(result.invoice.category, InvoiceCategory::CityTransport)
        && !result.invoice.itineraries.is_empty();
    if has_table || result.payments.is_empty() {
        return String::new();
    }
    fn prefix_for(src: &crate::models::payment::PaymentSource) -> &'static str {
        match src {
            crate::models::payment::PaymentSource::Wechat => "微信单号：",
            crate::models::payment::PaymentSource::Alipay => "支付宝单号：",
            crate::models::payment::PaymentSource::Manual => "手动补录单号：",
        }
    }
    if result.payments.len() == 1 {
        let p = &result.payments[0];
        format!("{}{}", prefix_for(&p.source), p.transaction_id)
    } else {
        result
            .payments
            .iter()
            .map(|p| format!("{}{}", prefix_for(&p.source), p.transaction_id))
            .collect::<Vec<_>>()
            .join("，")
    }
}

fn build_over_std(result: &MatchResult, destination: Option<&str>) -> Option<String> {
    if !matches!(result.invoice.category, InvoiceCategory::Hotel) {
        return None;
    }
    let destination = destination?;
    let std = get_hotel_nightly_rate_std(destination);
    let detail = result.invoice.hotel_detail.as_ref()?;
    let standard_amount = std * detail.nights as f64;
    if result.invoice.amount > standard_amount + 0.01 {
        Some(format!(
            "发票金额{:.2}，实报{:.2}",
            result.invoice.amount, standard_amount
        ))
    } else {
        None
    }
}

fn new_document() -> lopdf::Document {
    let mut doc = lopdf::Document::with_version("1.5");
    let pages_id = doc.add_object(Object::Dictionary(lopdf::dictionary! {
        "Type" => "Pages",
        "Kids" => Object::Array(vec![]),
        "Count" => Object::Integer(0)
    }));
    let catalog_id = doc.add_object(Object::Dictionary(lopdf::dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id)
    }));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    doc
}

/// 深拷贝一个对象图到目标文档（循环引用安全：先占位再递归）。
fn deep_copy_value(
    doc: &mut lopdf::Document,
    src: &lopdf::Document,
    obj: &Object,
    cache: &mut std::collections::BTreeMap<ObjectId, ObjectId>,
) -> Result<Object, Box<dyn Error>> {
    match obj {
        Object::Dictionary(d) => {
            let mut nd = lopdf::Dictionary::new();
            for (k, v) in d {
                if k == b"Parent" {
                    continue; // 不向上拷贝整棵页面树
                }
                if let Object::Reference(id) = v {
                    nd.set(
                        k.clone(),
                        Object::Reference(deep_copy(doc, src, *id, cache)?),
                    );
                } else {
                    nd.set(k.clone(), deep_copy_value(doc, src, v, cache)?);
                }
            }
            Ok(Object::Dictionary(nd))
        }
        Object::Array(a) => {
            let mut na = Vec::with_capacity(a.len());
            for v in a {
                if let Object::Reference(id) = v {
                    na.push(Object::Reference(deep_copy(doc, src, *id, cache)?));
                } else {
                    na.push(deep_copy_value(doc, src, v, cache)?);
                }
            }
            Ok(Object::Array(na))
        }
        Object::Stream(s) => {
            // 流对象字典里的引用必须重编号（如图像 /SMask、Form /Group），否则指向源文档对象 → 渲染黑块
            let mut new_dict = lopdf::Dictionary::new();
            for (k, v) in s.dict.iter() {
                if let Object::Reference(id) = v {
                    new_dict.set(
                        k.clone(),
                        Object::Reference(deep_copy(doc, src, *id, cache)?),
                    );
                } else {
                    new_dict.set(k.clone(), deep_copy_value(doc, src, v, cache)?);
                }
            }
            Ok(Object::Stream(Stream::new(new_dict, s.content.clone())))
        }
        other => Ok(other.clone()),
    }
}

fn deep_copy(
    doc: &mut lopdf::Document,
    src: &lopdf::Document,
    id: ObjectId,
    cache: &mut std::collections::BTreeMap<ObjectId, ObjectId>,
) -> Result<ObjectId, Box<dyn Error>> {
    if let Some(&new_id) = cache.get(&id) {
        return Ok(new_id);
    }
    // 先占位（Null），防止 A→B→A 循环递归爆栈
    let placeholder = doc.add_object(Object::Null);
    cache.insert(id, placeholder);
    let obj = src.get_object(id)?;
    let new_obj = deep_copy_value(doc, src, obj, cache)?;
    doc.objects.insert(placeholder, new_obj);
    Ok(placeholder)
}

/// 从源文档拷贝一页（0-based 页码）到目标文档，挂到目标 Pages 树。
fn copy_page_safe(
    doc: &mut lopdf::Document,
    src: &lopdf::Document,
    page_0based: u32,
) -> Result<ObjectId, Box<dyn Error>> {
    let src_page_id = *src
        .get_pages()
        .get(&(page_0based + 1))
        .ok_or("源 PDF 页面不存在")?;
    let mut cache = std::collections::BTreeMap::new();
    let new_page_id = deep_copy(doc, src, src_page_id, &mut cache)?;

    let pages_id = {
        let root_id = doc.trailer.get(b"Root")?.as_reference()?;
        let cat = doc.get_object_mut(root_id)?;
        cat.as_dict()?.get(b"Pages")?.as_reference()?
    };
    let page = doc.get_object_mut(new_page_id)?.as_dict_mut()?;
    page.set(b"Parent", Object::Reference(pages_id));
    let pages = doc.get_object_mut(pages_id)?.as_dict_mut()?;
    if let Ok(kids) = pages.get_mut(b"Kids") {
        if let Object::Array(arr) = kids {
            arr.push(Object::Reference(new_page_id));
        }
    }
    if let Ok(count) = pages.get_mut(b"Count") {
        if let Object::Integer(n) = count {
            *n += 1;
        }
    }
    Ok(new_page_id)
}

/// 源页有效区域：优先 CropBox（发票内容常只在裁剪区内），否则 MediaBox。返回 (x0,y0,x1,y1)。
fn src_page_box(
    src: &lopdf::Document,
    page_0based: u32,
) -> Result<(f32, f32, f32, f32), Box<dyn Error>> {
    let id = *src
        .get_pages()
        .get(&(page_0based + 1))
        .ok_or("源 PDF 页面不存在")?;
    let dict = src.get_object(id)?.as_dict()?;
    let key: &[u8] = if dict.get(b"CropBox").is_ok() {
        b"CropBox"
    } else {
        b"MediaBox"
    };
    let mb = dict.get(key)?.as_array()?;
    let (x0, y0, x1, y1) = (
        mb[0].as_float()?,
        mb[1].as_float()?,
        mb[2].as_float()?,
        mb[3].as_float()?,
    );
    Ok((x0, y0, x1, y1))
}

/// 返回页面内容流对象 id 列表，跟随引用链并展开数组（含 /Contents 间接引用→数组 的写法）。
/// 直接内联的 Stream 会作为新对象加入文档。
/// 数组必须保持原顺序：栈展开时逆序压入，弹出顺序即原顺序。
fn page_contents_ids(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
) -> Result<Vec<ObjectId>, Box<dyn Error>> {
    let contents = {
        let page = doc.get_object(page_id)?.as_dict()?;
        page.get(b"Contents")?.clone()
    };
    let mut ids = Vec::new();
    let mut stack = vec![contents];
    while let Some(o) = stack.pop() {
        match o {
            Object::Reference(id) => stack.push(doc.get_object(id)?.clone()),
            Object::Stream(_) => ids.push(doc.add_object(o)),
            Object::Array(arr) => {
                // 逆序压栈，弹出时保持数组原顺序（栈是 LIFO）
                for x in arr.iter().rev() {
                    stack.push(x.clone());
                }
            }
            other => return Err(format!("非法 Contents: {other:?}").into()),
        }
    }
    if ids.is_empty() {
        return Err("页面无内容流".into());
    }
    Ok(ids)
}

/// 源页摆进导出横版页的 cm 矩阵参数与缩放比 `([a,b,c,d,e,f], s)`。
/// `cm` 变换为 x' = a*x + c*y + e, y' = b*x + d*y + f；`s` 供调用方把源页坐标映射到导出页
/// （如给行程单页排支付单号清单时，需要知道源页内容边界落在导出页的哪个位置）。
/// `src_box` 为源页有效区域 (x0,y0,x1,y1)，避免按整页 MediaBox 缩放导致内容过小。
fn page_matrix(src_box: (f32, f32, f32, f32), rotate: bool, over_std: bool) -> ([f32; 6], f32) {
    let (bx0, by0, bx1, by1) = src_box;
    let bw = bx1 - bx0;
    let bh = by1 - by0;
    let margin = 8.0 * MM;
    let bottom_text_h = if over_std { 35.0 * MM } else { 20.0 * MM };
    let avail_w = PAGE_W - margin * 2.0;
    let avail_h = PAGE_H - margin * 2.0 - bottom_text_h;

    if rotate {
        // 竖版源页（行程单 / PDF 水单）→ 横版：逆时针转 90°，头部朝左、尾部朝右
        // x' = -s*y + e, y' = s*x + f；有效区域左上 (bx0,by1) 转后应居中
        let s = (avail_w / bh).min(avail_h / bw);
        let e = PAGE_W / 2.0 + s * (by1 + by0) / 2.0;
        let f = PAGE_H / 2.0 - s * (bx1 + bx0) / 2.0;
        ([0.0, s, -s, 0.0, e, f], s)
    } else {
        let s = (avail_w / bw).min(avail_h / bh);
        let target_x = (PAGE_W - s * bw) / 2.0;
        let target_y = (PAGE_H - s * bh) / 2.0 + 5.0 * MM;
        let e = target_x - s * bx0;
        let f = target_y - s * by0;
        ([s, 0.0, 0.0, s, e, f], s)
    }
}

/// 把拷贝的源页面按矩阵缩放/平移嵌入横版 A4，并把 /Contents 包进 `q cm ... Q`。
/// 内容流开头可能有多余的 Q（如票根以 Q 开头），会弹掉外层 q → 变换丢失 → 内容跑出页面，
/// 这里先按 q/Q 平衡，把多余的 Q 用前置 q 抵消。
/// `src_box` 为源页有效区域 (x0,y0,x1,y1)，用于计算缩放/平移（避免按整页 MediaBox 缩放导致内容过小）。
fn place_page(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    src_box: (f32, f32, f32, f32),
    rotate: bool,
    over_std: bool,
) -> Result<(), Box<dyn Error>> {
    let (bx0, by0, bx1, by1) = src_box;
    let bw = bx1 - bx0;
    let bh = by1 - by0;

    let (matrix, _s) = page_matrix(src_box, rotate, over_std);
    let (a, b, c, d, e, f) = (
        matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5],
    );
    let matrix = format!("{a} {b} {c} {d} {e} {f}");

    {
        let page = doc.get_object_mut(page_id)?.as_dict_mut()?;
        page.set(
            b"MediaBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(PAGE_W as i64),
                Object::Integer(PAGE_H as i64),
            ]),
        );
        // 源页 CropBox 等裁剪框按其原始坐标系定义，缩放后会造成错裁（文字丢失），移除让其使用 MediaBox
        page.remove(b"CropBox");
        page.remove(b"BleedBox");
        page.remove(b"TrimBox");
        page.remove(b"ArtBox");
    }

    // 注解（如发票外框 Square annotation 的外观流）不经过 /Contents 的 CTM，按原始 Rect 绘制。
    // 若不随矩阵变换，外框会错位在导出页角落（内容缩放居中、边框留在原坐标）。
    // 这里把页面每个注解的 /Rect 映射到新坐标系。
    let annot_ids: Vec<ObjectId> = {
        let page = doc.get_object_mut(page_id)?.as_dict_mut()?;
        match page.get(b"Annots") {
            Ok(Object::Array(ids)) => ids
                .iter()
                .filter_map(|o| match o {
                    Object::Reference(id) => Some(*id),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    for aid in annot_ids {
        let aid = resolve_ref(doc, aid)?;
        let (nx0, ny0, nx1, ny1) = {
            let ad = doc.get_object_mut(aid)?.as_dict_mut()?;
            let corners = match ad.get_mut(b"Rect") {
                Ok(Object::Array(c)) => c.clone(),
                _ => continue,
            };
            if corners.len() != 4 {
                continue;
            }
            let x0 = corners[0].as_float().unwrap_or(0.0);
            let y0 = corners[1].as_float().unwrap_or(0.0);
            let x1 = corners[2].as_float().unwrap_or(0.0);
            let y1 = corners[3].as_float().unwrap_or(0.0);
            // 四角全部变换后取包围盒
            let xs = [
                a * x0 + c * y0 + e,
                a * x0 + c * y1 + e,
                a * x1 + c * y0 + e,
                a * x1 + c * y1 + e,
            ];
            let ys = [
                b * x0 + d * y0 + f,
                b * x0 + d * y1 + f,
                b * x1 + d * y0 + f,
                b * x1 + d * y1 + f,
            ];
            (
                xs.iter().cloned().fold(f32::INFINITY, f32::min),
                ys.iter().cloned().fold(f32::INFINITY, f32::min),
                xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
                ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
            )
        };
        let ad = doc.get_object_mut(aid)?.as_dict_mut()?;
        ad.set(
            b"Rect",
            Object::Array(vec![
                Object::Real(nx0),
                Object::Real(ny0),
                Object::Real(nx1),
                Object::Real(ny1),
            ]),
        );
    }
    // 读取页面内容（单引用或数组），解压拼接后先平衡 q/Q，再包一层矩阵
    let contents_ids = page_contents_ids(doc, page_id)?;
    let mut body = Vec::new();
    for id in contents_ids {
        let mut stream = doc.get_object(id)?.as_stream()?.clone();
        let _ = stream.decompress();
        body.extend(stream.content);
    }
    // 用显式 clip 复刻源页的可见区域（CropBox/MediaBox）。源页移除 CropBox 后，
    // 若内容流含裁剪区外的元素（如滴滴发票底部隐藏的 "didi" 水印），会泄漏进导出页；
    // 这里在应用矩阵后按 src_box 裁剪（clip 与内容同坐标系，经矩阵映射到目标页），
    // 只保留发票可见内容。
    let mut wrapped =
        format!("q\n{matrix} cm\n{} {} {} {} re W n\n", bx0, by0, bw, bh).into_bytes();
    wrapped.extend(rebalance_q(&body));
    wrapped.extend(b"\nQ\n");
    let new_contents = doc.add_object(Stream::new(Default::default(), wrapped));
    doc.get_object_mut(page_id)?
        .as_dict_mut()?
        .set(b"Contents", Object::Reference(new_contents));
    Ok(())
}

/// 跳过字符串字面量与十六进制串，返回内容中 q/Q 的净深度。
fn q_net_depth(body: &[u8]) -> i32 {
    let mut depth = 0i32;
    let mut min_depth = 0i32;
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        match c {
            b'(' => {
                let mut d = 0;
                i += 1;
                while i < body.len() {
                    if body[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if body[i] == b'(' {
                        d += 1;
                    } else if body[i] == b')' {
                        if d == 0 {
                            break;
                        }
                        d -= 1;
                    }
                    i += 1;
                }
            }
            b'<' => {
                while i < body.len() && body[i] != b'>' {
                    i += 1;
                }
            }
            b' ' | b'\t' | b'\r' | b'\n' | b'\0' => {}
            b'q' | b'Q' => {
                let end = i + 1;
                if end < body.len() && !body[end].is_ascii_whitespace() {
                    // 是更长 token 的一部分（如 "quads"），跳过
                } else if c == b'q' {
                    depth += 1;
                } else {
                    depth -= 1;
                    min_depth = min_depth.min(depth);
                }
            }
            _ => {}
        }
        i += 1;
    }
    min_depth
}

/// 内容开头若有多余 Q（最小深度 < 0），前面补对应数量的 q。
fn rebalance_q(body: &[u8]) -> Vec<u8> {
    let min_depth = q_net_depth(body);
    if min_depth >= 0 {
        return body.to_vec();
    }
    let mut out = Vec::new();
    for _ in 0..(-min_depth) {
        out.extend(b"q\n");
    }
    out.extend_from_slice(body);
    out
}

/// 沿引用链找到实际对象 id（防 Reference→Reference）。
fn resolve_ref(doc: &lopdf::Document, mut id: ObjectId) -> Result<ObjectId, Box<dyn Error>> {
    for _ in 0..16 {
        match doc.get_object(id)? {
            Object::Reference(nid) => id = *nid,
            _ => return Ok(id),
        }
    }
    Err("引用链过深".into())
}

/// 把 CJK 字体注册进页面 /Resources/Font。
/// 处理 /Resources 与 /Font 可能是直接字典或间接引用的情况。
fn register_font(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
) -> Result<(), Box<dyn Error>> {
    let res_id: ObjectId = {
        let page = doc.get_object(page_id)?.as_dict()?;
        match page.get(b"Resources")? {
            Object::Reference(id) => *id,
            Object::Dictionary(d) => {
                let new_id = doc.add_object(Object::Dictionary(d.clone()));
                doc.get_object_mut(page_id)?
                    .as_dict_mut()?
                    .set(b"Resources", Object::Reference(new_id));
                new_id
            }
            other => return Err(format!("非法 Resources: {other:?}").into()),
        }
    };
    let res_id = resolve_ref(doc, res_id)?;
    if doc.get_object(res_id)?.as_dict().is_err() {
        return Err(format!("Resources 不是字典 (obj {res_id:?})").into());
    }

    // 规范化 /Font 为字典对象 id
    let font_dict_id: ObjectId = {
        let font_obj = doc
            .get_object_mut(res_id)?
            .as_dict_mut()?
            .get(b"Font")
            .ok()
            .cloned();
        match font_obj {
            None => {
                let new = doc.add_object(Object::Dictionary(lopdf::Dictionary::new()));
                doc.get_object_mut(res_id)?
                    .as_dict_mut()?
                    .set(b"Font".to_vec(), Object::Reference(new));
                new
            }
            Some(Object::Dictionary(d)) => {
                let new = doc.add_object(Object::Dictionary(d));
                doc.get_object_mut(res_id)?
                    .as_dict_mut()?
                    .set(b"Font".to_vec(), Object::Reference(new));
                new
            }
            Some(Object::Reference(id)) => resolve_ref(doc, id)?,
            Some(other) => return Err(format!("非法 Font: {other:?}").into()),
        }
    };
    doc.get_object_mut(font_dict_id)?.as_dict_mut()?.set(
        cjk_font::FONT_KEY.as_bytes().to_vec(),
        Object::Reference(font.font_id),
    );
    Ok(())
}

fn append_content(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    ops: &str,
) -> Result<(), Box<dyn Error>> {
    let id = doc.add_object(Stream::new(Default::default(), ops.as_bytes().to_vec()));
    insert_content_stream(doc, page_id, id, true)?;
    Ok(())
}

/// 画一段文字；`center` 为 true 时按字体实际宽度水平居中到 x。
fn draw_text(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
    text: &str,
    size: f32,
    x: f32,
    y: f32,
    center: bool,
) -> Result<(), Box<dyn Error>> {
    if text.is_empty() {
        return Ok(());
    }
    let x0 = if center {
        x - cjk_font::text_width(font, text, size) / 2.0
    } else {
        x
    };
    append_content(
        doc,
        page_id,
        &cjk_font::text_content(font, text, size, x0, y),
    )
}

fn stroke_rect(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> Result<(), Box<dyn Error>> {
    append_content(
        doc,
        page_id,
        &format!("q\n0.5 w\n{} {} {} {} re S\nQ\n", x0, y0, x1 - x0, y1 - y0),
    )
}

fn stroke_line(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> Result<(), Box<dyn Error>> {
    append_content(
        doc,
        page_id,
        &format!("q\n0.5 w\n{} {} m {} {} l S\nQ\n", x0, y0, x1, y1),
    )
}

/// 右下角页码（`第1页/共5页`）。
/// 基线压在底部标注条内（5mm，低于水单图片/正文下边界），右边距 8mm 与版心对齐，
/// 右对齐按字体实际宽度反推起点，保证末字贴住右边距。
fn draw_page_number(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
    current: usize,
    total: usize,
) -> Result<(), Box<dyn Error>> {
    let label = format!("第{current}页/共{total}页");
    let size = 10.0;
    let x = PAGE_W - 8.0 * MM - cjk_font::text_width(font, &label, size);
    let y = 5.0 * MM;
    append_content(
        doc,
        page_id,
        &cjk_font::text_content(font, &label, size, x, y),
    )
}

fn draw_blank(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
    payment: &str,
) -> Result<(), Box<dyn Error>> {
    let margin = 8.0 * MM;
    let bottom = 20.0 * MM;
    let x0 = margin;
    let y0 = bottom + margin;
    let x1 = PAGE_W - margin;
    let y1 = PAGE_H - margin;
    // 浅灰虚线框：标识"此处粘贴纸质票据"区域
    append_content(
        doc,
        page_id,
        &format!(
            "q\n0.5 w\n0.7 0.7 0.7 RG\n[4 3] 0 d\n{} {} {} {} re S\nQ\n",
            x0,
            y0,
            x1 - x0,
            y1 - y0
        ),
    )?;
    draw_text(
        doc,
        page_id,
        font,
        "（此处粘贴纸质票据）",
        16.0,
        PAGE_W / 2.0,
        (y0 + y1) / 2.0,
        true,
    )?;
    if !payment.is_empty() {
        draw_text(
            doc,
            page_id,
            font,
            payment,
            14.0,
            PAGE_W / 2.0,
            6.0 * MM,
            true,
        )?;
    }
    Ok(())
}

/// 与行程单文字同方向（逆时针 90°）画一段文字。
///
/// 行程单摆放时逆时针转了 90°（`x' = e - s*y, y' = f + s*x`），所以票面上的水平文字
/// 在导出页里是沿 +y' 走向的：基线沿 +y'，字形的「上」沿 -x'。
/// 因此文字矩阵取 `0 1 -1 0`（行列式 +1，纯旋转）——若写成 `0 1 1 0` 行列式为 -1，
/// 那是镜像，文字会像被翻面一样左右颠倒。
/// 文字从基线 `(x, y)` 沿 +y' 延伸，沿 -x' 占据一个字号的高度。
fn draw_rotated_text(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
    text: &str,
    size: f32,
    x: f32,
    y: f32,
) -> Result<(), Box<dyn Error>> {
    if text.is_empty() {
        return Ok(());
    }
    let mut hex = String::new();
    for c in text.chars() {
        if let Some(&cid) = font.cid.get(&c) {
            hex.push_str(&format!("{cid:04X}"));
        }
    }
    append_content(
        doc,
        page_id,
        &format!(
            "q\nBT\n/{} {} Tf\n0 1 -1 0 {} {} Tm\n<{}> Tj\nET\nQ\n",
            cjk_font::FONT_KEY,
            size,
            x,
            y,
            hex
        ),
    )
}

/// 规划行程单页上的逐行标注：每条行程一行，支付单号写在该行内容的右侧（导出页里
/// 就是该行竖条的顶端外侧），与该行严格对齐。
///
/// `rows` 里每项是 `(行位置, 支付单号)`，行位置来自解析行程单时记录的 `ItineraryRowPos`
/// （见 `models::invoice`），导出不再重新解析行程单。
///
/// 返回 `None` = 有某一行放不下（单号太长/页面太满），由调用方回退到独立表格页，
/// 保证每笔支付单号都查得到。
fn plan_row_marks(
    src_box: (f32, f32, f32, f32),
    rotate: bool,
    over_std: bool,
    rows: &[(ItineraryRowPos, String)],
) -> Option<Vec<RowMark>> {
    if rows.is_empty() || !rotate {
        return None;
    }
    let (matrix, s) = page_matrix(src_box, rotate, over_std);
    let (e, f) = (matrix[4], matrix[5]);
    let (bx0, by1) = (src_box.0, src_box.3);
    let page_w = src_box.2 - src_box.0;
    let page_h = src_box.3 - src_box.1;
    // 版心上边界：标注沿竖直方向延伸时不能越过它（再往上就是页边距）
    let top_limit = PAGE_H - 8.0 * MM;

    let mut out = Vec::with_capacity(rows.len());
    for (pos, payment_id) in rows {
        if payment_id.is_empty() {
            continue;
        }
        // 行的 PDF 坐标（y 自下向上）；行竖条在导出页的水平范围
        // （x' = e - s*y：行的上边界 PDF y 较大 → 落在导出页更靠左）
        let y_top = by1 - pos.top_ratio as f32 * page_h;
        let y_bot = by1 - pos.bottom_ratio as f32 * page_h;
        let (x_lo, x_hi) = (e - s * y_top, e - s * y_bot);
        // 该行内容右边界 → 标注起点（导出页 y'）
        let y_start = f + s * (bx0 + pos.right_ratio as f32 * page_w);
        let avail = top_limit - y_start;
        if avail <= 0.0 {
            return None;
        }
        // 单号是数字/字母：按半角 0.5em 估宽（字体子集创建前算不出真宽，估算足够准）
        let chars: Vec<char> = payment_id.chars().collect();
        let units = chars.len() as f32 * 0.5;
        if units <= 0.0 {
            continue;
        }
        let row_w = (x_hi - x_lo).abs();
        let mut size = MARK_MAX_SIZE.min(avail / units);
        let mut lines = vec![payment_id.clone()];
        // 一行放不下（如天府通/高德这类表格占满页宽的行程单）→ 折行。
        // 折的方向是字高方向（行竖条宽度方向），所以段数多了要确认这一行竖条排得下。
        if size < MARK_MIN_SIZE {
            let mut fitted: Option<(f32, usize)> = None;
            for n in 2..=MARK_MAX_LINES {
                let per = chars.len().div_ceil(n); // 每段字符数（最后一段可能短）
                let s = MARK_MAX_SIZE.min(avail / (per as f32 * 0.5));
                let block_w = s * (1.0 + (n - 1) as f32 * MARK_LINE_STEP);
                if s >= MARK_MIN_SIZE && block_w <= row_w {
                    fitted = Some((s, n));
                    break;
                }
            }
            match fitted {
                Some((s, n)) => {
                    let per = chars.len().div_ceil(n);
                    lines = chars.chunks(per).map(|c| c.iter().collect()).collect();
                    size = s;
                }
                None => return None,
            }
        }
        // 字高方向居中于该行竖条，避免压到相邻行：文字沿 -x' 从基线立起一个字号，
        // 第 i 段基线在 +x' 方向偏移 i×行距（阅读视角里就是「下一行」）
        let n = lines.len() as f32;
        out.push(RowMark {
            lines,
            size,
            x: (x_lo + x_hi) / 2.0 - size * ((n - 1.0) * MARK_LINE_STEP - 1.0) / 2.0,
            y: y_start,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn draw_table(
    doc: &mut lopdf::Document,
    page_id: ObjectId,
    font: &cjk_font::CjkFont,
    rows: &[(usize, f64, String)],
    total: Option<f64>,
) -> Result<(), Box<dyn Error>> {
    let col_w = [45.0 * MM, 65.0 * MM, 110.0 * MM];
    let total_w = col_w[0] + col_w[1] + col_w[2];
    let table_left = (PAGE_W - total_w) / 2.0;
    let row_h = 10.0 * MM;
    let header_top = PAGE_H - 25.0 * MM;
    let header_bot = header_top - row_h;
    let v1_x = table_left + col_w[0];
    let v2_x = table_left + col_w[0] + col_w[1];
    let h_margin = 5.0 * MM;
    let text_y = |bottom: f32| bottom + 2.5 * MM;

    stroke_rect(
        doc,
        page_id,
        table_left,
        header_bot,
        table_left + total_w,
        header_top,
    )?;
    for vx in [v1_x, v2_x] {
        stroke_line(doc, page_id, vx, header_bot, vx, header_top)?;
    }
    draw_text(
        doc,
        page_id,
        font,
        "行程序号",
        12.0,
        table_left + h_margin,
        text_y(header_bot),
        false,
    )?;
    draw_text(
        doc,
        page_id,
        font,
        "行程金额",
        12.0,
        v1_x + h_margin,
        text_y(header_bot),
        false,
    )?;
    draw_text(
        doc,
        page_id,
        font,
        "支付单号",
        12.0,
        v2_x + h_margin,
        text_y(header_bot),
        false,
    )?;

    for (i, (seq, amt, pay_id)) in rows.iter().enumerate() {
        let row_top = header_bot - row_h * i as f32;
        let row_bot = row_top - row_h;
        stroke_rect(
            doc,
            page_id,
            table_left,
            row_bot,
            table_left + total_w,
            row_top,
        )?;
        for vx in [v1_x, v2_x] {
            stroke_line(doc, page_id, vx, row_bot, vx, row_top)?;
        }
        draw_text(
            doc,
            page_id,
            font,
            &seq.to_string(),
            11.0,
            table_left + h_margin,
            text_y(row_bot),
            false,
        )?;
        draw_text(
            doc,
            page_id,
            font,
            &format!("{:.2}", amt),
            11.0,
            v1_x + h_margin,
            text_y(row_bot),
            false,
        )?;
        draw_text(
            doc,
            page_id,
            font,
            pay_id,
            11.0,
            v2_x + h_margin,
            text_y(row_bot),
            false,
        )?;
    }
    if let Some(total) = total {
        let i = rows.len() as f32;
        let row_top = header_bot - row_h * i;
        let row_bot = row_top - row_h;
        stroke_rect(
            doc,
            page_id,
            table_left,
            row_bot,
            table_left + total_w,
            row_top,
        )?;
        for vx in [v1_x, v2_x] {
            stroke_line(doc, page_id, vx, row_bot, vx, row_top)?;
        }
        draw_text(
            doc,
            page_id,
            font,
            "合计",
            11.0,
            table_left + h_margin,
            text_y(row_bot),
            false,
        )?;
        draw_text(
            doc,
            page_id,
            font,
            &format!("{:.2}", total),
            11.0,
            v1_x + h_margin,
            text_y(row_bot),
            false,
        )?;
    }
    Ok(())
}

/// 把一张发票关联的水单文件转成页序列：PDF 逐页矢量嵌入，图片单独成页。
/// 水单必须紧跟该发票的页，否则审核时对不上是哪张票的水单。
/// 方向统一摆正：竖版（图片按 EXIF 摆正后的视觉方向 / PDF 源页）逆时针转 90°，
/// 长边在上、头部朝左、尾部朝右。
fn push_water_bill_specs(
    specs: &mut Vec<PageSpec>,
    chars: &mut BTreeSet<char>,
    result: &MatchResult,
    mut ocr: Option<&mut crate::ocr::OcrEngine>,
) {
    let bills = &result.invoice.water_bills;
    if bills.is_empty() {
        return;
    }
    let total = bills.len();
    for (i, bill) in bills.iter().enumerate() {
        if !Path::new(bill).exists() {
            eprintln!("水单文件不存在，跳过: {}", bill);
            continue;
        }
        if super::water_bill::is_pdf_file(bill) {
            let src = match lopdf::Document::load(bill) {
                Ok(src) => src,
                Err(e) => {
                    eprintln!("水单 PDF 打不开，跳过 {}: {}", bill, e);
                    continue;
                }
            };
            let page_count = src.get_pages().len() as u32;
            for page in 0..page_count {
                // 与图片水单同规则摆正方向：竖版源页逆时针转 90°，
                // 长边在上、头部朝左、尾部朝右（横版源页本就如此，不动）
                let rotate = src_page_box(&src, page)
                    .map(|(x0, y0, x1, y1)| (y1 - y0) > (x1 - x0))
                    .unwrap_or(false);
                specs.push(PageSpec::Invoice {
                    pdf: bill.clone(),
                    page,
                    rotate,
                    payment: String::new(),
                    over_std: None,
                    row_marks: Vec::new(),
                });
            }
        } else if super::water_bill::is_image_file(bill) {
            let caption = if total > 1 {
                format!("水单 {}/{}", i + 1, total)
            } else {
                "水单".to_string()
            };
            chars.extend(caption.chars());
            // 借 OCR 判一下文字朝哪：长边在上由几何决定，朝向决定转 0/90/180/270 里的哪个
            let upright_cw = ocr.as_deref_mut().and_then(|engine| engine.upright_cw_rotation(bill));
            specs.push(PageSpec::WaterBill {
                image: bill.clone(),
                caption,
                upright_cw,
            });
        } else {
            eprintln!("不支持的水单格式，跳过: {}", bill);
        }
    }
}

pub fn generate_comparison_image_pdf(
    match_results: &[MatchResult],
    invoice_dir: &str,
    output_path: &str,
    destination: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    generate_comparison_image_pdf_with_ocr(match_results, invoice_dir, output_path, destination, None)
}

/// 同上，但可传 OCR 引擎：水单图片会用它判断文字朝向，从而摆正方向。
/// 传 None 时水单方向只按 EXIF + 长边几何规则处理。
pub fn generate_comparison_image_pdf_with_ocr(
    match_results: &[MatchResult],
    invoice_dir: &str,
    output_path: &str,
    destination: Option<&str>,
    mut ocr: Option<&mut crate::ocr::OcrEngine>,
) -> Result<(), Box<dyn Error>> {
    // 对照单各页先按类别（车、船票 → 飞机票 → … → 住宿费 → …），同类别内按业务时间
    // 从早到晚：车船票/飞机票看票面出行日期，通行费看通行时间，住宿费看入住日期，
    // 市内交通看最早行程时间（详见 `export_order`）。稳定排序保证同时间的页面保持
    // 原顺序，同一发票的「发票页 + 水单 + 行程单/行程表」仍连续成组。
    let ordered = super::export_order::order_for_statement(match_results);

    let mut specs: Vec<PageSpec> = Vec::new();
    let mut chars: BTreeSet<char> = BTreeSet::new();
    chars.extend("微信支付宝单号：，。发票金额实报（此处粘贴纸质票据）行程序号支付、合计".chars());
    chars.extend("第页/共".chars()); // 页码文字
    chars.extend('0'..='9');

    for result in ordered {
        match &result.invoice.source {
            InvoiceSource::Manual => {
                let payment = build_payment_text(result);
                chars.extend(payment.chars());
                specs.push(PageSpec::Blank { payment });
            }
            InvoiceSource::Pdf(pdf_path) => {
                let is_virtual = result.invoice.invoice_number.is_empty()
                    && matches!(result.invoice.category, InvoiceCategory::CityTransport)
                    && !result.invoice.itineraries.is_empty();
                if !is_virtual {
                    let payment = build_payment_text(result);
                    let over_std = build_over_std(result, destination);
                    chars.extend(payment.chars());
                    if let Some(ref o) = over_std {
                        chars.extend(o.chars());
                    }
                    specs.push(PageSpec::Invoice {
                        pdf: pdf_path.clone(),
                        page: 0,
                        rotate: false,
                        payment,
                        over_std,
                        row_marks: Vec::new(),
                    });
                }
            }
            _ => {}
        }

        // 水单：紧跟本张发票之后（住宿超过 1 天需补充的付款水单，用户随时可补）
        push_water_bill_specs(&mut specs, &mut chars, result, ocr.as_deref_mut());

        if matches!(result.invoice.category, InvoiceCategory::CityTransport)
            && !result.invoice.itineraries.is_empty()
        {
            // 支付单号逐行标注在行程单上：位置来自解析行程单时记录的 `ItineraryRowPos`，
            // 导出直接复用，不重新解析。未配上支付的行程不写任何字样（留空）。
            let mut by_page: std::collections::BTreeMap<u32, Vec<(ItineraryRowPos, String)>> =
                std::collections::BTreeMap::new();
            let mut has_any_payment = false;
            let mut missing_pos = false;
            for (i, itin) in result.invoice.itineraries.iter().enumerate() {
                let pay_id = result
                    .payment_for_itinerary(i)
                    .map(|p| p.transaction_id.clone())
                    .unwrap_or_default();
                if pay_id.is_empty() {
                    continue;
                }
                has_any_payment = true;
                chars.extend(pay_id.chars());
                match &itin.row_pos {
                    Some(pos) => by_page.entry(pos.page).or_default().push((pos.clone(), pay_id)),
                    // 有单号却不知道它在行程单哪一行（旧数据 / OCR 路径）→ 整份回退表格页
                    None => missing_pos = true,
                }
            }

            let mut marked = false;
            if let Some(filename) = &result.invoice.itinerary_file {
                // 文件库按内容哈希分目录存放，发票与行程单不在同一目录，必须按文件名
                // 到库内找（见 `pdf::resolve_itinerary_pdf`），不能只拼 invoice_dir
                if let Some(pdf_path) = super::resolve_itinerary_pdf(invoice_dir, filename) {
                    let src = lopdf::Document::load(&pdf_path)?;
                    let page_count = src.get_pages().len() as u32;
                    let usable = !by_page.is_empty()
                        && !missing_pos
                        && by_page.keys().all(|p| *p < page_count);
                    let mut plans: Vec<Vec<RowMark>> = vec![Vec::new(); page_count as usize];
                    if usable {
                        let mut all_ok = true;
                        for (p, rows) in &by_page {
                            match plan_row_marks(src_page_box(&src, *p)?, true, false, rows) {
                                Some(marks) => plans[*p as usize] = marks,
                                None => {
                                    all_ok = false;
                                    break;
                                }
                            }
                        }
                        marked = all_ok;
                        if !all_ok {
                            plans = vec![Vec::new(); page_count as usize];
                        }
                    }
                    for p in 0..page_count {
                        specs.push(PageSpec::Invoice {
                            pdf: pdf_path.to_string_lossy().to_string(),
                            page: p,
                            rotate: true,
                            payment: String::new(),
                            over_std: None,
                            row_marks: std::mem::take(&mut plans[p as usize]),
                        });
                    }
                }
            }

            if !marked && has_any_payment {
                // 兜底：标注排不下时（单号过长 / 页面排满 / 缺行位置 / 没关联行程单文件）
                // 仍出独立表格页，保证支付单号一定对得上行程。
                // 没有任何支付单号时不生成此页（空表格对审核没有价值）。
                let mut rows: Vec<(usize, f64, String)> = Vec::new();
                for (i, itin) in result.invoice.itineraries.iter().enumerate() {
                    let pay_id = result
                        .payment_for_itinerary(i)
                        .map(|p| p.transaction_id.clone())
                        .unwrap_or_default();
                    chars.extend(pay_id.chars());
                    chars.extend(format!("{:.2}", itin.amount).chars());
                    rows.push((i + 1, itin.amount, pay_id));
                }
                if !rows.is_empty() {
                    let total: f64 = rows.iter().map(|(_, amt, _)| amt).sum();
                    let chunks: Vec<_> = rows.chunks(17).collect();
                    for (i, chunk) in chunks.iter().enumerate() {
                        specs.push(PageSpec::Table {
                            rows: chunk.to_vec(),
                            total: if i == chunks.len() - 1 {
                                Some(total)
                            } else {
                                None
                            },
                        });
                    }
                }
            }
        }
    }

    let mut doc = new_document();
    let font = cjk_font::embed(&mut doc, &chars)?;

    for spec in &specs {
        match spec {
            PageSpec::Invoice {
                pdf,
                page,
                rotate,
                payment,
                over_std,
                row_marks,
            } => {
                let src = lopdf::Document::load(pdf)?;
                let src_box = src_page_box(&src, *page)?;
                let page_id = copy_page_safe(&mut doc, &src, *page)?;
                place_page(&mut doc, page_id, src_box, *rotate, over_std.is_some())?;
                register_font(&mut doc, page_id, &font)?;
                // 行程单页：逐行支付单号标注（与该行对齐、与票面文字同方向）
                for m in row_marks {
                    for (i, line) in m.lines.iter().enumerate() {
                        let x = m.x + i as f32 * m.size * MARK_LINE_STEP;
                        draw_rotated_text(&mut doc, page_id, &font, line, m.size, x, m.y)?;
                    }
                }
                if let Some(ref ov) = over_std {
                    draw_text(
                        &mut doc,
                        page_id,
                        &font,
                        ov,
                        14.0,
                        PAGE_W / 2.0,
                        12.0 * MM,
                        true,
                    )?;
                }
                if !payment.is_empty() {
                    draw_text(
                        &mut doc,
                        page_id,
                        &font,
                        payment,
                        14.0,
                        PAGE_W / 2.0,
                        6.0 * MM,
                        true,
                    )?;
                }
            }
            PageSpec::Blank { payment } => {
                let page_id = create_blank_page(&mut doc, PAGE_W, PAGE_H)?;
                register_font(&mut doc, page_id, &font)?;
                draw_blank(&mut doc, page_id, &font, payment)?;
            }
            PageSpec::Table { rows, total } => {
                let page_id = create_blank_page(&mut doc, PAGE_W, PAGE_H)?;
                register_font(&mut doc, page_id, &font)?;
                draw_table(&mut doc, page_id, &font, rows, *total)?;
            }
            PageSpec::WaterBill {
                image,
                caption,
                upright_cw,
            } => {
                let page_id = create_blank_page(&mut doc, PAGE_W, PAGE_H)?;
                let margin = 8.0 * MM;
                let bottom_text_h = 20.0 * MM;
                let avail = (
                    PAGE_W - margin * 2.0,
                    PAGE_H - margin * 2.0 - bottom_text_h,
                );
                // 图片区居中于「去掉底部标注条之后」的区域，标注固定在页底
                let center = (PAGE_W / 2.0, (PAGE_H - bottom_text_h) / 2.0);
                super::water_bill::place_image_on_page(
                    &mut doc,
                    page_id,
                    image,
                    avail,
                    center,
                    *upright_cw,
                )?;
                register_font(&mut doc, page_id, &font)?;
                draw_text(
                    &mut doc,
                    page_id,
                    &font,
                    caption,
                    14.0,
                    PAGE_W / 2.0,
                    6.0 * MM,
                    true,
                )?;
            }
        }
    }

    // 页码统一在全部页生成完之后追加：页数以最终页树为准，避免漏页/错号
    let pages = doc.get_pages();
    let total_pages = pages.len();
    for (i, (_, page_id)) in pages.into_iter().enumerate() {
        register_font(&mut doc, page_id, &font)?;
        draw_page_number(&mut doc, page_id, &font, i + 1, total_pages)?;
    }

    doc.save(output_path)?;
    Ok(())
}
