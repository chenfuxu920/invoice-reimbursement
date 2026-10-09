//! Layer 2：标识号取值（发票号码）。
//!
//! 与 [`amount_util`](crate::parser::amount_util)、
//! [`station_util`](crate::parser::station_util) 同层：把「**一个发票号码长什么样**」
//! 收口到一处；「号码在标签左边还是右边」属于 Layer 1 定位，由本模块按顺序试。
//!
//! 存在理由：同一个字段此前有 5 处实现，数字长度约束互相打架——
//! `\d+`（无约束）/ `\d{8,20}` / `\d{8,30}` / `\d{18,22}`，
//! 且「标签含空格」被当成第二种格式各写了一遍。
//! 现在词法只有 [`INVOICE_NO`] 一个来源，标签只有
//! [`label_util::INVOICE_NO_LABELS`] 一个来源。

use regex::Regex;
use std::sync::OnceLock;

use crate::parser::label_util;

/// 发票号码词法：8 位（老式）～ 30 位（全电 20 位，留余量）。
///
/// 下界 8 是老式发票号码的长度，上界 30 覆盖全电发票号码并留余量。
/// 此前 `\d+` 的无约束版本会把紧随其后的开票日期年份一并吃进来。
pub const INVOICE_NO: &str = r"\d{8,30}";

/// 完全无标签时的兜底词法：全电发票号码固定 20 位，放宽到 18~22。
pub const INVOICE_NO_BARE: &str = r"\d{18,22}";

fn after_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // 多标签择一；冒号**可省略**——票面上确实存在 `发票号码12345678` 这种无冒号写法，
        // 且值模式本身（`\d{8,30}`）已足够specific，不会因省略冒号而误命中。
        let alternation = label_util::INVOICE_NO_LABELS
            .iter()
            .map(|l| label_util::whitespace_tolerant(l))
            .collect::<Vec<_>>()
            .join("|");
        Regex::new(&format!(r"(?:{alternation})\s*[：:]?\s*({INVOICE_NO})")).unwrap()
    })
}

fn before_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&label_util::pattern_before("发票号码", INVOICE_NO)).unwrap())
}

fn bare_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(INVOICE_NO_BARE).unwrap())
}

/// 标签之后的发票号码（`发票号码：12345678` / `发 票 号 码:12345678` / `No:1234567`）。
pub fn after_label(text: &str) -> Option<String> {
    after_re().captures(text).map(|c| c[1].to_string())
}

/// 标签之前的发票号码——PDF 文字提取时列顺序可能颠倒
/// （`...26512000001728418261发票号码：...`）。
pub fn before_label(text: &str) -> Option<String> {
    before_re().captures(text).map(|c| c[1].to_string())
}

/// 无标签兜底：全文**首个** 18~22 位数字串。
///
/// 这是最后手段——没有标签约束时，长数字串可能是税号或银行账号，
/// 故只在 `after_label` / `before_label` 都失败时才允许使用。
pub fn bare(text: &str) -> Option<String> {
    bare_re().find(text).map(|m| m.as_str().to_string())
}

/// 发票号码的完整取值顺序：标签后 → 标签前 → 无标签兜底。
///
/// 顺序即优先级，与历史上的调用顺序一致；**不包含**调用点各自的额外策略
/// （例如 pipeline 只用前两步、不要兜底），故调用点仍可自由组合上面三个函数。
pub fn extract(text: &str) -> Option<String> {
    after_label(text)
        .or_else(|| before_label(text))
        .or_else(|| bare(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_after_label_plain() {
        assert_eq!(
            after_label("发票号码：26517000000688228228"),
            Some("26517000000688228228".to_string())
        );
        assert_eq!(
            after_label("发票号码:12345678"),
            Some("12345678".to_string())
        );
    }

    #[test]
    fn test_after_label_with_spaces_between_cjk() {
        // pdfplumber 在 CJK 字间插空格——过去这是第二份正则分支
        assert_eq!(
            after_label("发 票 号 码:32092584"),
            Some("32092584".to_string())
        );
    }

    #[test]
    fn test_after_label_colon_optional() {
        assert_eq!(after_label("发票号码12345678"), Some("12345678".to_string()));
    }

    #[test]
    fn test_after_label_does_not_swallow_following_date() {
        // 无约束的 `\d+` 会把尾部数字一起吃掉；`\d{8,30}` 不会越过开票日期
        assert_eq!(
            after_label("发票号码：26517000000688228228开票日期：2026年10月09日"),
            Some("26517000000688228228".to_string())
        );
    }

    #[test]
    fn test_before_label_reversed_column_order() {
        assert_eq!(
            before_label("26512000001728418261发票号码："),
            Some("26512000001728418261".to_string())
        );
        // 空格版
        assert_eq!(
            before_label("26512000001728418261发 票 号 码"),
            Some("26512000001728418261".to_string())
        );
    }

    #[test]
    fn test_bare_fallback_and_its_bound() {
        assert_eq!(
            bare("无标签 26517000000688228228 文本"),
            Some("26517000000688228228".to_string())
        );
        // 8 位老式号码不足以在无标签时认定，必须走标签路径
        assert_eq!(bare("无标签 12345678 文本"), None);
    }

    #[test]
    fn test_extract_priority() {
        assert_eq!(
            extract("发票号码：12345678"),
            Some("12345678".to_string())
        );
        assert_eq!(extract("无关文本"), None);
    }
}
