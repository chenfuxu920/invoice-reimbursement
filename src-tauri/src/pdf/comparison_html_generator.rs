use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::Path;

use crate::models::invoice::{InvoiceCategory, InvoiceSource};
use crate::models::match_result::MatchResult;

/// 行程单图片上的一条支付单号标注：贴在对应行程行的右侧，与该行同一水平线。
/// 行程单图片保持原方向，所以标注是横向文字（与票面文字同方向）。
#[derive(Clone)]
struct RowMark {
    /// 行中心在页面高度上的位置（%）
    top_pct: f64,
    /// 行内容右边界在页面宽度上的位置（%）——标注从这里往右排
    left_pct: f64,
    text: String,
}

enum OutputBlock {
    Invoice {
        img: String,
        payment: String,
    },
    /// 手动添加的空发票：无源图片，留白页用于粘贴纸质票据
    BlankInvoice {
        payment: String,
    },
    /// 行程单页：图片 + 逐行支付单号标注（位置来自解析时记录的行程行坐标）。
    /// 缺行坐标（旧数据 / OCR 路径）时 `rows` 非空 → 回退到独立表格页，单号不丢。
    Itinerary {
        imgs: Vec<String>,
        /// 与 `imgs` 平行：每页图片上要画的标注
        marks_by_page: Vec<Vec<RowMark>>,
        rows: Vec<(usize, f64, String)>,
    },
}

pub fn generate_comparison_html(
    match_results: &[MatchResult],
    invoice_dir: &str,
    output_dir: &str,
    dpi: u32,
) -> Result<String, Box<dyn Error>> {
    std::fs::create_dir_all(output_dir)?;

    // 对照单各页先按类别、同类别内按业务时间排序，与对照 PDF、信息对照单保持一致
    // （车、船票 → 飞机票 → … → 住宿费，详见 `export_order`）。
    let ordered = super::export_order::order_for_statement(match_results);

    // 发票自身的 PDF 不能被当成行程单（key 统一成反斜杠形式再比对）
    let mut seen_pdfs: HashMap<String, &MatchResult> = HashMap::new();
    for result in &ordered {
        if let InvoiceSource::Pdf(pdf_path) = &result.invoice.source {
            seen_pdfs.entry(normalize_path(pdf_path)).or_insert(result);
        }
    }

    let itinerary_pdfs = find_itinerary_pdfs(invoice_dir, &seen_pdfs);

    let mut blocks: Vec<OutputBlock> = Vec::new();
    // 已用过的行程单：排序后发票顺序会变，必须优先按发票显式关联的 itinerary_file 取
    // 行程单，找不到才按目录顺序兜底，否则「发票 ↔ 行程单」会错配。
    let mut used_itinerary_pdfs: HashSet<String> = HashSet::new();

    for result in ordered {
        match &result.invoice.source {
            InvoiceSource::Manual => {
                let payment_text = build_payment_text(result);
                blocks.push(OutputBlock::BlankInvoice {
                    payment: payment_text,
                });
            }
            InvoiceSource::Pdf(pdf_path) => {
                let img_path =
                    super::image_embedder::render_pdf_page_to_png(pdf_path, 0, output_dir, dpi)?;
                let rel = img_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();

                let payment_text = build_payment_text(result);
                blocks.push(OutputBlock::Invoice {
                    img: rel,
                    payment: payment_text,
                });
            }
            _ => {}
        }

        if matches!(result.invoice.category, InvoiceCategory::CityTransport) {
            let mut itinerary_imgs: Vec<String> = Vec::new();
            let itinerary_pdf = result
                .invoice
                .itinerary_file
                .as_ref()
                // 文件库按内容哈希分目录存放，发票与行程单不在同一目录，
                // 只拼 invoice_dir 会找不到（见 `pdf::resolve_itinerary_pdf`）
                .and_then(|name| super::resolve_itinerary_pdf(invoice_dir, name))
                .map(|p| normalize_path(&p.to_string_lossy()))
                .filter(|p| !used_itinerary_pdfs.contains(p))
                .or_else(|| {
                    itinerary_pdfs
                        .iter()
                        .map(|p| normalize_path(p))
                        .find(|p| !used_itinerary_pdfs.contains(p))
                });
            if let Some(pdf) = itinerary_pdf {
                used_itinerary_pdfs.insert(pdf.clone());
                let imgs =
                    super::image_embedder::render_pdf_all_pages_to_pngs(&pdf, output_dir, dpi)?;
                for p in imgs {
                    itinerary_imgs.push(
                        p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string(),
                    );
                }
            }

            // 支付单号标注：贴在对应行程行右侧（位置来自解析时记录的 `ItineraryRowPos`）。
            // 未配上支付的行程不写任何字样（留空）。
            let page_count = itinerary_imgs.len();
            let mut marks_by_page: Vec<Vec<RowMark>> = vec![Vec::new(); page_count];
            let mut rows: Vec<(usize, f64, String)> = Vec::new();
            let mut missing_pos = false;
            for (i, itin) in result.invoice.itineraries.iter().enumerate() {
                let pay_id = result
                    .payment_for_itinerary(i)
                    .map(|p| p.transaction_id.clone())
                    .unwrap_or_default();
                if pay_id.is_empty() {
                    continue;
                }
                rows.push((i + 1, itin.amount, pay_id.clone()));
                match &itin.row_pos {
                    Some(pos) if (pos.page as usize) < page_count => {
                        marks_by_page[pos.page as usize].push(RowMark {
                            top_pct: (pos.top_ratio + pos.bottom_ratio) / 2.0 * 100.0,
                            left_pct: pos.right_ratio * 100.0 + 0.5,
                            text: pay_id,
                        })
                    }
                    // 有单号却不知道它在行程单哪一行 → 整份回退表格页
                    _ => missing_pos = true,
                }
            }
            if missing_pos {
                marks_by_page = vec![Vec::new(); page_count];
            } else {
                rows.clear();
            }

            blocks.push(OutputBlock::Itinerary {
                imgs: itinerary_imgs,
                marks_by_page,
                rows,
            });
        }
    }

    let html_path = Path::new(output_dir).join("发票对照单.html");
    let html = build_html(&blocks);
    std::fs::write(&html_path, &html)?;
    Ok(html_path.to_string_lossy().to_string())
}

fn normalize_path(s: &str) -> String {
    s.replace('/', "\\")
}

/// 构造支付单号文本。市内交通且有行程明细时返回空（由行程表格单独展示）。
fn build_payment_text(result: &MatchResult) -> String {
    let has_itinerary = matches!(result.invoice.category, InvoiceCategory::CityTransport)
        && !result.invoice.itineraries.is_empty();
    if has_itinerary || result.payments.is_empty() {
        return String::new();
    }
    if result.payments.len() == 1 {
        format!("支付单号：{}", result.payments[0].transaction_id)
    } else {
        let ids: Vec<&str> = result
            .payments
            .iter()
            .map(|p| p.transaction_id.as_str())
            .collect();
        format!("支付单号：{}", ids.join("，"))
    }
}

fn find_itinerary_pdfs(dir: &str, invoice_pdfs: &HashMap<String, &MatchResult>) -> Vec<String> {
    let dir_path = Path::new(dir);
    if !dir_path.is_dir() {
        return Vec::new();
    }

    let mut result = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir_path) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if ext == "pdf" {
                let path_str = path.to_string_lossy().to_string();
                let normalized = normalize_path(&path_str);
                if !invoice_pdfs.contains_key(&normalized) {
                    result.push(path_str);
                }
            }
        }
    }
    result.sort();
    result
}

fn build_html(blocks: &[OutputBlock]) -> String {
    let mut html = String::new();

    html.push_str("<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"UTF-8\">\n<title>发票对照单</title>\n<style>");
    html.push_str("\n  @page { size: A4 landscape; margin: 12mm; }");
    html.push_str("\n  * { margin: 0; padding: 0; box-sizing: border-box; }");
    html.push_str("\n  body { font-family: \"SimSun\", serif; background: #f0f0f0; }");
    html.push_str("\n  .page { page-break-after: always; width: 771px; min-height: 516px; display: flex; flex-direction: column; align-items: center; justify-content: center; background: #fff; margin: 0 auto; padding: 0; }");
    html.push_str("\n  .invoice-img { max-width: 95%; max-height: 80%; object-fit: contain; }");
    html.push_str("\n  .payment-bar { width: 100%; text-align: center; padding: 10px 0; font-size: 16px; font-weight: bold; border-top: 2px dashed #333; margin-top: 8px; font-family: \"Consolas\", monospace; }");
    // 行程单页：图片原方向 + 逐行支付单号标注（绝对定位贴在对应行程行右侧）
    html.push_str("\n  .itinerary-wrap { position: relative; display: inline-block; }");
    html.push_str(
        "\n  .itinerary-img { max-width: 100%; max-height: 88%; display: block; object-fit: contain; }",
    );
    html.push_str("\n  .row-marks { position: absolute; inset: 0; }");
    html.push_str("\n  .row-mark { position: absolute; white-space: nowrap; font-family: \"Consolas\", monospace; font-size: 10px; line-height: 1; transform: translateY(-50%); }");
    // 表格页：仅在拿不到行程行坐标（旧数据 / OCR 路径）时兜底
    html.push_str("\n  .table-page { justify-content: flex-start; padding-top: 30px; }");
    html.push_str(
        "\n  .table-page h3 { font-size: 16px; margin-bottom: 15px; letter-spacing: 2px; }",
    );
    html.push_str("\n  .pay-table { width: 85%; border-collapse: collapse; font-size: 14px; margin-top: 10px; }");
    html.push_str("\n  .pay-table th { border: 1px solid #000; padding: 8px 10px; background: #e8e8e8; font-weight: bold; text-align: center; }");
    html.push_str(
        "\n  .pay-table td { border: 1px solid #000; padding: 6px 10px; text-align: center; }",
    );
    html.push_str("\n  .col-seq { width: 15%; } .col-amt { width: 25%; } .col-pay { width: 60%; font-family: \"Consolas\", monospace; }");
    html.push_str("\n  .blank-page { justify-content: space-between; padding: 12mm; }");
    html.push_str("\n  .paste-placeholder { flex: 1; display: flex; align-items: center; justify-content: center; border: 2px dashed #999; color: #999; font-size: 18px; letter-spacing: 2px; margin-bottom: 8px; }");
    html.push_str("\n  @media print { body { background: #fff; } .page { margin: 0; } }");
    html.push_str("\n</style>\n</head>\n<body>\n");

    for block in blocks {
        match block {
            OutputBlock::Invoice { img, payment } => {
                let show_payment = !payment.is_empty();
                html.push_str("<div class=\"page\">\n  <div style=\"position: relative; display: flex; flex-direction: column; align-items: center;\">\n    <img class=\"invoice-img\" src=\"");
                html.push_str(img);
                html.push_str("\" alt=\"发票\">");
                if show_payment {
                    html.push_str("\n    <div style=\"position: absolute; bottom: 20px; left: 0; right: 0; text-align: center; font-size: 15px; font-weight: bold; font-family: \"Consolas\", monospace; color: #000;\">");
                    html.push_str(payment);
                    html.push_str("</div>");
                }
                html.push_str("\n  </div>\n</div>\n");
            }
            OutputBlock::BlankInvoice { payment } => {
                let show_payment = !payment.is_empty();
                html.push_str("<div class=\"page blank-page\">\n  <div class=\"paste-placeholder\">（此处粘贴纸质票据）</div>\n");
                if show_payment {
                    html.push_str("  <div class=\"payment-bar\">");
                    html.push_str(&payment);
                    html.push_str("</div>\n");
                }
                html.push_str("</div>\n");
            }
            OutputBlock::Itinerary {
                imgs,
                marks_by_page,
                rows,
            } => {
                for (idx, img_rel) in imgs.iter().enumerate() {
                    let marks = marks_by_page.get(idx).map(|v| v.as_slice()).unwrap_or(&[]);
                    if marks.is_empty() {
                        html.push_str("<div class=\"page\">\n  <img class=\"itinerary-img\" src=\"");
                        html.push_str(img_rel);
                        html.push_str("\" alt=\"行程单\">\n</div>\n");
                        continue;
                    }
                    html.push_str("<div class=\"page\">\n  <div class=\"itinerary-wrap\">\n    <img class=\"itinerary-img\" src=\"");
                    html.push_str(img_rel);
                    html.push_str("\" alt=\"行程单\">\n    <div class=\"row-marks\">\n");
                    for m in marks {
                        html.push_str(&format!(
                            "      <div class=\"row-mark\" style=\"top:{:.3}%;left:{:.3}%\">{}</div>\n",
                            m.top_pct, m.left_pct, m.text
                        ));
                    }
                    html.push_str("    </div>\n  </div>\n</div>\n");
                }

                // 兜底：没有行坐标时仍出表格页，保证支付单号对得上行程
                if !rows.is_empty() {
                    let max_rows_per_page: usize = 17;
                    let total: f64 = rows.iter().map(|(_, amt, _)| amt).sum();
                    let chunks: Vec<_> = rows.chunks(max_rows_per_page).collect();
                    let chunk_count = chunks.len();
                    for (i, chunk) in chunks.into_iter().enumerate() {
                        let is_last = i == chunk_count - 1;
                        html.push_str("<div class=\"page table-page\">\n  <h3>行程支付明细</h3>\n  <table class=\"pay-table\">\n    <thead>\n      <tr><th class=\"col-seq\">行程序号</th><th class=\"col-amt\">行程金额</th><th class=\"col-pay\">支付单号</th></tr>\n    </thead>\n    <tbody>\n");
                        for (seq, amt, pay_id) in chunk {
                            html.push_str(&format!(
                                "      <tr><td>{}</td><td>{:.2}</td><td>{}</td></tr>\n",
                                seq, amt, pay_id
                            ));
                        }
                        if is_last {
                            html.push_str(&format!("      <tr style=\"font-weight: bold;\"><td>合计</td><td>{:.2}</td><td></td></tr>\n", total));
                        }
                        html.push_str("    </tbody>\n  </table>\n</div>\n");
                    }
                }
            }
        }
    }

    html.push_str("</body>\n</html>\n");
    html
}
