//! 水单（酒店结账单 / 付款水单）识别。
//!
//! # 为什么不能只认「入住日期」标签
//!
//! 各酒店的水单版式完全不同：有的左右分栏把标签和值拆到两列、
//! 有的逐日列房费、有的只写「入离日期 8/30-9/1」、
//! 有的干脆只有「入住 8月30日 12:00 / 离店 9月1日 12:00」。
//! 任何单一模板都会在换一家酒店时失效，所以这里用**分级降级**策略，
//! 从最精确的判据一路退到最宽的兜底，并把用了哪一级记进 `StayDateSource`，
//! 让界面能告诉用户「这份水单的日期是凭什么认出来的」。
//!
//! 分级（从可靠到兜底）：
//! 1. `Label`         —— 「入住日期 / 离店日期」标签 + 空间邻近值
//! 2. `DetailRows`    —— 逐日房费明细行的首尾日期（跨版式最稳）
//! 3. `Range`         —— 票面「X 至 Y」区间
//! 4. `SinglePlusNights` —— 单个入住日期 + 「共 N 天」
//! 5. `Fallback`      —— 排除已知干扰日期后，票面日期的最小/最大
//!
//! 空间邻近是关键：0.jpg 这类左右分栏版式里「入住日期」与其值
//! 的纵坐标相差近半行高，纯文本相邻匹配会漏，必须按坐标找。
//!
//! 同时必须排除干扰日期——水单上还有**打印日期、付款日期、结账日期**，
//! 它们和住宿区间无关却同样是日期，混进兜底策略会直接算错区间。
use crate::models::water_bill::{StayDateSource, WaterBill};
use crate::ocr::OcrTextItem;
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use std::sync::OnceLock;

/// 金额比较容差（元）。水单常四舍五入到分，发票侧同样按分对齐。
const AMOUNT_EPSILON: f64 = 0.011;

/// 带坐标的文本块。OCR 的 `box_coords` 缺失时坐标退化为按阅读顺序排列。
#[derive(Debug, Clone)]
struct TextBox {
    text: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// 坐标是否真实可用（来自 OCR/pdfplumber 包围盒）
    has_box: bool,
}

impl TextBox {
    fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    /// 两个框是否属于同一视觉行。
    ///
    /// 判据取「垂直重叠为主 + 中心距为辅」：OCR 检出的框会因字体基线不同而
    /// 上下浮动——实测同一行的「消费合计」与右侧「858.00」中心差达 89px，
    /// 而框高 130px，单看中心会漏；但两条相邻行也会被这个容差吃掉，
    /// 所以先用重叠量把明显不同行的挡掉。
    fn same_row(&self, other: &TextBox) -> bool {
        let (t1, b1) = (self.y, self.y + self.h);
        let (t2, b2) = (other.y, other.y + other.h);
        let overlap = b1.min(b2) - t1.max(t2);
        let min_h = self.h.min(other.h).max(1.0);
        if overlap >= min_h * 0.3 {
            return true;
        }
        (self.cy() - other.cy()).abs() <= self.h.max(other.h) * 0.7
    }
    /// 同一行候选的排序代价：横向距离为主，垂直距离为辅。
    /// 表格里同一列的相邻两行横向距离完全相同，靠垂直距离才能选出本行那个。
    fn row_distance(&self, other: &TextBox) -> f32 {
        (other.cx() - self.cx()).abs() + (other.cy() - self.cy()).abs() * 2.0
    }
}

/// 识别结果中的原始信息（未组装成 WaterBill，便于单测直接断言）
#[derive(Debug, Clone, Default)]
pub struct WaterBillParse {
    pub hotel_name: Option<String>,
    pub guest_name: Option<String>,
    pub room_number: Option<String>,
    pub check_in: Option<NaiveDate>,
    pub check_out: Option<NaiveDate>,
    pub total_amount: Option<f64>,
    pub date_source: StayDateSource,
    pub confidence: f64,
    /// 住宿明细里逐日出现的日期（DebugView / 单测用）
    pub detail_dates: Vec<NaiveDate>,
}

/// 从 OCR/PDF 文本项解析水单。
/// `file_name` 只用于填充返回对象的名字，不参与解析。
pub fn parse_water_bill_texts(texts: &[OcrTextItem], file_name: &str, path: &str) -> WaterBill {
    let parsed = parse_fields(texts);
    WaterBill {
        id: uuid::Uuid::new_v4().to_string(),
        path: path.to_string(),
        name: file_name.to_string(),
        hotel_name: parsed.hotel_name,
        guest_name: parsed.guest_name,
        room_number: parsed.room_number,
        check_in: parsed.check_in,
        check_out: parsed.check_out,
        nights: parsed
            .check_in
            .zip(parsed.check_out)
            .map(|(a, b)| (b - a).num_days().max(0) as usize),
        total_amount: parsed.total_amount,
        date_source: parsed.date_source,
        confidence: parsed.confidence,
        matched_invoice_id: None,
        match_level: Default::default(),
        match_reason: None,
        error: None,
    }
}

fn parse_fields(texts: &[OcrTextItem]) -> WaterBillParse {
    let mut out = WaterBillParse::default();
    if texts.is_empty() {
        out.confidence = 0.0;
        return out;
    }
    let boxes = to_text_boxes(texts);
    if boxes.is_empty() {
        out.confidence = 0.0;
        return out;
    }

    // 打印日期是水单上最可靠的时间锚点，用作无年份日期的年份来源
    let print_date = find_print_date(&boxes);

    out.hotel_name = find_hotel_name(&boxes);
    out.guest_name = find_labeled_value(&boxes, &GUEST_LABELS);
    out.room_number = find_labeled_value(&boxes, &ROOM_LABELS);
    out.total_amount = find_total_amount(&boxes);

    let (check_in, check_out, source) = resolve_stay_range(&boxes, print_date);
    out.check_in = check_in;
    out.check_out = check_out;
    out.date_source = source;
    out.detail_dates = detail_row_dates(&boxes, print_date);

    out.confidence = score_confidence(&out);
    out
}

// ── 词表 ────────────────────────────────────────────────────────────

/// 入住日期标签（长的排前面，避免「入住」先于「入住日期」命中）
const CHECKIN_LABELS: &[&str] = &[
    "入住日期",
    "入住时间",
    "入住日",
    "到店日期",
    "到店时间",
    "入住",
    "到店",
    "check in",
    "check-in",
    "checkin",
    "arrival",
    "arrival date",
];

/// 离店日期标签
const CHECKOUT_LABELS: &[&str] = &[
    "离店日期",
    "离店时间",
    "离店日",
    "退房日期",
    "退房时间",
    "结账日期",
    "离店",
    "退房",
    "check out",
    "check-out",
    "checkout",
    "departure",
    "departure date",
];

/// 住客姓名标签
const GUEST_LABELS: &[&str] = &["客人姓名", "宾客姓名", "客户姓名", "入住人", "姓名"];

/// 房间号标签
const ROOM_LABELS: &[&str] = &["房间号", "房间号码", "房号", "room no", "room number"];

/// 逐日明细里代表「住了一晚」的项目名
const NIGHTLY_ITEM_WORDS: &[&str] = &[
    "房费",
    "住宿费",
    "房晚",
    "房价",
    "客房费",
    "room charge",
    "room rate",
    "accommodation",
];

/// 住宿费合计类标签，按可信度从高到低
const AMOUNT_LABEL_GROUPS: &[&[&str]] = &[
    &["付款合计", "实付金额", "实付", "实收金额", "实收", "已付", "已收", "paid"],
    &[
        "消费合计",
        "应收金额",
        "应收",
        "应付金额",
        "应付",
        "总金额",
        "合计",
        "总计",
        "总额",
    ],
];

/// 酒店名候选关键词
const HOTEL_WORDS: &[&str] = &[
    "酒店",
    "宾馆",
    "旅馆",
    "客栈",
    "民宿",
    "公寓",
    "度假村",
    "山庄",
    "旅店",
    "resort",
    "hotel",
    "inn",
];

/// 酒店名候选的排除词——印章里的「XX酒店管理有限公司」不是门店名
const HOTEL_NAME_EXCLUDE: &[&str] = &[
    "管理有限",
    "有限公司",
    "发票专用",
    "专用章",
    "发票章",
    "财务专用",
    "酒店管理",
];

/// 单据标题（水单抬头）
const BILL_TITLE_WORDS: &[&str] = &["结账单", "账单", "消费清单", "住宿费清单", "结帐单", "结账单据"];

/// 会出现在水单上、但与住宿区间无关的日期标签
const EXCLUDED_DATE_LABELS: &[&str] = &[
    "打印日期",
    "打印时间",
    "制单日期",
    "开票日期",
    "发票日期",
    "结账时间",
    "付款日期",
    "支付日期",
    "收款日期",
    "交易日期",
    "预订日期",
    "下单日期",
    "记账日期",
    "签发日期",
    "发卡日期",
];

// ── 分级策略：住宿区间 ──────────────────────────────────────────────

/// 分级解析住宿区间，返回 (入住, 离店, 依据)
fn resolve_stay_range(
    boxes: &[TextBox],
    print_date: Option<NaiveDate>,
) -> (Option<NaiveDate>, Option<NaiveDate>, StayDateSource) {
    // 1. 标签 + 空间邻近
    if let (Some(ci), Some(co)) = (
        find_labeled_date(boxes, CHECKIN_LABELS, print_date),
        find_labeled_date(boxes, CHECKOUT_LABELS, print_date),
    ) {
        if co >= ci && (co - ci).num_days() <= 366 {
            return (Some(ci), Some(co), StayDateSource::Label);
        }
    }

    // 2. 逐日房费明细的首尾
    let detail = detail_row_dates(boxes, print_date);
    if let (Some(&first), Some(&last)) = (detail.iter().min(), detail.iter().max()) {
        // 离店 = 最后一晚的次日；明细只到最后一晚为止
        let co = last.succ_opt().unwrap_or(last);
        if co > first && (co - first).num_days() <= 366 {
            return (Some(first), Some(co), StayDateSource::DetailRows);
        }
    }

    // 3. 票面「X 至 Y」区间
    if let Some((a, b)) = find_date_range(boxes, print_date) {
        return (Some(a), Some(b), StayDateSource::Range);
    }

    // 4. 单个入住日期 + 晚数
    if let Some(nights) = find_stay_nights(boxes) {
        let ci = find_labeled_date(boxes, CHECKIN_LABELS, print_date)
            .or_else(|| detail.iter().min().copied());
        if let Some(ci) = ci {
            if nights > 0 && nights <= 366 {
                if let Some(co) = ci.checked_add_signed(chrono::Duration::days(nights as i64)) {
                    return (Some(ci), Some(co), StayDateSource::SinglePlusNights);
                }
            }
        }
    }

    // 5. 兜底：排除干扰日期后取票面最早/最晚
    if let Some((lo, hi)) = fallback_range(boxes, print_date) {
        if hi > lo && (hi - lo).num_days() <= 366 {
            return (Some(lo), Some(hi), StayDateSource::Fallback);
        }
    }

    (None, None, StayDateSource::None)
}

/// 找标签旁（右侧同行、或同一文本项内）的日期
fn find_labeled_date(
    boxes: &[TextBox],
    labels: &[&str],
    print_date: Option<NaiveDate>,
) -> Option<NaiveDate> {
    for label in labels {
        let needle = label.to_lowercase();
        for (i, b) in boxes.iter().enumerate() {
            if !b.text.to_lowercase().contains(&needle) {
                continue;
            }
            // a. 标签自身文本里就带日期（"入住日期：2026-08-30"）
            if let Some(d) = first_date_in(&b.text, print_date) {
                return Some(d);
            }
            // b. 右侧同行找「纯日期」文本块
            if !b.has_box {
                continue;
            }
            let mut best: Option<(f32, NaiveDate)> = None;
            for (j, cand) in boxes.iter().enumerate() {
                if i == j || !cand.has_box {
                    continue;
                }
                if !b.same_row(cand) || cand.cx() < b.cx() {
                    continue;
                }
                if !is_pure_date_text(&cand.text) {
                    continue;
                }
                let Some(d) = first_date_in(&cand.text, print_date) else {
                    continue;
                };
                let dist = b.row_distance(cand);
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, d));
                }
            }
            if let Some((_, d)) = best {
                return Some(d);
            }
        }
    }
    None
}

/// 逐日明细行里的日期：日期块右侧同一行、带「房费」类项目名。
///
/// 这是对抗版式差异的主力——不管酒店怎么排版，逐日收费行总归存在。
/// 严格过滤项目名可挡掉「2026-08-28 微信原生支付 738.00」这类付款日期。
///
/// 只取**横向最近**的那一个房费块：OCR 框高常常超过行距（实测 2.jpg 行距 56px、
/// 框高 120px），放宽同行判定会让一个日期同时看到上下两行的「房费」，
/// 收集全部就会把区间撑大；按列位置取最近的那个才是表格的本来语义。
fn detail_row_dates(boxes: &[TextBox], print_date: Option<NaiveDate>) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    for (i, b) in boxes.iter().enumerate() {
        if !b.has_box {
            continue;
        }
        let Some(d) = first_date_in(&b.text, print_date) else {
            continue;
        };
        // 该日期块自身不能是干扰日期标签（"打印日期：2026-09-28"）
        if is_excluded_date_label(&b.text) {
            continue;
        }
        let has_nightly_item = boxes
            .iter()
            .enumerate()
            .filter(|(j, c)| {
                *j != i
                    && c.has_box
                    && c.cx() > b.cx()
                    && b.same_row(c)
                    && contains_any(&c.text.to_lowercase(), NIGHTLY_ITEM_WORDS)
            })
            .min_by(|(_, x), (_, y)| {
                b.row_distance(x)
                    .partial_cmp(&b.row_distance(y))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .is_some();
        if has_nightly_item {
            out.push(d);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// 「X 至 Y」「X-Y」形式的区间（限同一文本项内，避免跨字段误连）
fn find_date_range(boxes: &[TextBox], print_date: Option<NaiveDate>) -> Option<(NaiveDate, NaiveDate)> {
    static RANGE_RE: OnceLock<Vec<Regex>> = OnceLock::new();
    let patterns = RANGE_RE.get_or_init(|| {
        ["至", "到", "-", "~", "—"]
            .iter()
            .map(|sep| {
                Regex::new(&format!(
                    r"(\d{{4}}\s*[-/年.]\s*\d{{1,2}}\s*[-/月.]\s*\d{{1,2}}\s*[日号]?|\d{{1,2}}\s*[-/月]\s*\d{{1,2}}\s*[日号]?)\s*{sep}\s*(\d{{4}}\s*[-/年.]\s*\d{{1,2}}\s*[-/月.]\s*\d{{1,2}}\s*[日号]?|\d{{1,2}}\s*[-/月]\s*\d{{1,2}}\s*[日号]?)"
                ))
                .expect("区间正则")
            })
            .collect::<Vec<Regex>>()
    });
    for b in boxes {
        for re in patterns {
            let Some(caps) = re.captures(&b.text) else {
                continue;
            };
            let a = first_date_in(&caps[1], print_date);
            let c = first_date_in(&caps[2], print_date);
            if let (Some(a), Some(c)) = (a, c) {
                if c > a && (c - a).num_days() <= 366 {
                    return Some((a, c));
                }
            }
        }
    }
    None
}

/// 「共 3 天」「3 晚」「2 Nights」
fn find_stay_nights(boxes: &[TextBox]) -> Option<usize> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?:共\s*)?(\d{1,3})\s*(?:天|晚|夜|日|nights?|days?)")
            .expect("晚数正则")
    });
    for b in boxes {
        if let Some(caps) = re.captures(&b.text) {
            if let Ok(n) = caps[1].parse::<usize>() {
                if n > 0 && n <= 366 {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// 兜底：排除已知干扰日期后的最早/最晚日期
fn fallback_range(
    boxes: &[TextBox],
    print_date: Option<NaiveDate>,
) -> Option<(NaiveDate, NaiveDate)> {
    let mut dates: Vec<NaiveDate> = Vec::new();
    for b in boxes {
        if is_excluded_date_label(&b.text) {
            continue;
        }
        // 同行左侧若为干扰日期标签，本块也跳过（"打印日期" 与值可能被拆成两块）
        if b.has_box
            && boxes.iter().any(|c| {
                c.has_box
                    && c.cx() < b.cx()
                    && b.same_row(c)
                    && is_excluded_date_label(&c.text)
            })
        {
            continue;
        }
        if let Some(d) = first_date_in(&b.text, print_date) {
            dates.push(d);
        }
    }
    let lo = dates.iter().min().copied()?;
    let hi = dates.iter().max().copied()?;
    Some((lo, hi))
}

/// 该文本项是否以「打印日期 / 付款日期」等干扰标签开头
fn is_excluded_date_label(text: &str) -> bool {
    let t = text.to_lowercase();
    EXCLUDED_DATE_LABELS.iter().any(|k| t.contains(&k.to_lowercase()))
}

// ── 字段提取 ────────────────────────────────────────────────────────

/// 该文本块本身是否就是一个字段标签（而非它的值）。
///
/// 紧凑排版的结账单里，框高常常盖住相邻两行——实测「房间号」与下一行的
/// 「入住日期」横向只差 8px，单靠空间关系分不出谁是标签、谁是值。
/// 直接认出「这是另一个标签」比继续调空间阈值可靠得多。
fn looks_like_label(text: &str) -> bool {
    const LABEL_WORDS: &[&str] = &[
        "日期", "时间", "代码", "号码", "地址", "电话", "银行", "账号", "签名", "类型", "合计",
        "总计", "金额", "项目", "备注", "房号", "姓名", "收银", "团队", "确认", "打印", "开票",
        "编号", "序号", "摘要", "说明",
    ];
    let t = text.to_lowercase();
    LABEL_WORDS.iter().any(|k| t.contains(k))
}

/// 找标签旁（右侧同行，或同一文本项内冒号后）的值
fn find_labeled_value(boxes: &[TextBox], labels: &[&str]) -> Option<String> {
    for label in labels {
        let needle = label.to_lowercase();
        for (i, b) in boxes.iter().enumerate() {
            if !b.text.to_lowercase().contains(&needle) {
                continue;
            }
            // 同一文本项内：冒号之后的部分
            if let Some(v) = value_after_colon(&b.text) {
                if !v.is_empty() {
                    return Some(v);
                }
            }
            if !b.has_box {
                continue;
            }
            let mut best: Option<(f32, String)> = None;
            for (j, cand) in boxes.iter().enumerate() {
                if i == j
                    || !cand.has_box
                    || !b.same_row(cand)
                    || cand.cx() < b.cx()
                    || looks_like_label(&cand.text)
                {
                    continue;
                }
                let v = value_after_colon(&cand.text).unwrap_or_else(|| cand.text.trim().to_string());
                if v.is_empty() {
                    continue;
                }
                let dist = b.row_distance(cand);
                if best.as_ref().map_or(true, |(bd, _)| dist < *bd) {
                    best = Some((dist, v));
                }
            }
            if let Some((_, v)) = best {
                return Some(v);
            }
        }
    }
    None
}

/// 取文本中冒号（中英文）之后的内容，剥掉常见前缀符号。
/// 全角「：」占 3 个字节，按 `pos + 1` 切会落在字符中间——必须用 `len_utf8` 步进。
fn value_after_colon(text: &str) -> Option<String> {
    let (pos, ch) = text
        .char_indices()
        .find(|(_, c)| *c == '：' || *c == ':')?;
    let value = text[pos + ch.len_utf8()..]
        .trim()
        .trim_start_matches(['：', ':', '﹕', ' '])
        .trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// 水单金额：优先「付款合计」，其次「消费合计 / 应收」
fn find_total_amount(boxes: &[TextBox]) -> Option<f64> {
    for group in AMOUNT_LABEL_GROUPS {
        for label in group.iter() {
            for (i, b) in boxes.iter().enumerate() {
                if !b.text.to_lowercase().contains(&label.to_lowercase()) {
                    continue;
                }
                // 同行右侧最近的金额
                if b.has_box {
                    let mut best: Option<(f32, f64)> = None;
                    for (j, cand) in boxes.iter().enumerate() {
                        if i == j || !cand.has_box || !b.same_row(cand) || cand.cx() < b.cx() {
                            continue;
                        }
                        let Some(v) = parse_amount(&cand.text) else {
                            continue;
                        };
                        let dist = b.row_distance(cand);
                        if best.map_or(true, |(bd, _)| dist < bd) {
                            best = Some((dist, v.abs()));
                        }
                    }
                    if let Some((_, v)) = best {
                        return Some(round2(v));
                    }
                }
                // 同行内粘连："付款合计 738.00" / "总计 1200.00"
                if let Some(v) = parse_amount_in(&b.text) {
                    return Some(round2(v.abs()));
                }
            }
        }
    }
    None
}

/// 纯金额文本（允许 ¥、千分位、两位小数、负号）
fn parse_amount(text: &str) -> Option<f64> {
    let t = text
        .trim()
        .trim_start_matches(['¥', '￥', '$', '：', ':', '-', '+', ' '])
        .trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || ",. ".contains(c)) {
        return None;
    }
    let cleaned: String = t.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let value: f64 = cleaned.parse().ok()?;
    if value <= 0.0 {
        return None;
    }
    Some(value)
}

/// 从混合文本里取金额，供「总计 1200.00」这种标签与数值粘连的情况使用。
/// 必须要求小数点或千分位——光秃秃的整数在票据上太常见（房号、日期段），
/// 不加约束会把「房号 2306」当成金额。
fn parse_amount_in(text: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\d{1,3}(?:,\d{3})+(?:\.\d{1,2})?|\d+\.\d{1,2}").expect("金额正则")
    });
    let m = re.find(text)?;
    parse_amount(m.as_str())
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// 酒店名：取最靠上、且不是公司印章的「XX酒店」类文本项
fn find_hotel_name(boxes: &[TextBox]) -> Option<String> {
    let mut candidates: Vec<&TextBox> = boxes
        .iter()
        .filter(|b| {
            let t = b.text.to_lowercase();
            contains_any(&t, HOTEL_WORDS) && !contains_any(&t, HOTEL_NAME_EXCLUDE)
        })
        .collect();
    if candidates.is_empty() {
        // 退一步：单据标题正上方那一行（"结账单" 上面就是店名）
        return boxes
            .iter()
            .filter(|b| contains_any(&b.text, BILL_TITLE_WORDS))
            .min_by_key(|b| b.y as i64)
            .and_then(|title| {
                boxes
                    .iter()
                    .filter(|c| c.y < title.y && !c.text.trim().is_empty())
                    .max_by_key(|c| c.y as i64)
                    .map(|c| c.text.trim().to_string())
            });
    }
    candidates.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
    candidates
        .into_iter()
        .find_map(|b| clean_hotel_name(&b.text))
}

/// 清洗店名：截掉被 OCR 带进来的单据标题/标点尾巴
fn clean_hotel_name(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    for title in BILL_TITLE_WORDS {
        if let Some(pos) = s.find(title) {
            s = &s[..pos];
        }
    }
    let s: String = s
        .chars()
        .filter(|c| !(c.is_whitespace() || "，,。.、:：;；|｜/\\\"“”'()（）【】[]".contains(*c)))
        .collect();
    if s.len() >= 3 && contains_any(&s.to_lowercase(), HOTEL_WORDS) {
        Some(s)
    } else {
        None
    }
}

/// 打印日期：无年份日期的年份锚点
fn find_print_date(boxes: &[TextBox]) -> Option<NaiveDate> {
    for b in boxes {
        if b.text.contains("打印日期") || b.text.contains("打印时间") {
            if let Some(d) = first_date_in(&b.text, None) {
                return Some(d);
            }
        }
    }
    // 标签与值被拆成两块时，取「打印日期」所在行右侧的日期
    for (i, b) in boxes.iter().enumerate() {
        if !(b.text.contains("打印日期") || b.text.contains("打印时间")) || !b.has_box {
            continue;
        }
        let mut best: Option<(f32, NaiveDate)> = None;
        for (j, cand) in boxes.iter().enumerate() {
            if i == j || !cand.has_box || !b.same_row(cand) || cand.cx() < b.cx() {
                continue;
            }
            if let Some(d) = first_date_in(&cand.text, None) {
                let dist = b.row_distance(cand);
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, d));
                }
            }
        }
        if let Some((_, d)) = best {
            return Some(d);
        }
    }
    None
}

// ── 日期工具 ────────────────────────────────────────────────────────

/// 从一段文本中取出第一个日期；无年份时用 `anchor`（打印日期）补全，跨年时自动进位
fn first_date_in(text: &str, anchor: Option<NaiveDate>) -> Option<NaiveDate> {
    let t = normalize_digits(text);
    for re in full_date_regexes() {
        if let Some(caps) = re.captures(&t) {
            if let Some(d) = build_date(&caps, anchor) {
                return Some(d);
            }
        }
    }
    // 无年份：逐个候选匹配，跳过嵌在长数字串里的片段
    for re in short_date_regexes() {
        for caps in re.captures_iter(&t) {
            let Some(whole) = caps.get(0) else { continue };
            if !is_whole_token(&t, whole.start(), whole.end()) {
                continue;
            }
            if let Some(d) = build_date(&caps, anchor) {
                return Some(d);
            }
        }
    }
    None
}

fn full_date_regexes() -> &'static Vec<Regex> {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    R.get_or_init(|| {
        [
            r"(\d{4})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*[日号]?",
            r"(\d{4})\s*[-/.]\s*(\d{1,2})\s*[-/.]\s*(\d{1,2})",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("全日期正则"))
        .collect()
    })
}

/// 无年份日期；不含前后瞻——`regex` crate 不支持 look-around，
/// 数字串边界由 `is_whole_token` 事后校验（否则 "028-87751288" 会被切成 "28-87"）
fn short_date_regexes() -> &'static Vec<Regex> {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    R.get_or_init(|| {
        [
            r"(\d{1,2})\s*月\s*(\d{1,2})\s*[日号]?",
            r"(\d{1,2})\s*[-/.]\s*(\d{1,2})",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("短日期正则"))
        .collect()
    })
}

/// 匹配片段前后不能紧挨数字或日期符号——保证切出的是完整日期而非长数字串的一截
fn is_whole_token(text: &str, start: usize, end: usize) -> bool {
    let bytes: Vec<char> = text.chars().collect();
    // start/end 是字节偏移，转成字符下标
    let s_idx = text[..start].chars().count();
    let e_idx = s_idx + text[start..end].chars().count();
    let bad = |c: char| c.is_ascii_digit() || "-/.年月日号".contains(c);
    if s_idx > 0 && bad(bytes[s_idx - 1]) {
        return false;
    }
    if e_idx < bytes.len() && bad(bytes[e_idx]) {
        return false;
    }
    true
}

/// 由捕获组构造日期；三组捕获 = 年月日，两组 = 月日（年份按锚点推断）
fn build_date(caps: &regex::Captures, anchor: Option<NaiveDate>) -> Option<NaiveDate> {
    let nums: Vec<u32> = (1..caps.len())
        .filter_map(|i| caps.get(i).and_then(|g| g.as_str().parse().ok()))
        .collect();
    let (y, m, d) = match nums.len() {
        3 => (nums[0] as i32, nums[1], nums[2]),
        2 => (0, nums[0], nums[1]),
        _ => return None,
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    if y > 0 {
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    // 无年份：先按锚点年份试。打印日期必然不早于离店日期，所以
    // 算出来远晚于锚点的，多半是跨年住宿（元旦前入住、年初后补打）→ 回退一年。
    // 90 天窗口：既容得下长住提前打单，也拦得住跨年误判。
    const MAX_LEAD_DAYS: i64 = 90;
    let anchor_date = anchor.unwrap_or_else(|| chrono::Local::now().date_naive());
    if let Some(d0) = NaiveDate::from_ymd_opt(anchor_date.year(), m, d) {
        return if (d0 - anchor_date).num_days() > MAX_LEAD_DAYS {
            NaiveDate::from_ymd_opt(anchor_date.year() - 1, m, d)
        } else {
            Some(d0)
        };
    }
    None
}

/// 全角数字与常见 OCR 混淆符号归一化
fn normalize_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '：' => ':',
            '．' | '。' => '.',
            '／' => '/',
            '－' | '—' | '–' => '-',
            '～' | '〜' => '~',
            _ => c,
        })
        .collect()
}

/// 文本是否「基本就是一个日期」（允许前导冒号与少量标点），
/// 用于标签右侧的邻近值判定——避免把「团队代码」之类的文本误当日期
fn is_pure_date_text(text: &str) -> bool {
    let t: String = text
        .chars()
        .filter(|c| !(c.is_whitespace() || ":：.。/-~～()（）".contains(*c)))
        .collect();
    let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
    if digits < 5 {
        return false;
    }
    // 去掉全部数字与日期符号后，剩下的是日期自带的年月日等字
    let rest: String = t
        .chars()
        .filter(|c| !c.is_ascii_digit() && !"年月日号/-.年".contains(*c))
        .collect();
    rest.is_empty()
}

fn contains_any(text: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| text.contains(k))
}

// ── 置信度 ──────────────────────────────────────────────────────────

fn score_confidence(parsed: &WaterBillParse) -> f64 {
    let mut score: f64 = 0.0;
    score += match parsed.date_source {
        StayDateSource::Label => 0.55,
        StayDateSource::DetailRows => 0.5,
        StayDateSource::Range => 0.45,
        StayDateSource::SinglePlusNights => 0.3,
        StayDateSource::Fallback => 0.2,
        StayDateSource::None => 0.0,
    };
    if parsed.total_amount.is_some() {
        score += 0.2;
    }
    if parsed.hotel_name.is_some() {
        score += 0.15;
    }
    if parsed.guest_name.is_some() {
        score += 0.1;
    }
    (score * 100.0).round() / 100.0
}

/// 金额是否一致（水单与发票比对用，导出到前端做同口径判断）
pub fn amounts_equal(a: f64, b: f64) -> bool {
    (a - b).abs() <= AMOUNT_EPSILON
}

// ── 坐标工具 ────────────────────────────────────────────────────────

fn to_text_boxes(texts: &[OcrTextItem]) -> Vec<TextBox> {
    // 无坐标时按行距伪造坐标（等高行），让纯文本顺序也能走空间策略
    let line_h = 40.0;
    texts
        .iter()
        .enumerate()
        .map(|(i, item)| match box_rect(item) {
            Some((x, y, w, h)) => TextBox {
                text: item.text.clone(),
                x,
                y,
                w,
                h,
                has_box: true,
            },
            None => TextBox {
                text: item.text.clone(),
                x: 0.0,
                y: i as f32 * line_h,
                w: 400.0,
                h: line_h,
                has_box: false,
            },
        })
        .collect()
}

/// 从 box_coords（points/box_score）取外接矩形
fn box_rect(item: &OcrTextItem) -> Option<(f32, f32, f32, f32)> {
    let v = item.box_coords.as_ref()?;
    let pts = v.get("points")?.as_array()?;
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for p in pts {
        if let (Some(x), Some(y)) = (
            p.get("x").and_then(|n| n.as_f64()),
            p.get("y").and_then(|n| n.as_f64()),
        ) {
            xs.push(x as f32);
            ys.push(y as f32);
        }
    }
    if xs.is_empty() || ys.is_empty() {
        return None;
    }
    let x0 = xs.iter().cloned().fold(f32::INFINITY, f32::min);
    let y0 = ys.iter().cloned().fold(f32::INFINITY, f32::min);
    let x1 = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let y1 = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    Some((x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0)))
}

#[cfg(test)]
mod tests;
