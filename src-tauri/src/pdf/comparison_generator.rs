use crate::models::match_result::MatchResult;
use genpdf::{elements, fonts, Document};
use std::error::Error;

/// 加载中文字体。
///
/// 来源统一走 [`crate::pdf::font_source`]：桌面用系统字体，Android 用随 APK 内嵌的
/// TrueType 字体 —— 系统自带的 Noto CJK 是 CFF 轮廓，genpdf 依赖的 rusttype
/// （`Font::from_bytes` 只认 TrueType glyf）解析不了，读它必然失败。
fn load_chinese_fonts() -> Result<fonts::FontFamily<fonts::FontData>, Box<dyn Error>> {
    let src = crate::pdf::font_source::load()?;
    let origin = src.origin;
    let regular = fonts::FontData::new(src.bytes.into_owned(), None)
        .map_err(|e| format!("加载中文字体失败（{origin}）: {e}"))?;
    let bold = regular.clone();
    Ok(fonts::FontFamily {
        regular: regular.clone(),
        bold: bold.clone(),
        italic: regular,
        bold_italic: bold,
    })
}

pub fn generate_comparison_pdf(
    match_results: &[MatchResult],
    unmatched_invoice_ids: &[String],
    unmatched_payment_ids: &[String],
    output_path: &str,
) -> Result<(), Box<dyn Error>> {
    let font_family = load_chinese_fonts()?;

    let mut doc = Document::new(font_family);
    doc.set_title("发票-支付对照表");

    // 标题
    doc.push(elements::Paragraph::new("发票-支付对照表").aligned(genpdf::Alignment::Center));

    // 已匹配项（与对照 PDF / 对照 HTML / 信息对照单同序：先类别，同类别内按业务时间）
    doc.push(elements::Paragraph::new("\n已匹配项目："));
    for (i, result) in super::export_order::order_for_statement(match_results)
        .iter()
        .enumerate()
    {
        doc.push(elements::Paragraph::new(format!(
            "\n{}. 发票号码：{}  金额：{:.2}  类型：{:?}  差额：{:.2}",
            i + 1,
            result.invoice.invoice_number,
            result.invoice.amount,
            result.match_type,
            result.amount_diff,
        )));

        doc.push(elements::Paragraph::new("   对应支付："));
        for p in &result.payments {
            doc.push(elements::Paragraph::new(format!(
                "     - {}  金额：{:.2}  时间：{}",
                p.merchant_name, p.amount, p.transaction_time
            )));
        }
    }

    // 未匹配发票
    if !unmatched_invoice_ids.is_empty() {
        doc.push(elements::Paragraph::new("\n未匹配发票："));
        for id in unmatched_invoice_ids {
            doc.push(elements::Paragraph::new(format!("  - {}", id)));
        }
    }

    // 未匹配支付
    if !unmatched_payment_ids.is_empty() {
        doc.push(elements::Paragraph::new("\n未匹配支付："));
        for id in unmatched_payment_ids {
            doc.push(elements::Paragraph::new(format!("  - {}", id)));
        }
    }

    doc.render_to_file(output_path)?;
    Ok(())
}
