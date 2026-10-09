//! Layer 1 定位原语：标签作用域。
//!
//! 这一层只回答「**这段文本属于哪个字段**」，不解析值。
//! 值解析见 [`crate::parser::datetime_util`]（Layer 2）。
//!
//! 存在理由：过去「排除表头开票日期」这类**作用域**判断被写成了日期格式正则
//! （靠回溯若干字符去模拟已经丢失的版面信息），既让格式表越写越怪，也让
//! 「哪个日期才是出行日期」这件事不可复用。作用域判断应该有自己的归属。

use regex::Regex;
use std::sync::OnceLock;

/// 开票/填开日期类标签——这些标签后面跟的是**开具日期**，不是票面出行日期。
pub const ISSUE_DATE_LABELS: &[&str] =
    &["开票日期", "填开日期", "开具日期", "开票时间", "制票日期"];

/// 发票号码标签。`No` 是部分票面的英文标签。
///
/// 同一个字段此前在 4 处各自写了标签模式（含/不含空格两种写法各一份），
/// 且数字长度约束互不一致（`\d+` / `\d{8,20}` / `\d{8,30}` / `\d{18,22}`）；
/// 现统一由本常量和 [`crate::parser::id_util`] 提供。
pub const INVOICE_NO_LABELS: &[&str] = &["发票号码", "No"];

/// 商品/项目名称标签。票面表头有三种写法，此前散落在区域切分与取值两处各写一遍。
pub const ITEM_NAME_LABELS: &[&str] = &["项目名称", "货物或应税劳务", "商品名称"];

/// **区域切分**用的商品明细表头标签——是 [`ITEM_NAME_LABELS`] 的**真子集**。
///
/// 少一个「商品名称」是有意的：切分只负责把文本划归区域，认「商品名称」会把
/// 部分票面表头区误判成商品明细区，而「商品名称」在取值时仍会被认。
/// 这里保留原有两个标签，只把这份「子集关系」写明，避免以后有人以为是漏写。
pub const ITEM_REGION_LABELS: &[&str] = &["项目名称", "货物或应税劳务"];

/// 销售方标签（含旧式票面的同义写法）。
pub const SELLER_LABELS: &[&str] = &["销售方", "收款单位", "开票方"];

/// 「名称」标签——买方/卖方公司名的通用标签。
///
/// 票面上它经常被 pdfplumber 拆成 `名 称`（CJK 字间插空格）。此前 6 处取值
/// 各写了一份 `名称[：:]`，其中只有一处顺手做了容空格，另外 5 处遇到 `名 称：`
/// 就直接失配。容空格不是第二种格式，是标签匹配本身要处理的事，故统一用
/// [`whitespace_tolerant`] 编译。
pub const NAME_LABELS: &[&str] = &["名称"];

/// 编译好的「名称」标签模式（已容 CJK 字间空格），供各调用点拼装自己的值窗口。
/// 与 [`NAME_LABELS`] **同源**——不在这里另写一份 `名\s*称` 字面量。
pub fn name_pattern() -> &'static str {
    static PAT: OnceLock<String> = OnceLock::new();
    PAT.get_or_init(|| {
        NAME_LABELS
            .iter()
            .map(|l| whitespace_tolerant(l))
            .collect::<Vec<_>>()
            .join("|")
    })
}

/// 税收分类编码简称的分隔约定：`*餐饮服务*餐费`、`*保险服务*国内机票`。
///
/// 三处实现里有两处（本处与 `cell_extractor`）完全同形，另一处
/// （`invoice_pipeline::extract_item_detail`）要的是「`*编码*` **之后**」的文本，
/// 遍历方式不同（它按 `find` 走、并显式处理 `**` 规格分隔符），故只共用本定义的前半段。
const STARRED_NAME: &str = r"\*(.+?)\*";

fn starred_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(STARRED_NAME).unwrap())
}

/// 提取 `*税收编码简称*` 里的简称。
///
/// 注意 `.` 默认不匹配换行——这是原实现的语义（`**` 规格分隔符出现时
/// 会取到 `*规格 ` 这种退化结果，属既有行为，不在本次收口范围内改）。
pub fn starred_name(text: &str) -> Option<&str> {
    starred_re()
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
}

/// 标签选择组：`(?:项目名称|货物或应税劳务|商品名称)`。
/// 只统一**标签集合**；值窗口（取到空白还是取 128 字节）是各调用点的定位策略，不在此处定。
pub fn label_alternation(labels: &[&str]) -> String {
    labels
        .iter()
        .map(|l| regex::escape(l))
        .collect::<Vec<_>>()
        .join("|")
}

/// 把标签编译成「**字符之间允许夹任意空白**」的模式。
///
/// pdfplumber 常在 CJK 字之间插空格（`发 票 号 码:32092584`），
/// 过去这件事被写成第二份带 `\s*` 的正则分支；它其实不是一种新格式，
/// 而是同一个标签在脏文本里的样子，属于标签匹配本身要处理的事。
pub fn whitespace_tolerant(label: &str) -> String {
    label
        .chars()
        .map(|c| regex::escape(&c.to_string()))
        .collect::<Vec<_>>()
        .join(r"\s*")
}

/// 「值 + 标签」模式（值在标签**之前**）——PDF 列顺序颠倒时号码出现在标签左侧。
/// 标签在前的情形由调用方按 [`whitespace_tolerant`] 自行拼装（见
/// [`crate::parser::id_util::after_label`]），因为它要处理多个标签的择一。
pub fn pattern_before(label: &str, value: &str) -> String {
    format!(r"({})\s*{}", value, whitespace_tolerant(label))
}

/// `value_after_label` 返回的窗口长度（字节）——足够覆盖日期/号码/公司名。
const VALUE_WINDOW: usize = 128;

/// 「紧邻」判定的回看窗口（字节）。**必须只够覆盖标签本身**：
/// 窗口放大会把「开票日期：2025年12月10日」里的标签也算进下一个候选日期的前文，
/// 从而把真正的出行日期一并误杀。12 字符足够覆盖
/// `开票日期：` / `填开日期: ` / 被换行拆散的 `开票日\n期：`。
const LABEL_LOOKBACK: usize = 12;

/// 判断 `head`（某次正则命中**之前**的文本）是否紧跟在开票日期标签之后。
///
/// 比对前去掉空白，以兼容 `开票日\n期：2026年10月09日` 这类被拆散/换行的标签。
pub fn is_after_issue_date_label(head: &str) -> bool {
    let tail: String = head
        .chars()
        .rev()
        .take(LABEL_LOOKBACK)
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();
    let compact: String = tail.chars().filter(|c| !c.is_whitespace()).collect();
    ISSUE_DATE_LABELS.iter().any(|l| compact.contains(l))
}

/// 取文本中**最靠前**的某个标签之后的文本窗口，供 Layer 2 在该窗口内解析值。
/// 返回的切片从标签结束处开始，并跳过紧跟的分隔符（`:`/`：`/空白）。
/// 找不到任何标签时返回 `None`。
pub fn value_after_label<'a>(text: &'a str, labels: &[&str]) -> Option<&'a str> {
    let pos = labels
        .iter()
        .filter_map(|l| text.find(l).map(|p| p + l.len()))
        .min()?;
    Some(safe_window(skip_separator(&text[pos..]), VALUE_WINDOW))
}

/// 取文本中**最靠后**的某个标签之后的文本窗口。
/// 用于「买方在前、卖方在后」这类同标签多次出现、需要取末次的场景。
pub fn last_value_after_label<'a>(text: &'a str, labels: &[&str]) -> Option<&'a str> {
    let pos = labels
        .iter()
        .filter_map(|l| text.rfind(l).map(|p| p + l.len()))
        .max()?;
    Some(safe_window(skip_separator(&text[pos..]), VALUE_WINDOW))
}

/// 跳过标签后的分隔符（中英文冒号与空白）
fn skip_separator(s: &str) -> &str {
    s.trim_start_matches(|c: char| c == ':' || c == '：' || c.is_whitespace())
}

/// 按字符边界安全截取前 `n` 字节
fn safe_window(s: &str, n: usize) -> &str {
    let mut end = s.len().min(n);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_after_issue_date_label() {
        assert!(is_after_issue_date_label("发票号码：123开票日期："));
        assert!(is_after_issue_date_label("填开日期: "));
        // 标签被换行拆散（OCR/排版）
        assert!(is_after_issue_date_label("开票日\n期："));
        assert!(!is_after_issue_date_label("备注 长沙-成都 "));
    }

    #[test]
    fn test_lookback_does_not_leak_past_the_issue_date() {
        // 回看窗口只能覆盖标签本身。若窗口过大，「开票日期：2025年12月10日」之后
        // 真正的出行日期也会被判定为「在开票日期标签之后」而被误杀
        // （火车票 test_extract_ticket_travel_time 实测踩过）。
        assert!(
            !is_after_issue_date_label("开票日期：2025年12月10日\n"),
            "出行日期的前文不应被判为开具日期标签"
        );
        assert!(!is_after_issue_date_label("开票日期：2025年12月10日\n2025年11月14日 "));
    }

    #[test]
    fn test_value_after_label() {
        let text = "发票号码：26517000000688228228开票日期：2026年10月09日购销";
        assert_eq!(
            value_after_label(text, ISSUE_DATE_LABELS),
            Some("2026年10月09日购销")
        );
        assert_eq!(value_after_label("无标签文本", ISSUE_DATE_LABELS), None);
    }

    #[test]
    fn test_last_value_after_label() {
        let text = "名称：买方公司 名称：卖方公司";
        assert_eq!(
            last_value_after_label(text, &["名称："]),
            Some("卖方公司")
        );
    }

    #[test]
    fn test_whitespace_tolerant() {
        assert_eq!(whitespace_tolerant("名称"), r"名\s*称");
        assert_eq!(whitespace_tolerant("发票号码"), r"发\s*票\s*号\s*码");
        // 正则元字符必须被转义，否则标签会变成一个通配模式
        assert_eq!(whitespace_tolerant("a+b"), r"a\s*\+\s*b");
    }

    #[test]
    fn test_label_alternation() {
        assert_eq!(
            label_alternation(SELLER_LABELS),
            "销售方|收款单位|开票方"
        );
    }

    #[test]
    fn test_name_pattern_is_space_tolerant_at_every_call_site_shape() {
        // 本次把 6 处 `名称[：:]` 统一为 name_pattern()，其中 5 处此前**不**容空格。
        // 这个测试锁住「放宽是真实可达的」，避免以后有人把它改回字面量。
        assert!(Regex::new(name_pattern()).unwrap().is_match("名 称: 长沙市"));
        assert!(Regex::new(name_pattern()).unwrap().is_match("名称：成都"));
        // 各调用点的值窗口形态都要能配合这个标签使用
        let re = Regex::new(&format!(r"{}[：:]\s*(\S.+)", name_pattern())).unwrap();
        assert_eq!(
            &re.captures("名 称: 长沙市轨道交通运营有限公司").unwrap()[1],
            "长沙市轨道交通运营有限公司"
        );
    }
}
