//! medpdf 两个基础函数的本地等价实现（lopdf 直写）。
//!
//! 为什么不再依赖 medpdf：`medpdf` 的 `font-kit` 传递依赖会在 Windows/Linux 上链接
//! fontconfig + freetype（`yeslogic-fontconfig-sys` / `freetype-sys`），Android 目标没有
//! 这些 native 库，交叉编译直接失败。本项目只用到它的 `create_blank_page` 与
//! `insert_content_stream` 两个与字体无关的函数，因此按 medpdf 0.9.2 的原实现逐行等价
//! 搬过来（含 q/Q 配平逻辑），保证生成的 PDF 字节级行为不变。
//!
//! 对应上游：medpdf-0.9.2/src/pdf_blank_page.rs、src/pdf_watermark.rs（insert_content_stream、
//! get_content_stream_ids、count_q_balance）。

use lopdf::{dictionary, Document, Object, ObjectId, Stream};

const KEY_PAGES: &[u8] = b"Pages";
const KEY_KIDS: &[u8] = b"Kids";
const KEY_COUNT: &[u8] = b"Count";
const KEY_PARENT: &[u8] = b"Parent";
const KEY_CONTENTS: &[u8] = b"Contents";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// 新建一个空白页（A4 横版等），追加到文档页树尾部。
/// 与 medpdf::create_blank_page 等价：独立的空 Resources 字典 + 空内容流。
pub fn create_blank_page(doc: &mut Document, width: f32, height: f32) -> Result<ObjectId> {
    let media_box = vec![0.0.into(), 0.0.into(), width.into(), height.into()];
    let resources_id = doc.add_object(dictionary! {});
    let content_id = doc.add_object(Stream::new(dictionary! {}, vec![]));

    let page = dictionary! {
        "Type" => "Page",
        "MediaBox" => media_box,
        "Contents" => Object::Reference(content_id),
        "Resources" => Object::Reference(resources_id),
    };
    let page_id = doc.add_object(page);

    let pages_id = doc.catalog()?.get(KEY_PAGES)?.as_reference()?;

    // 把新页挂到 /Kids，并同步 /Count
    let pages = doc.get_object_mut(pages_id)?.as_dict_mut()?;
    let kids = pages.get_mut(KEY_KIDS)?.as_array_mut()?;
    kids.push(page_id.into());
    let new_page_count = kids.len();
    pages.set(KEY_COUNT, Object::Integer(new_page_count as i64));

    // 回填 /Parent
    let page_object = doc.get_object_mut(page_id)?.as_dict_mut()?;
    page_object.set(KEY_PARENT, Object::Reference(pages_id));

    Ok(page_id)
}

/// 把一段内容流挂到页面。`layer_over = true` 时用 `q`/`Q` 包裹已有内容，
/// 避免新内容的图形状态影响旧内容（与 medpdf 行为一致）。
pub fn insert_content_stream(
    doc: &mut Document,
    page_id: ObjectId,
    content_id: ObjectId,
    layer_over: bool,
) -> Result<()> {
    let (q_id, closing_q_id) = if layer_over {
        let existing_content_ids = get_content_stream_ids(doc, page_id)?;
        let q_balance = count_q_balance(doc, &existing_content_ids)?;

        let q_stream = Stream::new(dictionary! {}, b"q\n".to_vec());
        let q_id = doc.add_object(q_stream);

        // 已有内容可能留下未闭合的 q，补齐再额外闭合本次包裹的那一层
        let num_closing_qs = 1 + q_balance.max(0) as usize;
        let closing_content = "Q\n".repeat(num_closing_qs);
        let closing_stream = Stream::new(dictionary! {}, closing_content.into_bytes());
        let closing_q_id = doc.add_object(closing_stream);

        (Some(q_id), Some(closing_q_id))
    } else {
        (None, None)
    };

    let page_dict = doc.get_object_mut(page_id)?.as_dict_mut()?;

    if let Ok(contents) = page_dict.get_mut(KEY_CONTENTS) {
        match contents {
            Object::Array(arr) => {
                if layer_over {
                    let q = q_id.ok_or("Internal error: missing q stream ID")?;
                    let closing_q = closing_q_id.ok_or("Internal error: missing closing q stream ID")?;
                    arr.insert(0, Object::Reference(q));
                    arr.push(Object::Reference(closing_q));
                    arr.push(Object::Reference(content_id));
                } else {
                    arr.insert(0, Object::Reference(content_id));
                }
            }
            Object::Reference(id) => {
                let old_id = *id;
                *contents = if layer_over {
                    let q = q_id.ok_or("Internal error: missing q stream ID")?;
                    let closing_q = closing_q_id.ok_or("Internal error: missing closing q stream ID")?;
                    Object::Array(vec![
                        Object::Reference(q),
                        Object::Reference(old_id),
                        Object::Reference(closing_q),
                        Object::Reference(content_id),
                    ])
                } else {
                    Object::Array(vec![
                        Object::Reference(content_id),
                        Object::Reference(old_id),
                    ])
                };
            }
            _ => return Err("Unexpected page Contents type".into()),
        }
    } else {
        page_dict.set(KEY_CONTENTS, Object::Array(vec![Object::Reference(content_id)]));
    }

    Ok(())
}

/// 取页面的所有内容流 ObjectId（Contents 可能是单个引用或数组）
fn get_content_stream_ids(doc: &Document, page_id: ObjectId) -> Result<Vec<ObjectId>> {
    let page_dict = doc.get_object(page_id)?.as_dict()?;

    match page_dict.get(KEY_CONTENTS) {
        Ok(Object::Array(arr)) => Ok(arr.iter().filter_map(|o| o.as_reference().ok()).collect()),
        Ok(Object::Reference(id)) => Ok(vec![*id]),
        Ok(_) => Err("Unexpected Contents type".into()),
        Err(_) => Ok(vec![]), // 还没有内容
    }
}

/// 统计已有内容流的 q/Q 净配平数（正数 = 有未闭合的 q）
fn count_q_balance(doc: &Document, content_refs: &[ObjectId]) -> Result<isize> {
    use lopdf::content::Content;

    let mut total_balance: isize = 0;

    for &content_id in content_refs {
        let obj = doc.get_object(content_id)?;
        if let Ok(stream) = obj.as_stream() {
            let content_bytes = if stream.is_compressed() {
                std::borrow::Cow::Owned(stream.decompressed_content()?)
            } else {
                std::borrow::Cow::Borrowed(&stream.content)
            };

            match Content::decode(&content_bytes) {
                Ok(content) => {
                    for operation in content.operations.iter() {
                        match operation.operator.as_str() {
                            "q" => total_balance += 1,
                            "Q" => total_balance -= 1,
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    // 解析失败时按「已配平」处理（与上游一致），避免误补 Q
                    eprintln!(
                        "warning: 内容流 {:?} 解析失败({})，按已配平处理",
                        content_id, e
                    );
                }
            }
        }
    }

    Ok(total_balance)
}
