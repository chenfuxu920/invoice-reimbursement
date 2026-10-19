//! 对照材料（对照 PDF / 对照 HTML / 信息对照单 XLSX）共用的排列顺序。
//!
//! 规则：先按发票类别（`InvoiceCategory::comparison_order()`），同类别内按该发票的
//! 「业务时间」从早到晚：
//!
//! | 类别 | 业务时间 |
//! | --- | --- |
//! | 车、船票 / 飞机票 / 订（退、改签）票 | 票面出行日期 + 出发时刻（`travel_date` / `travel_time`） |
//! | 高速通行费 | 通行时间（`toll_travel_time`） |
//! | 住宿费 | 入住日期（`hotel_detail.check_in`） |
//! | 市内交通费 | 最早一条行程的时间（`itineraries[].date_time`） |
//! | 保险费 / 餐补、伙食补助 / 其他 | 开票日期 |
//!
//! 业务时间缺失时退回开票日期；开票日期也不可用（手动补录、虚拟发票的
//! `NaiveDate::default()`）时该发票排在同类别最后，不插到已知时间中间。
//! 稳定排序保证业务时间相同的发票保持调用方传入的顺序。

use std::cmp::Ordering;
use std::sync::OnceLock;

use chrono::{Datelike, NaiveDate, NaiveTime};
use regex::Regex;

use crate::models::invoice::{Invoice, InvoiceCategory};
use crate::models::match_result::MatchResult;

/// 按「类别 → 同类别内业务时间」排好序的对照材料顺序（稳定排序，不修改入参）。
pub fn order_for_statement<'a>(results: &'a [MatchResult]) -> Vec<&'a MatchResult> {
    let mut ordered: Vec<&MatchResult> = results.iter().collect();
    ordered.sort_by(|a, b| compare(&a.invoice, &b.invoice));
    ordered
}

/// 两张发票的先后：类别 → 业务日期 → 业务时刻。
fn compare(a: &Invoice, b: &Invoice) -> Ordering {
    let by_category = a
        .category
        .comparison_order()
        .cmp(&b.category.comparison_order());
    if by_category != Ordering::Equal {
        return by_category;
    }
    match (business_date(a), business_date(b)) {
        (Some(da), Some(db)) => da
            .cmp(&db)
            .then_with(|| business_time(a).cmp(&business_time(b))),
        // 业务日期不可用的排在同类别最后
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// 发票在对照单里代表的「业务日期」。
fn business_date(inv: &Invoice) -> Option<NaiveDate> {
    let invoice_date = valid_invoice_date(inv.date);
    match inv.category {
        InvoiceCategory::Train | InvoiceCategory::Flight | InvoiceCategory::TicketChange => {
            inv.travel_date.or(invoice_date)
        }
        InvoiceCategory::Toll => inv.toll_travel_time.map(|t| t.date()).or(invoice_date),
        InvoiceCategory::Hotel => inv
            .hotel_detail
            .as_ref()
            .and_then(|h| h.check_in)
            .or(invoice_date),
        InvoiceCategory::CityTransport => itinerary_time(inv).map(|(d, _)| d).or(invoice_date),
        InvoiceCategory::Insurance | InvoiceCategory::Meal | InvoiceCategory::Other => invoice_date,
    }
}

/// 发票在对照单里代表的「业务时刻」：票面出发时刻 / 通行时刻 / 行程时刻。
fn business_time(inv: &Invoice) -> Option<NaiveTime> {
    match inv.category {
        InvoiceCategory::Train | InvoiceCategory::Flight | InvoiceCategory::TicketChange => {
            inv.travel_time.as_deref().and_then(parse_time)
        }
        InvoiceCategory::Toll => inv.toll_travel_time.map(|t| t.time()),
        InvoiceCategory::CityTransport => itinerary_time(inv).and_then(|(_, t)| t),
        _ => None,
    }
}

/// 市内交通发票：最早一条行程的（日期，可选时刻）。
fn itinerary_time(inv: &Invoice) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let fallback_year = valid_invoice_date(inv.date).map(|d| d.year());
    inv.itineraries
        .iter()
        .filter_map(|it| parse_date_time_text(&it.date_time, fallback_year))
        .min()
}

/// 开票日期是否可用：手动补录 / 虚拟发票的日期是 `NaiveDate::default()`（1970-01-01）。
fn valid_invoice_date(date: NaiveDate) -> Option<NaiveDate> {
    (date.year() >= 2000).then_some(date)
}

fn date_ymd_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // 2026-04-22 / 2026/4/22 / 2026年4月22日
    RE.get_or_init(|| Regex::new(r"(\d{4})[-/年](\d{1,2})[-/月](\d{1,2})").unwrap())
}

fn date_md_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // 04-22（缺年份，需用开票年份补全）
    RE.get_or_init(|| Regex::new(r"(\d{1,2})-(\d{1,2})").unwrap())
}

fn time_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // 08:48 / 8：48；OCR 缺失的 `09:??` 不算时刻（分钟必须是两位数字）
    RE.get_or_init(|| Regex::new(r"(\d{1,2})[:：](\d{2})").unwrap())
}

/// 宽容解析行程/票面的「日期 [时刻]」文本，返回（日期，可选时刻）。
///
/// 支持 `2026-04-22 21:30`、`04-22 21:30`、`04-22`、`2026-06-23 09:??`（只取日期）。
/// `fallback_year` 用于补全缺年份的 `MM-DD`；为 `None` 时缺年份的文本解析失败。
fn parse_date_time_text(
    text: &str,
    fallback_year: Option<i32>,
) -> Option<(NaiveDate, Option<NaiveTime>)> {
    // 先认带年份的写法，避免 `2026-04-22` 被 `MM-DD` 抢成 "26-04"
    let date = if let Some(c) = date_ymd_re().captures(text) {
        let year: i32 = c[1].parse().ok()?;
        let month: u32 = c[2].parse().ok()?;
        let day: u32 = c[3].parse().ok()?;
        NaiveDate::from_ymd_opt(year, month, day)?
    } else if let Some(c) = date_md_re().captures(text) {
        let month: u32 = c[1].parse().ok()?;
        let day: u32 = c[2].parse().ok()?;
        NaiveDate::from_ymd_opt(fallback_year?, month, day)?
    } else {
        return None;
    };
    Some((date, parse_time(text)))
}

/// 从文本里取 `HH:MM` 时刻，取不到返回 `None`。
fn parse_time(text: &str) -> Option<NaiveTime> {
    let c = time_re().captures(text)?;
    let hour: u32 = c[1].parse().ok()?;
    let minute: u32 = c[2].parse().ok()?;
    NaiveTime::from_hms_opt(hour, minute, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::invoice::{HotelDetail, InvoiceSource, Itinerary};
    use crate::models::match_result::MatchType;

    fn invoice(category: InvoiceCategory, date: NaiveDate) -> Invoice {
        Invoice {
            id: format!("inv-{category:?}-{date}"),
            invoice_number: "00000000000000000000".to_string(),
            amount: 100.0,
            seller_name: "测试销售方".to_string(),
            item_name: "测试项目".to_string(),
            date,
            travel_date: None,
            travel_time: None,
            category,
            source: InvoiceSource::Manual,
            itineraries: vec![],
            itinerary_file: None,
            water_bills: vec![],
            remarks: String::new(),
            hotel_detail: None,
            departure_city: None,
            arrival_city: None,
            toll_travel_time: None,
        }
    }

    fn match_result(inv: Invoice, tag: &str) -> MatchResult {
        MatchResult {
            invoice_id: tag.to_string(),
            invoice: inv,
            payment_ids: vec![],
            payments: vec![],
            match_type: MatchType::OneToOne,
            confidence: 1.0,
            amount_diff: 0.0,
            itinerary_payment_pairs: vec![],
            shared_payment_ids: vec![],
            shared_from_invoice_id: None,
        }
    }

    fn tag_of(r: &MatchResult) -> &str {
        r.invoice_id.as_str()
    }

    fn order_tags(results: &[MatchResult]) -> Vec<&str> {
        order_for_statement(results).iter().map(|r| tag_of(r)).collect()
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 类别优先：晚日期的车船票仍排在早日期的住宿费之前。
    #[test]
    fn category_beats_time() {
        let train = match_result(invoice(InvoiceCategory::Train, d(2026, 5, 20)), "train");
        let hotel = match_result(invoice(InvoiceCategory::Hotel, d(2026, 5, 1)), "hotel");
        assert_eq!(order_tags(&[hotel, train]), vec!["train", "hotel"]);
    }

    /// 车、船票 / 飞机票：按票面出行日期 + 出发时刻，而不是开票日期。
    #[test]
    fn train_sorted_by_travel_date_and_time() {
        let same_day = d(2026, 5, 20);
        let mut late = invoice(InvoiceCategory::Train, same_day);
        late.travel_date = Some(d(2026, 5, 18));
        late.travel_time = Some("18:30".to_string());

        let mut early = invoice(InvoiceCategory::Train, same_day);
        early.travel_date = Some(d(2026, 5, 17));
        early.travel_time = Some("08:05".to_string());

        // 同一天出行，按出发时刻
        let mut early_evening = invoice(InvoiceCategory::Train, same_day);
        early_evening.travel_date = Some(d(2026, 5, 17));
        early_evening.travel_time = Some("20:10".to_string());

        let results = vec![
            match_result(late, "late"),
            match_result(early_evening, "early-evening"),
            match_result(early, "early"),
        ];
        assert_eq!(
            order_tags(&results),
            vec!["early", "early-evening", "late"],
            "车船票应按出行日期、出发时刻升序"
        );
    }

    /// 出行日期未解析出时退回开票日期。
    #[test]
    fn travel_date_falls_back_to_invoice_date() {
        let mut no_travel_date = invoice(InvoiceCategory::Flight, d(2026, 5, 19));
        no_travel_date.travel_date = None;

        let mut dated = invoice(InvoiceCategory::Flight, d(2026, 5, 21));
        dated.travel_date = Some(d(2026, 5, 16));

        let results = vec![
            match_result(dated, "travel-05-16"),
            match_result(no_travel_date, "invoice-05-19"),
        ];
        assert_eq!(order_tags(&results), vec!["travel-05-16", "invoice-05-19"]);
    }

    /// 高速通行费：按通行时间。
    #[test]
    fn toll_sorted_by_toll_time() {
        let mut first = invoice(InvoiceCategory::Toll, d(2026, 5, 20));
        first.toll_travel_time = Some(d(2026, 5, 16).and_hms_opt(8, 30, 0).unwrap());
        let mut second = invoice(InvoiceCategory::Toll, d(2026, 5, 20));
        second.toll_travel_time = Some(d(2026, 5, 17).and_hms_opt(19, 0, 0).unwrap());

        let results = vec![match_result(second, "later"), match_result(first, "earlier")];
        assert_eq!(order_tags(&results), vec!["earlier", "later"]);
    }

    /// 住宿费：按入住日期；缺入住日期时用开票日期。
    #[test]
    fn hotel_sorted_by_check_in() {
        let mut no_date = invoice(InvoiceCategory::Hotel, d(2026, 5, 20));
        no_date.hotel_detail = Some(HotelDetail {
            check_in: None,
            check_out: None,
            nights: 1,
            nightly_rate: 100.0,
        });
        let mut early = invoice(InvoiceCategory::Hotel, d(2026, 5, 21));
        early.hotel_detail = Some(HotelDetail {
            check_in: Some(d(2026, 5, 18)),
            check_out: Some(d(2026, 5, 19)),
            nights: 1,
            nightly_rate: 100.0,
        });

        let results = vec![match_result(no_date, "no-check-in"), match_result(early, "check-in-05-18")];
        assert_eq!(
            order_tags(&results),
            vec!["check-in-05-18", "no-check-in"],
            "入住日期 05-18 应排在（缺入住日期、开票 05-20）之前"
        );
    }

    /// 市内交通：按最早一条行程的时间。
    #[test]
    fn city_transport_sorted_by_earliest_itinerary() {
        let itinerary = |date_time: &str| Itinerary {
            date_time: date_time.to_string(),
            provider: "滴滴".to_string(),
            pickup: "A".to_string(),
            dropoff: "B".to_string(),
            amount: 10.0,
            city: String::new(),
            incomplete_fields: vec![],
        row_pos: None,
        };

        let mut later = invoice(InvoiceCategory::CityTransport, d(2026, 5, 20));
        later.itineraries = vec![itinerary("05-19 10:00"), itinerary("05-19 08:00")];
        let mut earlier = invoice(InvoiceCategory::CityTransport, d(2026, 5, 20));
        earlier.itineraries = vec![itinerary("05-18 22:15")];

        let results = vec![match_result(later, "later"), match_result(earlier, "earlier")];
        assert_eq!(
            order_tags(&results),
            vec!["earlier", "later"],
            "市内交通按最早行程时间，行程时刻不参与跨票比较之外的判断"
        );
    }

    /// 业务日期和开票日期都不可用（虚拟发票 / 手动补录）时排在同类别最后。
    #[test]
    fn invoice_without_any_date_goes_last() {
        let unknown = invoice(InvoiceCategory::Hotel, NaiveDate::default());
        let known = invoice(InvoiceCategory::Hotel, d(2026, 5, 25));

        let results = vec![match_result(unknown, "no-date"), match_result(known, "dated")];
        assert_eq!(order_tags(&results), vec!["dated", "no-date"]);
    }

    /// 业务时间相同：保持调用方传入的顺序（稳定排序）。
    #[test]
    fn equal_time_keeps_input_order() {
        let a = invoice(InvoiceCategory::Meal, d(2026, 5, 17));
        let b = invoice(InvoiceCategory::Meal, d(2026, 5, 17));
        let results = vec![match_result(a, "first"), match_result(b, "second")];
        assert_eq!(order_tags(&results), vec!["first", "second"]);
    }

    /// 行程时间缺年份时用开票年份补全；带 `??` 的不完整时刻只按日期排序。
    #[test]
    fn incomplete_itinerary_time_is_tolerated() {
        assert_eq!(
            parse_date_time_text("04-22 21:30", Some(2026)),
            Some((d(2026, 4, 22), NaiveTime::from_hms_opt(21, 30, 0)))
        );
        assert_eq!(
            parse_date_time_text("2026-06-23 09:??", Some(2026)),
            Some((d(2026, 6, 23), None))
        );
        assert_eq!(parse_date_time_text("04-22 21:30", None), None);
        assert_eq!(parse_date_time_text("", Some(2026)), None);
        // `2026-04-22` 不能被 MM-DD 抢成 "26-04"
        assert_eq!(
            parse_date_time_text("2026-04-22 21:30", Some(2020)),
            Some((d(2026, 4, 22), NaiveTime::from_hms_opt(21, 30, 0)))
        );
    }
}
