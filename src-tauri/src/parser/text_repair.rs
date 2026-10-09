//! Layer 1.5：OCR 文本修复。
//!
//! 这一层**只改写文本**，不做日期语义——修好之后的干净文本才交给
//! [`crate::parser::datetime_util`]（Layer 2）解析。
//!
//! 分层约定（见实施计划）：
//! - 格式知识只允许存在于 Layer 2，不得出现在这里；
//! - 「取哪个日期」属于 Layer 1 作用域判断，见 [`crate::parser::label_util`]。
//!
//! 历史背景：火车票的两条「日期格式」（原 `format 2c/2d`）实际上是 OCR 损坏的修复，
//! 却以格式的身份混在 `extract_ticket_travel_date` 的格式表里，导致该函数越改越长、
//! 还带着 `category == Train` 的域名判断。这里把它们还原成修复。

use regex::Regex;

/// 去除 数字 与 年/月/日/号 之间、以及 年/月/日/号 与 数字 之间的空白（可含换行，OCR 分行）；
/// 只紧贴日期字符，不影响 "共 3 天"、"押金 500 元" 等其他空格
pub fn squeeze_date_spaces(s: &str) -> String {
    let digit_then_unit = Regex::new(r"(\d)\s+([年月日号])").unwrap();
    let s = digit_then_unit.replace_all(s, "${1}${2}");
    let unit_then_digit = Regex::new(r"([年月日号])\s+(\d)").unwrap();
    unit_then_digit.replace_all(&s, "${1}${2}").into_owned()
}

/// 合并换行拆分的时间：将 "MM-DD HH:\n  MM" 合并为 "MM-DD HH:MM"
/// 解决滴滴行程单中时间列单元格内换行导致分钟丢失的问题
pub fn merge_split_times(text: &str) -> String {
    // 模式1：word-level atomized text — "06-07\n20:\n17" → "06-07 20:17"
    let re_word = Regex::new(r"(?m)^(\d{2}-\d{2})\s*\n\s*(\d{1,2}[:：])\s*\n\s*(\d{1,2})\b").unwrap();
    let merged = re_word.replace_all(text, "$1 $2$3").to_string();

    // 模式2：主行 "06-07 20:" 续行 "17 周日" → 合并为 "06-07 20:17 周日"
    let re = Regex::new(r"(?m)(\d{2}-\d{2}\s+\d{1,2}:)\s*\n\s*(\d{1,2})(\s|$)").unwrap();
    re.replace_all(&merged, "$1$2$3").to_string()
}

/// 修复火车票 OCR 造成的日期损坏，使修复后的文本能被 Layer 2 直接解析：
///
/// ① **日位噪声**：`2025年11月223日` → `2025年11月23日`
///    （OCR 把日数字读多了，取末两位——与原 `format 2d` 的取法一致）
/// ② **日后的无冒号时刻片段**：`2025年11月15日22开08车09C号` → `2025年11月15日08车09C号`
///    （OCR 吃掉了冒号与分钟，时刻不可靠 → 只保留日期；
///      带冒号的 `2025年11月14日 15:22开` **原样保留**，时刻仍可解析）
///
/// 修复后交给 [`crate::parser::datetime_util::parse_date_time`] 即可，无需再写日期格式。
pub fn repair_train_datetime(text: &str) -> String {
    // ① 日位噪声：只在「YYYY年M月」之后、紧贴 日/号 的 3 位以上数字上动手
    let re_day_noise =
        Regex::new(r"(\d{4}\s*年\s*\d{1,2}\s*月\s*)(\d{3,})\s*([日号])").unwrap();
    let s = re_day_noise
        .replace_all(text, |c: &regex::Captures| {
            let digits = &c[2];
            let tail = &digits[digits.len() - 2..];
            format!("{}{}{}", &c[1], tail, &c[3])
        })
        .to_string();

    // ② 日后的无冒号时刻片段（有冒号的 15:22开 不会被匹配，因为 \d{1,4} 后要求直接跟「开」）
    let re_time_noise = Regex::new(r"([日号])\s*\d{1,4}\s*开").unwrap();
    re_time_noise.replace_all(&s, "$1").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_squeeze_date_spaces() {
        assert_eq!(squeeze_date_spaces("2026 年 8 月 28 日"), "2026年8月28日");
        // 不影响非日期空格
        assert_eq!(squeeze_date_spaces("共 3 天"), "共 3 天");
    }

    #[test]
    fn test_merge_split_times() {
        assert_eq!(merge_split_times("06-07\n20:\n17"), "06-07 20:17");
        assert_eq!(merge_split_times("06-07 20:\n17 周日"), "06-07 20:17 周日");
    }

    #[test]
    fn test_repair_train_datetime_day_noise() {
        assert_eq!(
            repair_train_datetime("2025年11月223日 开"),
            "2025年11月23日 开"
        );
    }

    #[test]
    fn test_repair_train_datetime_strips_colonless_time() {
        // 冒号被吞 → 时刻不可靠，只留日期
        assert_eq!(
            repair_train_datetime("2025年11月15日22开08车09C号"),
            "2025年11月15日08车09C号"
        );
    }

    #[test]
    fn test_repair_train_datetime_keeps_colon_time() {
        // 带冒号的时刻必须原样保留
        assert_eq!(
            repair_train_datetime("2025年11月14日 15:22开"),
            "2025年11月14日 15:22开"
        );
    }
}
