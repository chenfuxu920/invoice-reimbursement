//! Layer 2：金额取值。
//!
//! 与 [`crate::parser::datetime_util`] 同层同职责——把「**值的语法**」收口到一处，
//! 让调用方只关心「**从哪段文本取、取哪一个**」。
//!
//! 分层约定：
//! - **语法**（一个金额长什么样）只在本模块定义，见 [`MONEY`]；
//! - **选择策略**（取第一个还是取最大、是否跳过税额行、是否限制在坐标带内）
//!   属于定位/上下文判断，**留在各调用点**，不在这里合并——
//!   `cell_extractor` 取第一个与 `layout_extractor` 取最大是两种不同的语义，
//!   合并会改变取数结果。

use regex::Regex;
use std::sync::OnceLock;

/// 规范金额词法：首位必须是数字，允许千分位逗号，强制两位小数。
///
/// 用 `\d[\d,]*` 而非 `[\d,]+`：后者会匹配以逗号开头的片段（`,123.45`），
/// 且与 `cell_extractor` 既有行为不一致。
pub const MONEY: &str = r"\d[\d,]*\.\d{2}";

/// 金额上界：超过即认为命中的是税号/发票号等长数字串
pub const MAX_VALID_AMOUNT: f64 = 1_000_000.0;

fn money_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(MONEY).unwrap())
}

/// 解析单个金额 token：去千分位逗号、容忍 `¥`/`￥` 前缀与空白
pub fn parse_money(tok: &str) -> Option<f64> {
    let cleaned: String = tok
        .trim()
        .trim_start_matches(['¥', '￥'])
        .trim()
        .chars()
        .filter(|c| *c != ',')
        .collect();
    cleaned.parse::<f64>().ok()
}

/// 按出现顺序列出文本中所有金额（含非法/越界值由调用方过滤，见下）
pub fn money_tokens(text: &str) -> Vec<f64> {
    money_re()
        .find_iter(text)
        .filter_map(|m| parse_money(m.as_str()))
        .collect()
}

/// 取**第一个**合法金额：单元格已按列定位到金额时，第一个即为答案。
pub fn first_money(text: &str, upper_bound: f64) -> Option<f64> {
    money_tokens(text)
        .into_iter()
        .find(|v| *v > 0.0 && *v < upper_bound)
}

/// 取**最大**合法金额：价税合计 = 含税总额，恒 ≥ 不含税金额，故取最大。
pub fn max_money(text: &str, upper_bound: f64) -> Option<f64> {
    money_tokens(text)
        .into_iter()
        .filter(|v| *v > 0.0 && *v < upper_bound)
        .fold(None, |acc: Option<f64>, v| {
            Some(acc.map_or(v, |a| a.max(v)))
        })
}

/// 取**最大**合法金额，但要求词边界 \(\b\)。
///
/// 用于「区域内裸小数」清扫：单价常带 3 位以上小数（`568.819`、`11788.990825688073`），
/// 没有右边界时会被截成两位小数错当成金额。**不可**用无边界版本替代。
pub fn max_money_bounded(text: &str, upper_bound: f64) -> Option<f64> {
    money_re_bounded()
        .find_iter(text)
        .filter_map(|m| parse_money(m.as_str()))
        .filter(|v| *v > 0.0 && *v < upper_bound)
        .fold(None, |acc: Option<f64>, v| {
            Some(acc.map_or(v, |a| a.max(v)))
        })
}

fn money_re_bounded() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!(r"\b{MONEY}\b")).unwrap())
}

/// 「合计 XXX.XX 元」——滴滴/天府通行程单印制的合计金额。
/// 此形态在发票与行程单两侧逐字节相同，故合并为一处。
pub fn total_with_yuan(text: &str) -> Option<f64> {
    let re = total_with_yuan_re();
    re.captures(text).and_then(|c| parse_money(&c[1]))
}

fn total_with_yuan_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!(r"合计\s*({MONEY})\s*元")).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_money() {
        assert_eq!(parse_money("1,234.56"), Some(1234.56));
        assert_eq!(parse_money("¥1234.56"), Some(1234.56));
        assert_eq!(parse_money("￥ 12.30"), Some(12.30));
        assert_eq!(parse_money("abc"), None);
    }

    #[test]
    fn test_money_is_not_greedy_about_leading_comma() {
        // `[\d,]+` 会把 ",123.45" 也吃进来；规范化后必须以数字开头
        assert_eq!(money_tokens(",123.45"), vec![123.45]);
        assert_eq!(money_tokens("税号91440000100017600N 12.30"), vec![12.30]);
    }

    #[test]
    fn test_first_and_max_policy_differ() {
        let text = "税率9% 51.19 合计 ¥683.03 价税合计 ¥740.00";
        assert_eq!(first_money(text, MAX_VALID_AMOUNT), Some(51.19));
        assert_eq!(max_money(text, MAX_VALID_AMOUNT), Some(740.00));
    }

    #[test]
    fn test_bounds_exclude_tax_ids() {
        // 长数字串不会带两位小数；带两位小数的超大值应被上界挡住
        assert_eq!(max_money("1234567.89", MAX_VALID_AMOUNT), None);
    }

    #[test]
    fn test_bounded_variant_rejects_long_decimals() {
        // 单价常带 3 位以上小数：无边界版本会把它截成两位小数当金额，有边界版本不会
        let text = "单价 568.819 金额 568.81";
        assert_eq!(max_money(text, MAX_VALID_AMOUNT), Some(568.81));
        assert_eq!(max_money_bounded(text, MAX_VALID_AMOUNT), Some(568.81));
        // 只有长小数时：无边界版本会误取 568.81，有边界版本应为空
        assert_eq!(max_money_bounded("11788.990825688073", MAX_VALID_AMOUNT), None);
        assert_eq!(max_money("11788.990825688073", MAX_VALID_AMOUNT), Some(11788.99));
    }

    #[test]
    fn test_total_with_yuan() {
        assert_eq!(total_with_yuan("共2笔行程， 合计257.50元"), Some(257.50));
        assert_eq!(total_with_yuan("合计 13.00 元"), Some(13.00));
        assert_eq!(total_with_yuan("无合计"), None);
    }
}
