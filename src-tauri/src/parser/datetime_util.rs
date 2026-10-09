use chrono::Datelike;
use chrono::NaiveDate;
use chrono::NaiveDateTime;
use chrono::NaiveTime;
use regex::Regex;
use std::sync::OnceLock;

/// 有序 datetime 格式（越靠前越具体，命中即返回）。每种格式的捕获组结构见 formatter。
#[derive(Clone, Copy)]
enum Kind {
    FullSec,         // YYYY-MM-DD HH:MM:SS
    Full,            // YYYY-MM-DD HH:MM（日期时间可粘连）
    Date,            // YYYY[-/年]MM[-/月]DD
    Short,           // MM-DD HH:MM（组件间容忍 \s*，含冒号后换行）
    ShortMergedMin,  // MM-DD HH MM（无冒号，空格分隔分钟）
    ShortIncomplete, // MM-DD HH:??（分钟缺失哨兵）
    ShortDate,       // MM-DD
}

struct Pat {
    re: &'static str,
    kind: Kind,
}

static PATTERNS: &[Pat] = &[
    Pat {
        re: r"(\d{4})[-/年](\d{1,2})[-/月](\d{1,2})[\s日]*(\d{1,2}):(\d{2}):(\d{2})",
        kind: Kind::FullSec,
    },
    Pat {
        re: r"(\d{4})[-/年](\d{1,2})[-/月](\d{1,2})[\s日]*(\d{1,2}):(\d{2})",
        kind: Kind::Full,
    },
    Pat {
        re: r"(\d{4})[-/年](\d{1,2})[-/月](\d{1,2})",
        kind: Kind::Date,
    },
    Pat {
        re: r"(\d{2})-(\d{2})[\s]*(\d{1,2})[:：][\s]*(\d{2})",
        kind: Kind::Short,
    },
    Pat {
        re: r"(\d{2})-(\d{2})(\d{1,2})[\s]+(\d{2})",
        kind: Kind::ShortMergedMin,
    },
    Pat {
        re: r"(\d{2})-(\d{2})(\d{1,2})",
        kind: Kind::ShortIncomplete,
    },
    Pat {
        re: r"(\d{2})-(\d{2})[\s]*(\d{1,2})[:：]",
        kind: Kind::ShortIncomplete,
    },
    Pat {
        re: r"(\d{2})-(\d{2})",
        kind: Kind::ShortDate,
    },
];

fn compiled() -> &'static Vec<(Regex, Kind)> {
    static RE: OnceLock<Vec<(Regex, Kind)>> = OnceLock::new();
    RE.get_or_init(|| {
        PATTERNS
            .iter()
            .map(|p| (Regex::new(p.re).unwrap(), p.kind))
            .collect()
    })
}

fn pad2(s: &str) -> String {
    s.parse::<u32>()
        .map_or_else(|_| s.to_string(), |n| format!("{n:02}"))
}

/// Layer 1：从噪杂文本提取规范化 datetime 字符串。
/// 周几、换行、序号等噪声天然被正则忽略（只捕获数字部分），无需先剥周几。
/// 输出形态：`YYYY-MM-DD HH:MM:SS` / `YYYY-MM-DD HH:MM` / `YYYY-MM-DD` /
///          `MM-DD HH:MM` / `MM-DD HH:??` / `MM-DD`
pub fn extract_datetime(text: &str) -> Option<String> {
    for (re, kind) in compiled() {
        if let Some(c) = re.captures(text) {
            return Some(match kind {
                Kind::FullSec => format!(
                    "{}-{}-{} {}:{}:{}",
                    &c[1],
                    pad2(&c[2]),
                    pad2(&c[3]),
                    pad2(&c[4]),
                    &c[5],
                    &c[6]
                ),
                Kind::Full => format!(
                    "{}-{}-{} {}:{}",
                    &c[1],
                    pad2(&c[2]),
                    pad2(&c[3]),
                    pad2(&c[4]),
                    &c[5]
                ),
                Kind::Date => format!("{}-{}-{}", &c[1], pad2(&c[2]), pad2(&c[3])),
                Kind::Short => format!("{}-{} {}:{}", &c[1], &c[2], pad2(&c[3]), &c[4]),
                Kind::ShortMergedMin => {
                    format!("{}-{} {}:{}", &c[1], &c[2], pad2(&c[3]), pad2(&c[4]))
                }
                Kind::ShortIncomplete => format!("{}-{} {}:??", &c[1], &c[2], pad2(&c[3])),
                Kind::ShortDate => format!("{}-{}", &c[1], &c[2]),
            });
        }
    }
    None
}

/// Layer 2：把规范化 datetime 字符串解析为 NaiveDateTime。
/// 支持：完整/斜杠/粘连格式、无年份 MM-DD（按当年/去年）、尾部冒号、`:??` 视为 None。
pub fn parse_datetime(s: &str) -> Option<NaiveDateTime> {
    let cleaned = s.trim().trim_end_matches(':').trim().to_string();
    if cleaned.contains("??") {
        return None;
    }
    const FORMATS: &[&str] = &[
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d",
        "%Y/%m/%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d",
        "%Y-%m-%d%H:%M",
        "%Y-%m-%d%H:%M:%S",
    ];
    for fmt in FORMATS {
        if let Ok(dt) = NaiveDateTime::parse_from_str(&cleaned, fmt) {
            return Some(dt);
        }
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&cleaned, fmt) {
            return d.and_hms_opt(0, 0, 0);
        }
    }
    // 无年份 MM-DD：按当年/去年解析
    if cleaned.len() >= 5
        && cleaned.as_bytes().get(2) == Some(&b'-')
        && cleaned[..2].chars().all(|c| c.is_ascii_digit())
        && cleaned[3..5].chars().all(|c| c.is_ascii_digit())
    {
        let current_year = chrono::Local::now().year();
        for year in [current_year, current_year - 1] {
            let with_year = format!("{}-{}", year, cleaned);
            for fmt in FORMATS {
                if let Ok(dt) = NaiveDateTime::parse_from_str(&with_year, fmt) {
                    return Some(dt);
                }
                if let Ok(d) = chrono::NaiveDate::parse_from_str(&with_year, fmt) {
                    return d.and_hms_opt(0, 0, 0);
                }
            }
        }
    }
    None
}

/// Layer 2b：从 datetime 字符串提取 YYYY-MM-DD 日期部分。
/// 支持：完整字符串、无年份 MM-DD（补当年）、Excel 序列号。
pub fn extract_date(s: &str) -> Option<String> {
    if s.len() >= 10 && s.as_bytes()[4] == b'-' {
        return Some(s[..10].to_string());
    }
    if s.len() >= 5 && s.as_bytes()[2] == b'-' {
        let mmdd = &s[..5];
        if mmdd.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
            let year = chrono::Local::now().year();
            return Some(format!("{}-{}", year, mmdd));
        }
    }
    if let Ok(serial) = s.parse::<f64>() {
        if serial > 40000.0 && serial < 55000.0 {
            let days_since_epoch = serial as i64 - 25569;
            let timestamp = days_since_epoch * 86400;
            if let Some(dt) =
                chrono::DateTime::from_timestamp(timestamp, 0).map(|dt| dt.naive_utc())
            {
                return Some(dt.format("%Y-%m-%d").to_string());
            }
        }
    }
    None
}

// ═══════════════════════════════════════════════════════════════
// Layer 2 扩展：带年份锚定的日期命中
//
// 上文的 extract_datetime / parse_datetime / extract_date **行为一字不变**
// ——它们仍只使用 PATTERNS 表。扩展格式与锚定只在下面这组新 API 中生效，
// 因此 matching / 行程单 / 通行费等既有调用方不受影响。
//
// 用途：单元格文本（备注栏、时间列）已经由 Layer 1 定位好，
// 直接交给这一层解析即可，不需要在调用方再写一套日期格式正则。
// ═══════════════════════════════════════════════════════════════

/// 年份锚定策略：日期缺年份时如何补年
#[derive(Clone, Copy, Debug)]
pub enum YearAnchor {
    /// 现状语义：系统当前年（闰日放不下时退到去年），与 `parse_datetime` 一致
    CurrentOrPrev,
    /// 以基准日期为锚：在基准前后一年内取距基准最近的候选。
    /// 发票域典型用法是 `Base(开票日期)`——票面出行日期通常就在开票日附近，
    /// 用系统当前年会算错历史发票的年份。
    Base(NaiveDate),
}

impl YearAnchor {
    fn resolve(&self, month: u32, day: u32) -> Option<NaiveDate> {
        match self {
            YearAnchor::CurrentOrPrev => {
                let y = chrono::Local::now().year();
                NaiveDate::from_ymd_opt(y, month, day)
                    .or_else(|| NaiveDate::from_ymd_opt(y - 1, month, day))
            }
            YearAnchor::Base(base) => [base.year() - 1, base.year(), base.year() + 1]
                .into_iter()
                .filter_map(|y| NaiveDate::from_ymd_opt(y, month, day))
                .min_by_key(|d| (*d - *base).num_days().abs()),
        }
    }
}

/// 一次日期命中：值 + 原文位置。
/// `start`/`end` 供 Layer 1 做作用域筛选（例如排除「开票日期：」后面的那个日期）。
#[derive(Clone, Debug, PartialEq)]
pub struct DateTimeHit {
    pub date: NaiveDate,
    pub time: Option<NaiveTime>,
    /// 命中在原文中的字节区间
    pub start: usize,
    pub end: usize,
    /// 命中的原文片段
    pub matched: String,
}

/// 发票/行程单域可接受的年份区间（与既有 `extract_ticket_travel_date` 的守卫一致）
const MIN_YEAR: i32 = 2020;
const MAX_YEAR: i32 = 2100;

/// 扩展模式表用到的种类：原表 8 条 + 新增 3 条
#[derive(Clone, Copy)]
enum ExtKind {
    Base(Kind),
    /// `YYYY.M.D` / `YYYY-M-D` / `YYYY/M/D` / `YYYY年M月D日`（「号」等价「日」）
    DateAny,
    /// `YY年M月D日`（两位年 → 2000 + YY）
    DateShortYear,
    /// `M月D日` / `M月D号`（无年份，按 anchor 补）
    MonthDayCn,
}

static EXTRA_PATTERNS: &[(&str, ExtKind)] = &[
    (
        r"(\d{4})[年\-./](\d{1,2})[月\-./](\d{1,2})\s*[日号]?",
        ExtKind::DateAny,
    ),
    (
        r"(\d{2})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*[日号]?",
        ExtKind::DateShortYear,
    ),
    // 必须有「日/号」后缀：无单位的中文数字对（如"1月"）不足以判定为日期
    (r"(\d{1,2})\s*月\s*(\d{1,2})\s*[日号]", ExtKind::MonthDayCn),
];

/// 原 8 条 + 新增 3 条（新 API 用；extract_datetime 不用）
fn compiled_ext() -> &'static Vec<(Regex, ExtKind)> {
    static RE: OnceLock<Vec<(Regex, ExtKind)>> = OnceLock::new();
    RE.get_or_init(|| {
        PATTERNS
            .iter()
            .map(|p| (Regex::new(p.re).unwrap(), ExtKind::Base(p.kind)))
            .chain(
                EXTRA_PATTERNS
                    .iter()
                    .map(|(re, k)| (Regex::new(re).unwrap(), *k)),
            )
            .collect()
    })
}

/// 只用原 8 条（保证 `starts_with_datetime` / `has_datetime_with_time` /
/// `extract_month_day` 的语义与今天的 `extract_datetime` 完全一致）
fn compiled_base_ext() -> &'static Vec<(Regex, ExtKind)> {
    static RE: OnceLock<Vec<(Regex, ExtKind)>> = OnceLock::new();
    RE.get_or_init(|| {
        PATTERNS
            .iter()
            .map(|p| (Regex::new(p.re).unwrap(), ExtKind::Base(p.kind)))
            .collect()
    })
}

fn year_ok(y: i32) -> bool {
    (MIN_YEAR..=MAX_YEAR).contains(&y)
}

/// 把一次正则命中转成 (日期, 可选时刻, 原文片段)；无效/越界返回 None
fn hit_from_caps(
    kind: ExtKind,
    caps: &regex::Captures<'_>,
    anchor: YearAnchor,
) -> Option<(NaiveDate, Option<NaiveTime>, String)> {
    let s = |i: usize| caps.get(i).map(|m| m.as_str()).unwrap_or("");
    let g = |i: usize| s(i).parse::<i32>().ok();
    let u = |i: usize| s(i).parse::<u32>().ok();
    let whole = caps.get(0)?.as_str().to_string();

    let (date, time) = match kind {
        ExtKind::Base(Kind::FullSec) => {
            let d = NaiveDate::from_ymd_opt(g(1)?, u(2)?, u(3)?)?;
            (d, NaiveTime::from_hms_opt(u(4)?, u(5)?, u(6)?))
        }
        ExtKind::Base(Kind::Full) => {
            let d = NaiveDate::from_ymd_opt(g(1)?, u(2)?, u(3)?)?;
            (d, NaiveTime::from_hms_opt(u(4)?, u(5)?, 0))
        }
        ExtKind::Base(Kind::Date) | ExtKind::DateAny => {
            (NaiveDate::from_ymd_opt(g(1)?, u(2)?, u(3)?)?, None)
        }
        ExtKind::DateShortYear => (NaiveDate::from_ymd_opt(2000 + g(1)?, u(2)?, u(3)?)?, None),
        ExtKind::MonthDayCn => (anchor.resolve(u(1)?, u(2)?)?, None),
        // 无年份的短格式：日期按 anchor 补年
        ExtKind::Base(Kind::Short) => (
            anchor.resolve(u(1)?, u(2)?)?,
            NaiveTime::from_hms_opt(u(3)?, u(4)?, 0),
        ),
        ExtKind::Base(Kind::ShortMergedMin) => (
            anchor.resolve(u(1)?, u(2)?)?,
            NaiveTime::from_hms_opt(u(3)?, u(4)?, 0),
        ),
        ExtKind::Base(Kind::ShortIncomplete) => (anchor.resolve(u(1)?, u(2)?)?, None),
        ExtKind::Base(Kind::ShortDate) => (anchor.resolve(u(1)?, u(2)?)?, None),
    };

    if !year_ok(date.year()) {
        return None;
    }
    Some((date, time, whole))
}

/// 部分形态（两位年 / 中文月日）可能是某个更完整日期的**尾巴**，
/// 只有当左边不是数字或「年」时才算独立日期：
/// `1999年05月06日` 里的 `99年05月06日`（前一位是数字）和 `05月06日`（前一位是「年」）都必须丢弃。
fn left_boundary_ok(kind: ExtKind, text: &str, start: usize) -> bool {
    if !matches!(kind, ExtKind::DateShortYear | ExtKind::MonthDayCn) {
        return true;
    }
    match text[..start].chars().next_back() {
        None => true,
        Some(c) => !c.is_ascii_digit() && c != '年',
    }
}

/// 在一张模式表上收集命中，并按「起点 → 同起点取更长 → 表序」去重叠。
/// 同一段文本会被多条模式同时匹配（如 `2026年09月27日` 同时命中 DateAny 与 MonthDayCn，
/// `2025年11月14日 15:22开` 同时命中 Full 与 Date），必须挑出信息量最大的那条：
/// 同起点取更长者保住时刻与「日」后缀，长度相同再按表序（越靠前越具体）。
fn hits_in(text: &str, table: &'static [(Regex, ExtKind)], anchor: YearAnchor) -> Vec<DateTimeHit> {
    let mut all: Vec<(usize, usize, usize, DateTimeHit)> = Vec::new();
    for (order, (re, kind)) in table.iter().enumerate() {
        for caps in re.captures_iter(text) {
            if let Some((date, time, matched)) = hit_from_caps(*kind, &caps, anchor) {
                let m = caps.get(0).unwrap();
                if !left_boundary_ok(*kind, text, m.start()) {
                    continue;
                }
                all.push((
                    m.start(),
                    m.end(),
                    order,
                    DateTimeHit {
                        date,
                        time,
                        start: m.start(),
                        end: m.end(),
                        matched,
                    },
                ));
            }
        }
    }
    all.sort_by_key(|(start, end, order, _)| (*start, std::cmp::Reverse(*end), *order));
    let mut out: Vec<DateTimeHit> = Vec::new();
    for (_, _, _, h) in all {
        if out.iter().any(|k| h.start < k.end && k.start < h.end) {
            continue; // 与已采纳的命中重叠 → 丢弃
        }
        out.push(h);
    }
    out
}

/// Layer 2 主入口：从已定位的文本解析出**第一个**日期（±时刻）。
/// 覆盖原表 8 种格式 + 点分/中文号全日期 + 两位年 + 中文月日无年。
pub fn parse_date_time(text: &str, anchor: YearAnchor) -> Option<DateTimeHit> {
    hits_in(text, compiled_ext(), anchor).into_iter().next()
}

/// 列出文本中**所有**日期命中（按位置升序，已去重叠）。
/// 供上层按作用域挑一个——例如排除紧跟在「开票日期」标签后的那个命中。
pub fn find_dates(text: &str, anchor: YearAnchor) -> Vec<DateTimeHit> {
    hits_in(text, compiled_ext(), anchor)
}

/// 文本是否**以**日期开头。
/// 语义等价于手写 `^\d{4}-\d{2}-\d{2}` / `^\d{2}-\d{2}…` 这类判定，但格式知识收口在这一层。
/// 注意：**不跳过前导空白**——`^` 锚定的原语义如此，调用方（时间列筛选）依赖它。
pub fn starts_with_datetime(text: &str) -> bool {
    hits_in(text, compiled_base_ext(), YearAnchor::CurrentOrPrev)
        .first()
        .is_some_and(|h| h.start == 0)
}

/// 文本是否含**时刻标记**（`HH:`，分钟可缺失）。
/// 对应「这一行有没有时间部分」的判断，如行程单表头行识别。
/// 注意不能用 `parse_date_time(..).is_some()` 代替——纯 `MM-DD` 也会命中。
pub fn has_datetime_with_time(text: &str) -> bool {
    extract_datetime(text).is_some_and(|s| s.contains(':'))
}

/// 文本是否含**完整时刻**（`HH:MM`，分钟是真实数字）。
/// 与 [`has_datetime_with_time`] 的区别：`MM-DD HH:??` 这类 OCR 残缺时刻**不算**——
/// 它需要被参考文本修正，因此必须判为「不可用」。
pub fn has_complete_time(text: &str) -> bool {
    hits_in(text, compiled_ext(), YearAnchor::CurrentOrPrev)
        .iter()
        .any(|h| h.time.is_some())
}

/// 取文本中第一个日期的 `MM-DD`（无年份形态，供行程单日期前缀对齐用）
pub fn extract_month_day(text: &str) -> Option<String> {
    hits_in(text, compiled_base_ext(), YearAnchor::CurrentOrPrev)
        .first()
        .map(|h| h.date.format("%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_extract_full_datetime() {
        assert_eq!(
            extract_datetime("2026-04-24 17:58:59").as_deref(),
            Some("2026-04-24 17:58:59")
        );
    }

    #[test]
    fn test_extract_full_no_space() {
        assert_eq!(
            extract_datetime("2026-04-2408:48:00").as_deref(),
            Some("2026-04-24 08:48:00")
        );
    }

    #[test]
    fn test_extract_full_no_seconds() {
        assert_eq!(
            extract_datetime("2026-04-24 08:48").as_deref(),
            Some("2026-04-24 08:48")
        );
    }

    #[test]
    fn test_extract_date_only_chinese_and_slash() {
        assert_eq!(
            extract_datetime("2026/04/24").as_deref(),
            Some("2026-04-24")
        );
        assert_eq!(
            extract_datetime("2026年04月24日").as_deref(),
            Some("2026-04-24")
        );
    }

    #[test]
    fn test_extract_short_weekday_split_newline() {
        assert_eq!(
            extract_datetime("05-11 11:48 周\n一").as_deref(),
            Some("05-11 11:48")
        );
    }

    #[test]
    fn test_extract_short_colon_newline_minutes() {
        assert_eq!(
            extract_datetime("04-22 21:\n10 周三").as_deref(),
            Some("04-22 21:10")
        );
    }

    #[test]
    fn test_extract_short_colon_space() {
        assert_eq!(
            extract_datetime("04-22 21: 10").as_deref(),
            Some("04-22 21:10")
        );
    }

    #[test]
    fn test_extract_short_incomplete_minutes() {
        assert_eq!(
            extract_datetime("07-03 20:").as_deref(),
            Some("07-03 20:??")
        );
    }

    #[test]
    fn test_extract_short_merged_incomplete() {
        assert_eq!(extract_datetime("07-0320").as_deref(), Some("07-03 20:??"));
    }

    #[test]
    fn test_extract_short_merged_minutes() {
        assert_eq!(
            extract_datetime("07-0320 46").as_deref(),
            Some("07-03 20:46")
        );
    }

    #[test]
    fn test_extract_short_date_only() {
        assert_eq!(extract_datetime("04-28").as_deref(), Some("04-28"));
    }

    #[test]
    fn test_extract_no_datetime_returns_none() {
        assert_eq!(extract_datetime("专车 成都"), None);
    }

    #[test]
    fn test_parse_full_datetime() {
        let dt = parse_datetime("2026-04-24 17:58:59").unwrap();
        assert_eq!(
            dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            "2026-04-24 17:58:59"
        );
    }

    #[test]
    fn test_parse_no_year_uses_current_year() {
        let now = chrono::Local::now();
        let dt = parse_datetime("04-22 21:10").unwrap();
        assert_eq!(dt.year(), now.year());
        assert_eq!(dt.month(), 4);
        assert_eq!(dt.day(), 22);
    }

    #[test]
    fn test_parse_incomplete_returns_none() {
        assert_eq!(parse_datetime("04-22 21:??"), None);
    }

    #[test]
    fn test_parse_trailing_colon() {
        let dt = parse_datetime("2026-04-24 17:58:59:").unwrap();
        assert_eq!(
            dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            "2026-04-24 17:58:59"
        );
    }

    #[test]
    fn test_parse_no_space() {
        let dt = parse_datetime("2026-04-2408:48:00").unwrap();
        assert_eq!(
            dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            "2026-04-24 08:48:00"
        );
    }

    #[test]
    fn test_extract_date_full() {
        assert_eq!(
            extract_date("2026-04-24 17:58:59").as_deref(),
            Some("2026-04-24")
        );
    }

    #[test]
    fn test_extract_date_no_year() {
        let d = extract_date("04-22 21:10").expect("应补当年");
        let year = chrono::Local::now().year();
        assert!(d.starts_with(&format!("{year}-04-22")), "实际: {d}");
    }

    #[test]
    fn test_extract_date_excel_serial() {
        // ponytail: 46134.932 → 2026-04-22 是 Excel epoch 的固定映射，非动态（.932 被 as i64 截断）
        assert_eq!(extract_date("46134.932").as_deref(), Some("2026-04-22"));
    }

    #[test]
    fn test_extract_date_excel_serial_bounds() {
        // 40001 ≈ 2009-07-07；54999 ≈ 2050-07-30（Excel epoch 固定映射）
        let lo = extract_date("40001.0").unwrap();
        let hi = extract_date("54999.0").unwrap();
        assert_eq!(lo, "2009-07-07", "实际: {lo}");
        assert_eq!(hi, "2050-07-30", "实际: {hi}");
    }

    // ── Layer 2 扩展：parse_date_time / find_dates / 判定辅助 ──────────

    fn base(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn test_parse_date_time_flight_remark() {
        // 川航全电发票备注栏：中文年月日、无时刻
        let hit = parse_date_time(
            "陈福旭 8762487150268 3U7902 长沙-成都 2026年09月27日",
            YearAnchor::CurrentOrPrev,
        )
        .expect("应命中备注中的中文日期");
        assert_eq!(hit.date.to_string(), "2026-09-27");
        assert_eq!(hit.time, None);
    }

    #[test]
    fn test_parse_date_time_dot_and_slash_and_chinese_units() {
        for (text, want) in [
            ("2026.09.27 入住", "2026-09-27"),
            ("2026/09/27", "2026-09-27"),
            ("2026-09-27", "2026-09-27"),
            ("2026年9月27号", "2026-09-27"),
            // 两位年
            ("20年06月05日开票", "2020-06-05"),
        ] {
            let hit = parse_date_time(text, YearAnchor::CurrentOrPrev).unwrap();
            assert_eq!(hit.date.to_string(), want, "输入: {text}");
        }
    }

    #[test]
    fn test_parse_date_time_with_time() {
        let hit = parse_date_time("2025年11月14日 15:22开", YearAnchor::CurrentOrPrev).unwrap();
        assert_eq!(hit.date.to_string(), "2025-11-14");
        assert_eq!(hit.time.map(|t| t.format("%H:%M").to_string()).as_deref(), Some("15:22"));
    }

    #[test]
    fn test_year_anchor_base_not_current_year() {
        // 无年份的中文月日：必须按基准年补，不能用系统当前年（否则历史发票错年）
        let hit = parse_date_time("01月15日 出发", YearAnchor::Base(base("2025-02-01"))).unwrap();
        assert_eq!(hit.date.to_string(), "2025-01-15");

        // 跨年：基准 2025-12-28，票面 01月03日 → 2026-01-03（更近）
        let hit = parse_date_time("01月03日", YearAnchor::Base(base("2025-12-28"))).unwrap();
        assert_eq!(hit.date.to_string(), "2026-01-03");

        // CurrentOrPrev 则落在系统当前年
        let hit = parse_date_time("01月15日", YearAnchor::CurrentOrPrev).unwrap();
        assert_eq!(hit.date.year(), chrono::Local::now().year());
    }

    #[test]
    fn test_year_anchor_base_picks_nearest() {
        let hit =
            parse_date_time("09月27日 长沙-成都", YearAnchor::Base(base("2026-10-09"))).unwrap();
        assert_eq!(hit.date.to_string(), "2026-09-27");
    }

    #[test]
    fn test_find_dates_positions_and_dedup() {
        // 同一段文本被多条模式命中时只保留最具体的一条
        let text = "开票日期：2026年10月09日 出行 2026年09月27日";
        let hits = find_dates(text, YearAnchor::CurrentOrPrev);
        assert_eq!(hits.len(), 2, "应去重为两个日期，实际: {hits:?}");
        assert_eq!(hits[0].date.to_string(), "2026-10-09");
        assert_eq!(hits[1].date.to_string(), "2026-09-27");
        // 位置可用于作用域筛选：第二个命中前文含"出行"，第一个前文含"开票日期"
        assert!(text[..hits[0].start].ends_with("开票日期："));
        assert!(hits[1].start > hits[0].end);
        assert_eq!(&text[hits[1].start..hits[1].end], "2026年09月27日");
    }

    #[test]
    fn test_find_dates_ignores_out_of_range_years() {
        // 1999 不在 2020..=2100，应被丢弃
        assert!(find_dates("1999年05月06日", YearAnchor::CurrentOrPrev).is_empty());
    }

    #[test]
    fn test_starts_with_datetime() {
        assert!(starts_with_datetime("2026-06-23 08:30 北京"));
        assert!(starts_with_datetime("06-23"));
        assert!(starts_with_datetime("06-2320 46"));
        assert!(starts_with_datetime("04-22 21:"));
        assert!(!starts_with_datetime("成都 06-23"));
        assert!(!starts_with_datetime("专车 成都"));
        // 不跳前导空白（保持原 `^` 锚定语义）
        assert!(!starts_with_datetime("  04-22 21:"));
    }

    #[test]
    fn test_has_datetime_with_time_is_about_marker() {
        // 「有没有时间部分」——分钟可缺失
        assert!(has_datetime_with_time("2026-06-23 08:30"));
        assert!(has_datetime_with_time("06-23 20:"));
        assert!(has_datetime_with_time("06-23 20:??"));
        assert!(!has_datetime_with_time("06-23"), "纯 MM-DD 不算有时间");
        assert!(!has_datetime_with_time("成都"));
    }

    #[test]
    fn test_has_complete_time_requires_real_minutes() {
        // 「时刻是否完整可用」——残缺时刻必须判为不可用，交给参考文本修正
        assert!(has_complete_time("2026-06-23 08:30"));
        assert!(has_complete_time("04-27 08:30"));
        assert!(!has_complete_time("06-23 20:??"), "残缺分钟不算完整时刻");
        assert!(!has_complete_time("2026-04-27"), "只有日期不算有时间");
        assert!(!has_complete_time("成都A428"));
    }

    #[test]
    fn test_extract_month_day() {
        assert_eq!(extract_month_day("04-27 08:??").as_deref(), Some("04-27"));
        assert_eq!(extract_month_day("2026-04-27 08:42").as_deref(), Some("04-27"));
        assert_eq!(extract_month_day("成都"), None);
    }
}
