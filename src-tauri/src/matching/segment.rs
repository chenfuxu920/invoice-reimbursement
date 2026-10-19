use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::models::invoice::{Invoice, InvoiceCategory};
use crate::models::match_result::MatchResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TripGroup {
    pub id: String,
    pub destination: String,
    pub travel_start: String,
    pub travel_end: String,
    pub ticket_ids: Vec<String>,
    pub invoice_ids: Vec<String>,
}

/// 未归入任何一趟出差的原因分类。
/// 界面按 code 归类、按 detail 展示具体事实（城市 / 日期），二者都不臆测未知的成因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnassignedReasonCode {
    /// 票据链没找到返程票，凑不成「出发地→目的地→出发地」的完整一趟
    NoReturnTicket,
    /// 指定出发城市分趟时，该票据的出发城市不是设定城市
    OriginMismatch,
    /// 票据既不从当前所在城市出发，也不是出发城市的出发票，链条断在这里
    ChainBroken,
    /// 出行 / 入住 / 开票日期不落在任何一趟的区间内
    DateOutOfRange,
    /// 市内交通日期命中某一趟，但打车城市不属于该趟票据链上的城市
    CityMismatch,
}

/// 单张发票未归趟的原因。detail 为可直接展示的中文说明。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnassignedReason {
    pub invoice_id: String,
    pub code: UnassignedReasonCode,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentResult {
    pub trips: Vec<TripGroup>,
    pub unassigned_ids: Vec<String>,
    /// 与 unassigned_ids 同序、同长度；界面用 id 取 reason，未命中时回落到兜底文案
    pub unassigned_reasons: Vec<UnassignedReason>,
}

#[derive(Debug, Clone)]
struct Ticket {
    invoice_id: String,
    departure: String,
    arrival: String,
    travel_date: NaiveDate,
}

/// 从已匹配发票中筛选票据（Train/Flight 且城市+出行日期齐全），按出行日期排序
fn collect_tickets(match_results: &[MatchResult]) -> Vec<Ticket> {
    let mut tickets: Vec<Ticket> = match_results
        .iter()
        .filter_map(|m| {
            let inv = &m.invoice;
            if inv.category != InvoiceCategory::Train && inv.category != InvoiceCategory::Flight {
                return None;
            }
            match (&inv.departure_city, &inv.arrival_city, inv.travel_date) {
                (Some(dep), Some(arr), Some(date)) => Some(Ticket {
                    invoice_id: inv.id.clone(),
                    departure: dep.clone(),
                    arrival: arr.clone(),
                    travel_date: date,
                }),
                _ => None,
            }
        })
        .collect();
    tickets.sort_by_key(|t| t.travel_date);
    tickets
}

fn fmt(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// 无 origin：首张票推断 origin，返程需「出发==frontier 且 到达==origin」（链式严格衔接）。
/// 链断时链上票据进待调整，断点票据作为下一趟第 1 程。
fn segment_auto(tickets: &[Ticket]) -> (Vec<TripGroup>, Vec<UnassignedReason>) {
    let mut trips = Vec::new();
    let mut unassigned = Vec::new();
    let mut i = 0;
    while i < tickets.len() {
        let t0 = &tickets[i];
        let origin = t0.departure.clone();
        let mut frontier = t0.arrival.clone();
        let mut chain: Vec<String> = vec![t0.invoice_id.clone()];
        let mut j = i + 1;
        let mut ret: Option<&Ticket> = None;
        while j < tickets.len() {
            let t = &tickets[j];
            if t.departure == frontier && t.arrival == origin {
                ret = Some(t);
                break;
            }
            if t.departure == frontier {
                chain.push(t.invoice_id.clone());
                frontier = t.arrival.clone();
                j += 1;
                continue;
            }
            break;
        }
        match ret {
            Some(r) => {
                chain.push(r.invoice_id.clone());
                trips.push(TripGroup {
                    id: format!("trip-{}", trips.len() + 1),
                    destination: r.departure.clone(),
                    travel_start: fmt(t0.travel_date),
                    travel_end: fmt(r.travel_date),
                    ticket_ids: chain.clone(),
                    invoice_ids: chain,
                });
                i = j + 1;
            }
            None => {
                // 链走到断点仍没回到出发城市 → 本趟不成立，整链进待调整
                let detail = format!("行程止于 {frontier}，未找到返回 {origin} 的票据");
                for id in chain {
                    unassigned.push(UnassignedReason {
                        invoice_id: id,
                        code: UnassignedReasonCode::NoReturnTicket,
                        detail: detail.clone(),
                    });
                }
                i = j;
            }
        }
    }
    (trips, unassigned)
}

/// 带 origin：去程=从 origin 出发，返程=到达 origin（出发城市不限），链式续程。
fn segment_with_origin(
    tickets: &[Ticket],
    origin: &str,
) -> (Vec<TripGroup>, Vec<UnassignedReason>) {
    let mut trips = Vec::new();
    let mut unassigned = Vec::new();
    let mut open: Option<(Vec<String>, String, NaiveDate)> = None; // (chain, frontier, start_date)
    for t in tickets {
        match &mut open {
            None => {
                if t.departure == origin {
                    open = Some((vec![t.invoice_id.clone()], t.arrival.clone(), t.travel_date));
                } else {
                    unassigned.push(UnassignedReason {
                        invoice_id: t.invoice_id.clone(),
                        code: UnassignedReasonCode::OriginMismatch,
                        detail: format!("出发城市为 {}，不是设定的 {origin}", t.departure),
                    });
                }
            }
            Some((chain, frontier, start_date)) => {
                if t.arrival == origin {
                    chain.push(t.invoice_id.clone());
                    trips.push(TripGroup {
                        id: format!("trip-{}", trips.len() + 1),
                        destination: t.departure.clone(),
                        travel_start: fmt(*start_date),
                        travel_end: fmt(t.travel_date),
                        ticket_ids: chain.clone(),
                        invoice_ids: std::mem::take(chain),
                    });
                    open = None;
                } else if t.departure == *frontier {
                    chain.push(t.invoice_id.clone());
                    frontier.clone_from(&t.arrival);
                } else if t.departure == origin {
                    // 上一条链还没回到出发城市就又来一张出发票：整链作废，重新起链
                    let detail = format!("行程止于 {frontier}，未找到返回 {origin} 的票据");
                    for id in chain.drain(..) {
                        unassigned.push(UnassignedReason {
                            invoice_id: id,
                            code: UnassignedReasonCode::NoReturnTicket,
                            detail: detail.clone(),
                        });
                    }
                    frontier.clone_from(&t.arrival);
                    chain.push(t.invoice_id.clone());
                    *start_date = t.travel_date;
                } else {
                    unassigned.push(UnassignedReason {
                        invoice_id: t.invoice_id.clone(),
                        code: UnassignedReasonCode::ChainBroken,
                        detail: format!(
                            "与上一程衔接不上：需从 {frontier} 出发，实际为 {}",
                            t.departure
                        ),
                    });
                }
            }
        }
    }
    if let Some((chain, frontier, _)) = open {
        let detail = format!("行程止于 {frontier}，未找到返回 {origin} 的票据");
        for id in chain {
            unassigned.push(UnassignedReason {
                invoice_id: id,
                code: UnassignedReasonCode::NoReturnTicket,
                detail: detail.clone(),
            });
        }
    }
    (trips, unassigned)
}

/// 非票据发票的候选归口日期：任一日期命中趟窗口即归入该趟
/// - Hotel：入住日（无则开票日）
/// - CityTransport：行程单所有行程的日期（含年-less "MM-DD HH:MM"，由 datetime_util 补当年；无行程则开票日）
/// - Toll：通行时间（无则开票日）
/// - 其他：开票日
fn candidate_dates(inv: &Invoice) -> Vec<NaiveDate> {
    match inv.category {
        InvoiceCategory::Hotel => inv
            .hotel_detail
            .as_ref()
            .and_then(|h| h.check_in)
            .map(|d| vec![d])
            .unwrap_or_else(|| vec![inv.date]),
        InvoiceCategory::CityTransport => {
            let ride_dates: Vec<NaiveDate> = inv
                .itineraries
                .iter()
                .filter_map(|it| {
                    crate::parser::datetime_util::parse_datetime(&it.date_time).map(|dt| dt.date())
                })
                .collect();
            if ride_dates.is_empty() {
                vec![inv.date]
            } else {
                ride_dates
            }
        }
        InvoiceCategory::Toll => inv
            .toll_travel_time
            .map(|t| vec![t.date()])
            .unwrap_or_else(|| vec![inv.date]),
        // 退票费：备注里若注明了原航班日期，按出行日期归趟——退票打款日往往不是飞行日
        InvoiceCategory::TicketChange => inv
            .travel_date
            .map(|d| vec![d])
            .unwrap_or_else(|| vec![inv.date]),
        _ => vec![inv.date],
    }
}

/// 市内交通发票的打车城市是否命中趟有效城市。
/// 城市信号来源：销售方/项目/备注 + 各行程上下车点 + 行程单"城市"列（子串匹配，容忍"武汉市"等噪声）。
/// 无行程（无城市信息）时无法判断 → 放行按日期归入（兜底）。
fn city_matches_trip(inv: &Invoice, trip_cities: &HashSet<String>) -> bool {
    if trip_cities.is_empty() || inv.itineraries.is_empty() {
        return true;
    }
    let haystacks: Vec<String> = std::iter::once(inv.seller_name.clone())
        .chain(std::iter::once(inv.item_name.clone()))
        .chain(std::iter::once(inv.remarks.clone()))
        .chain(
            inv.itineraries
                .iter()
                .flat_map(|it| [it.pickup.clone(), it.dropoff.clone(), it.city.clone()]),
        )
        .collect();
    trip_cities
        .iter()
        .any(|c| haystacks.iter().any(|h| h.contains(c.as_str())))
}

/// 非票据发票未归趟时的日期说明：写清发票自身的日期事实与落空原因。
/// 完全没有趟次时说明"还没有可归入的趟"，避免"不在任何区间内"在零区间时读作空话。
fn date_range_detail(inv: &Invoice, dates: &[NaiveDate], no_trips: bool) -> String {
    // 名词必须与 candidate_dates 实际取的日期对齐：酒店按入住日、市内交通按打车日、
    // 高速按通行日、退改签按备注里的原航班日；取不到对应日期才回落到开票日期。
    // 否则会出现"原航班日 2026-05-20，写作开票日期"这种指错日期的说明。
    let noun = match inv.category {
        InvoiceCategory::Hotel => "入住日期",
        InvoiceCategory::CityTransport => "打车日期",
        InvoiceCategory::Toll => "通行日期",
        // 退改签有 travel_date 时归趟用的是原航班日期（见 candidate_dates），名词要跟着换
        InvoiceCategory::TicketChange if inv.travel_date.is_some() => "原航班日期",
        _ => "开票日期",
    };
    let mut sorted = dates.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let range = match (sorted.first(), sorted.last()) {
        (Some(a), Some(b)) if a != b => format!("{}~{}", fmt(*a), fmt(*b)),
        (Some(a), _) => fmt(*a),
        _ => "未知".to_string(),
    };
    if no_trips {
        format!("{noun} {range}，当前还没有任何一趟出差可归入")
    } else {
        format!("{noun} {range}，不在任何一趟出差区间内")
    }
}

/// 非票据发票按日期落入趟窗口 [start, end]：候选日期任一命中即归入，跨窗口取最早开始；
/// 全部在窗口外进待调整。
/// 市内交通（滴滴/高德等）额外要求打车城市 ∈ 该趟票据链城市，否则剔除进待调整。
/// 三字段齐全的票据（在 ticket_ids 中）只随链归属，绝不按窗口归入；
/// 缺字段的 Train/Flight（未被收集为票据）与普通发票一样按窗口归入。
fn assign_by_date(
    match_results: &[MatchResult],
    tickets: &[Ticket],
    trips: &mut [TripGroup],
    unassigned: &mut Vec<UnassignedReason>,
) {
    let ticket_ids: HashSet<&str> = tickets.iter().map(|t| t.invoice_id.as_str()).collect();
    let windows: Vec<(NaiveDate, NaiveDate)> = trips
        .iter()
        .map(|t| {
            (
                NaiveDate::parse_from_str(&t.travel_start, "%Y-%m-%d").unwrap_or_default(),
                NaiveDate::parse_from_str(&t.travel_end, "%Y-%m-%d").unwrap_or_default(),
            )
        })
        .collect();

    // 每趟有效城市 = 票据链上所有出发/到达城市（如 长沙→武汉→北京→长沙 → {长沙,武汉,北京}）
    let ticket_by_id: HashMap<&str, &Ticket> =
        tickets.iter().map(|t| (t.invoice_id.as_str(), t)).collect();
    let trip_cities: Vec<HashSet<String>> = trips
        .iter()
        .map(|trip| {
            trip.ticket_ids
                .iter()
                .filter_map(|id| ticket_by_id.get(id.as_str()))
                .flat_map(|t| [t.departure.clone(), t.arrival.clone()])
                .collect()
        })
        .collect();

    let mut assigned: HashMap<&str, usize> = HashMap::new();
    // 票据阶段已产出的理由先占位：按日期归入失败时保留原始原因，不被覆盖
    let mut reasons: HashMap<String, UnassignedReason> = unassigned
        .iter()
        .map(|r| (r.invoice_id.clone(), r.clone()))
        .collect();

    for m in match_results {
        let inv = &m.invoice;
        if ticket_ids.contains(inv.id.as_str()) {
            continue;
        }
        let dates = candidate_dates(inv);
        let mut best: Option<usize> = None;
        // 日期命中但被城市规则剔除的趟：说明"有趟接得上，是城市对不上"
        let mut city_blocked: Option<usize> = None;
        for (i, (s, e)) in windows.iter().enumerate() {
            if dates.iter().any(|d| *d >= *s && *d <= *e) {
                if inv.category == InvoiceCategory::CityTransport
                    && !city_matches_trip(inv, &trip_cities[i])
                {
                    city_blocked = city_blocked.or(Some(i));
                    continue;
                }
                match best {
                    None => best = Some(i),
                    Some(b) if windows[i].0 < windows[b].0 => best = Some(i),
                    _ => {}
                }
            }
        }
        match best {
            Some(i) => {
                assigned.insert(inv.id.as_str(), i);
            }
            None => {
                let reason = match city_blocked {
                    Some(i) => {
                        let dest = &trips[i].destination;
                        let label = if dest.is_empty() { "该趟" } else { &format!("「{dest}」这趟") };
                        UnassignedReason {
                            invoice_id: inv.id.clone(),
                            code: UnassignedReasonCode::CityMismatch,
                            detail: format!("打车城市不属于{label}出差的城市"),
                        }
                    }
                    None => UnassignedReason {
                        invoice_id: inv.id.clone(),
                        code: UnassignedReasonCode::DateOutOfRange,
                        detail: date_range_detail(inv, &dates, windows.is_empty()),
                    },
                };
                reasons.insert(inv.id.clone(), reason);
            }
        }
    }

    for (id, ti) in assigned {
        trips[ti].invoice_ids.push(id.to_string());
    }
    for trip in trips.iter_mut() {
        trip.invoice_ids.sort();
    }
    // HashMap 迭代无序，按发票 id 排一次，保证输出稳定（界面顺序与测试都依赖它）
    let mut out: Vec<UnassignedReason> = reasons.into_values().collect();
    out.sort_by(|a, b| a.invoice_id.cmp(&b.invoice_id));
    *unassigned = out;
}

/// 主入口：origin 为 None 时自动分趟，Some 时以指定出发城市全量重分
pub fn segment_trips(match_results: &[MatchResult], origin: Option<&str>) -> SegmentResult {
    let tickets = collect_tickets(match_results);
    let (mut trips, mut unassigned) = match origin {
        Some(o) => segment_with_origin(&tickets, o),
        None => segment_auto(&tickets),
    };
    assign_by_date(match_results, &tickets, &mut trips, &mut unassigned);
    unassigned.sort_by(|a, b| a.invoice_id.cmp(&b.invoice_id));
    SegmentResult {
        unassigned_ids: unassigned.iter().map(|r| r.invoice_id.clone()).collect(),
        trips,
        unassigned_reasons: unassigned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::invoice::{HotelDetail, InvoiceSource};
    use crate::models::match_result::MatchType;
    use chrono::{Datelike, NaiveDateTime};

    fn inv(id: &str, cat: InvoiceCategory, date: &str) -> Invoice {
        Invoice {
            water_bills: Vec::new(),
            id: id.to_string(),
            invoice_number: String::new(),
            amount: 100.0,
            seller_name: String::new(),
            item_name: String::new(),
            date: NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap(),
            travel_date: None,
            category: cat,
            source: InvoiceSource::Manual,
            itineraries: vec![],
            itinerary_file: None,
            remarks: String::new(),
            hotel_detail: None,
            departure_city: None,
            arrival_city: None,
            toll_travel_time: None,
            travel_time: None,
        }
    }

    fn ticket(id: &str, dep: &str, arr: &str, travel_date: &str) -> Invoice {
        let mut i = inv(id, InvoiceCategory::Train, travel_date);
        i.travel_date = NaiveDate::parse_from_str(travel_date, "%Y-%m-%d").ok();
        i.departure_city = Some(dep.to_string());
        i.arrival_city = Some(arr.to_string());
        i
    }

    fn flight(id: &str, dep: &str, arr: &str, travel_date: &str) -> Invoice {
        let mut i = inv(id, InvoiceCategory::Flight, travel_date);
        i.travel_date = NaiveDate::parse_from_str(travel_date, "%Y-%m-%d").ok();
        i.departure_city = Some(dep.to_string());
        i.arrival_city = Some(arr.to_string());
        i
    }

    fn mr(invoice: Invoice) -> MatchResult {
        MatchResult {
            invoice_id: invoice.id.clone(),
            invoice,
            payment_ids: vec![],
            payments: vec![],
            match_type: MatchType::Unmatched,
            confidence: 1.0,
            amount_diff: 0.0,
            itinerary_payment_pairs: vec![],
            shared_payment_ids: vec![],
            shared_from_invoice_id: None,
        }
    }

    #[test]
    fn test_auto_simple_round_trip() {
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        let t = &seg.trips[0];
        assert_eq!(t.destination, "上海");
        assert_eq!(t.travel_start, "2026-05-20");
        assert_eq!(t.travel_end, "2026-05-22");
        assert_eq!(t.ticket_ids, vec!["t1".to_string(), "t2".to_string()]);
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_chain_round_trip() {
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        let t = &seg.trips[0];
        assert_eq!(t.destination, "北京");
        assert_eq!(t.travel_start, "2026-05-20");
        assert_eq!(t.travel_end, "2026-05-23");
        assert_eq!(
            t.ticket_ids,
            vec!["t1".to_string(), "t2".to_string(), "t3".to_string()]
        );
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_multiple_trips() {
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ticket("t3", "长沙", "成都", "2026-06-10")),
            mr(ticket("t4", "成都", "长沙", "2026-06-12")),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 2);
        assert_eq!(seg.trips[0].destination, "上海");
        assert_eq!(seg.trips[1].destination, "成都");
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_one_way_goes_unassigned() {
        let results = vec![mr(ticket("t1", "长沙", "上海", "2026-05-20"))];
        let seg = segment_trips(&results, None);
        assert!(seg.trips.is_empty());
        assert_eq!(seg.unassigned_ids, vec!["t1".to_string()]);
    }

    #[test]
    fn test_auto_broken_chain_unassigned() {
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "北京", "长沙", "2026-05-23")),
        ];
        let seg = segment_trips(&results, None);
        assert!(seg.trips.is_empty());
        assert_eq!(seg.unassigned_ids, vec!["t1".to_string(), "t2".to_string()]);
    }

    #[test]
    fn test_auto_window_assignment() {
        let mut hotel = inv("h1", InvoiceCategory::Hotel, "2026-05-21");
        hotel.hotel_detail = Some(HotelDetail {
            check_in: Some(NaiveDate::parse_from_str("2026-05-20", "%Y-%m-%d").unwrap()),
            check_out: None,
            nights: 1,
            nightly_rate: 300.0,
        });
        let mut meal = inv("m1", InvoiceCategory::Meal, "2026-05-21");
        meal.date = NaiveDate::parse_from_str("2026-05-21", "%Y-%m-%d").unwrap();
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(hotel),
            mr(meal),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        let mut ids = seg.trips[0].invoice_ids.clone();
        ids.sort();
        assert_eq!(
            ids,
            vec![
                "h1".to_string(),
                "m1".to_string(),
                "t1".to_string(),
                "t2".to_string()
            ]
        );
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_meal_outside_window_unassigned() {
        let mut meal = inv("m1", InvoiceCategory::Meal, "2026-06-10");
        meal.date = NaiveDate::parse_from_str("2026-06-10", "%Y-%m-%d").unwrap();
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(meal),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.unassigned_ids, vec!["m1".to_string()]);
    }

    #[test]
    fn test_origin_pairs_broken_chain() {
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "北京", "长沙", "2026-05-23")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        assert_eq!(seg.trips.len(), 1);
        let t = &seg.trips[0];
        assert_eq!(t.destination, "北京");
        assert_eq!(t.travel_start, "2026-05-20");
        assert_eq!(t.travel_end, "2026-05-23");
        assert_eq!(t.ticket_ids, vec!["t1".to_string(), "t2".to_string()]);
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_origin_chain_round_trip() {
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.trips[0].destination, "北京");
        assert_eq!(
            seg.trips[0].ticket_ids,
            vec!["t1".to_string(), "t2".to_string(), "t3".to_string()]
        );
    }

    #[test]
    fn test_origin_first_ticket_not_from_origin() {
        let results = vec![
            mr(ticket("t1", "北京", "长沙", "2026-05-20")),
            mr(ticket("t2", "长沙", "上海", "2026-05-22")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        assert!(seg.trips.is_empty());
        assert_eq!(seg.unassigned_ids, vec!["t1".to_string(), "t2".to_string()]);
    }

    #[test]
    fn test_origin_new_outbound_closes_incomplete() {
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "长沙", "北京", "2026-05-25")),
            mr(ticket("t3", "北京", "长沙", "2026-05-27")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(
            seg.trips[0].ticket_ids,
            vec!["t2".to_string(), "t3".to_string()]
        );
        assert_eq!(seg.unassigned_ids, vec!["t1".to_string()]);
    }

    #[test]
    fn test_origin_foreign_ticket_in_window_unassigned() {
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "苏州", "上海", "2026-05-21")),
            mr(ticket("t3", "上海", "长沙", "2026-05-22")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(
            seg.trips[0].ticket_ids,
            vec!["t1".to_string(), "t3".to_string()]
        );
        assert_eq!(seg.unassigned_ids, vec!["t2".to_string()]);
    }

    #[test]
    fn test_auto_city_transport_uses_itinerary_date() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-05-21");
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            city: String::new(),
            date_time: "2026-05-20 08:30".to_string(),
            provider: "滴滴".to_string(),
            pickup: "长沙站".to_string(),
            dropoff: "国贸".to_string(),
            amount: 35.0,
            incomplete_fields: vec![],
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 3);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 回归：行程单时间可能是年-less 格式（"04-25 08:48"），旧实现按 "%Y-%m-%d"
    // 解析失败 → 回退开票日期（行程之后）→ 滴滴落不进趟窗口
    #[test]
    fn test_auto_city_transport_yearless_itinerary_date() {
        let year = chrono::Local::now().year();
        let y = year.to_string();
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            city: String::new(),
            date_time: "04-25 08:48".to_string(),
            provider: "滴滴".to_string(),
            pickup: "长沙站".to_string(),
            dropoff: "国贸".to_string(),
            amount: 35.0,
            incomplete_fields: vec![],
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", &format!("{y}-04-25"))),
            mr(ticket("t2", "上海", "长沙", &format!("{y}-04-27"))),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 3);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 回归：滴滴发票多条行程跨多天，首条行程在窗口外、后续行程在窗口内 → 仍应归入
    #[test]
    fn test_auto_city_transport_uses_any_itinerary_date() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![
            crate::models::invoice::Itinerary {
                city: String::new(),
                date_time: "2026-06-01 08:00".to_string(),
                provider: "滴滴".to_string(),
                pickup: "杭州站".to_string(),
                dropoff: "B".to_string(),
                amount: 30.0,
                incomplete_fields: vec![],
            row_pos: None,
            },
            crate::models::invoice::Itinerary {
                city: String::new(),
                date_time: "2026-05-21 09:00".to_string(),
                provider: "滴滴".to_string(),
                pickup: "上海站".to_string(),
                dropoff: "D".to_string(),
                amount: 40.0,
                incomplete_fields: vec![],
            row_pos: None,
            },
        ];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 3);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 退票费按备注里的原航班日期归趟，而不是按开票日期
    // 场景：5/20 飞长沙→上海，退票 5/23 打款开票；出行日期 5/20 才在趟窗口内
    #[test]
    fn test_ticket_change_uses_travel_date_not_invoice_date() {
        let mut refund = inv("r1", InvoiceCategory::TicketChange, "2026-05-23");
        refund.travel_date = NaiveDate::parse_from_str("2026-05-20", "%Y-%m-%d").ok();
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(refund),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert!(seg.unassigned_ids.is_empty(), "退票费应按出行日期归入该趟");
        assert!(seg.trips[0].invoice_ids.contains(&"r1".to_string()));
    }

    // 回归：退票费没有 travel_date（备注里没航班）→ 仍按开票日期，落在窗口外则进待调整
    #[test]
    fn test_ticket_change_without_travel_date_falls_back_to_invoice_date() {
        let refund = inv("r1", InvoiceCategory::TicketChange, "2026-06-10");
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(refund),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.unassigned_ids, vec!["r1".to_string()]);
    }

    // 退票费不能当作出程票参与分趟链：它没有"到达城市"可推进 frontier
    #[test]
    fn test_ticket_change_not_used_as_segment_ticket() {
        let mut refund = inv("r1", InvoiceCategory::TicketChange, "2026-05-20");
        refund.travel_date = NaiveDate::parse_from_str("2026-05-20", "%Y-%m-%d").ok();
        refund.departure_city = Some("长沙".to_string());
        refund.arrival_city = Some("上海".to_string());
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(refund),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        // 票据链只有 t1/t2，退票费走日期归入而非成为票
        assert_eq!(seg.trips[0].ticket_ids, vec!["t1".to_string(), "t2".to_string()]);
    }

    // 滴滴全部行程都在所有趟窗口外 → 待调整
    #[test]
    fn test_auto_city_transport_outside_windows_unassigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            city: String::new(),
            date_time: "2026-06-10 08:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "A".to_string(),
            dropoff: "B".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.unassigned_ids, vec!["c1".to_string()]);
    }

    // 回归：滴滴行程单有"城市"信息（上下车点/销售方含城市名），
    // 城市不在该趟票据链城市内 → 即使日期在窗口内也剔除（进待调整）
    #[test]
    fn test_auto_city_transport_wrong_city_unassigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            city: String::new(),
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "武汉站".to_string(),
            dropoff: "江汉路".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.unassigned_ids, vec!["c1".to_string()]);
    }

    // 城市命中（上下车点含链上城市）且日期在窗口内 → 归入
    #[test]
    fn test_auto_city_transport_matching_city_assigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            city: String::new(),
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "上海虹桥站".to_string(),
            dropoff: "人民广场".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 3);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 长出差链：长沙→武汉→北京，武汉的滴滴发票应归入该趟（武汉为链上城市）
    #[test]
    fn test_auto_city_transport_chain_city_assigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "武汉站".to_string(),
            dropoff: "光谷".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
            city: String::new(),
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 4);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 行程单"城市"列：城市列命中趟城市 → 即使上下车点为纯地名也归入
    #[test]
    fn test_city_column_matching_assigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "江汉路".to_string(),
            dropoff: "光谷".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
            city: "武汉".to_string(),
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 4);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // 行程单"城市"列：城市列不匹配该趟 → 剔除进待调整
    #[test]
    fn test_city_column_mismatch_unassigned() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "人民广场".to_string(),
            dropoff: "外滩".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
            city: "上海".to_string(),
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert_eq!(seg.unassigned_ids, vec!["c1".to_string()]);
    }

    // 回归：城市列值含噪声（如"武汉市"）时，若子串含趟城市仍应归入（不得整单剔除）
    #[test]
    fn test_city_column_noisy_value_still_matches() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-06-10");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "江汉路".to_string(),
            dropoff: "光谷".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
            city: "武汉市".to_string(),
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "武汉", "北京", "2026-05-21")),
            mr(flight("t3", "北京", "长沙", "2026-05-23")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips[0].invoice_ids.len(), 4);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_empty_input() {
        let seg = segment_trips(&[], None);
        assert!(seg.trips.is_empty());
        assert!(seg.unassigned_ids.is_empty());

        let seg = segment_trips(&[], Some("长沙"));
        assert!(seg.trips.is_empty());
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_toll_uses_travel_time() {
        let mut toll = inv("f1", InvoiceCategory::Toll, "2026-05-25");
        toll.toll_travel_time = Some(
            NaiveDateTime::parse_from_str("2026-05-21 10:06:04", "%Y-%m-%d %H:%M:%S").unwrap(),
        );
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(toll),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "f1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_city_transport_fallback_to_invoice_date() {
        let ct = inv("c1", InvoiceCategory::CityTransport, "2026-05-21");
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "c1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    #[test]
    fn test_auto_hotel_fallback_to_invoice_date() {
        let hotel = inv("h1", InvoiceCategory::Hotel, "2026-05-21");
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(hotel),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.trips.len(), 1);
        assert!(seg.trips[0].invoice_ids.iter().any(|id| id == "h1"));
        assert!(seg.unassigned_ids.is_empty());
    }

    // ── 未归趟原因：每张待调整发票都应给出可展示的具体原因 ──

    /// 便于断言：取某张发票的原因
    fn reason_of<'a>(seg: &'a SegmentResult, id: &str) -> &'a UnassignedReason {
        seg.unassigned_reasons
            .iter()
            .find(|r| r.invoice_id == id)
            .unwrap_or_else(|| panic!("缺少 {id} 的未归趟原因"))
    }

    #[test]
    fn test_reason_ids_align_with_unassigned_ids() {
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(inv("m1", InvoiceCategory::Meal, "2026-07-01")),
        ];
        let seg = segment_trips(&results, None);
        assert_eq!(seg.unassigned_ids, vec!["m1".to_string()]);
        // 界面按 unassigned_ids 取原因，两者必须一一对应且同序
        assert_eq!(
            seg.unassigned_reasons
                .iter()
                .map(|r| r.invoice_id.clone())
                .collect::<Vec<_>>(),
            seg.unassigned_ids
        );
    }

    #[test]
    fn test_reason_date_out_of_range_names_the_date() {
        let meal = inv("m1", InvoiceCategory::Meal, "2026-07-01");
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(meal),
        ];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "m1");
        assert_eq!(r.code, UnassignedReasonCode::DateOutOfRange);
        assert!(r.detail.contains("2026-07-01"), "详情应点明日期: {}", r.detail);
        assert!(r.detail.contains("不在任何一趟出差区间内"), "详情应说明落空原因: {}", r.detail);
    }

    #[test]
    fn test_reason_uses_category_specific_date_noun() {
        let mut hotel = inv("h1", InvoiceCategory::Hotel, "2026-07-01");
        hotel.hotel_detail = Some(HotelDetail {
            check_in: NaiveDate::parse_from_str("2026-07-02", "%Y-%m-%d").ok(),
            check_out: NaiveDate::parse_from_str("2026-07-03", "%Y-%m-%d").ok(),
            nights: 1,
            nightly_rate: 100.0,
        });
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(hotel),
        ];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "h1");
        // 酒店按入住日判定，理由里应写"入住日期 2026-07-02"而非开票日期
        assert!(r.detail.starts_with("入住日期 2026-07-02"), "详情: {}", r.detail);
    }

    // 退改签按备注里的原航班日期判定，理由里应写"原航班日期"而非"开票日期"
    #[test]
    fn test_reason_ticket_change_names_original_flight_date() {
        let mut refund = inv("r1", InvoiceCategory::TicketChange, "2026-05-23");
        refund.travel_date = NaiveDate::parse_from_str("2026-05-20", "%Y-%m-%d").ok();
        // 趟窗口挪到 6 月，让原航班日 5/20 也落在窗口外，才拿得到 DateOutOfRange 理由
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-06-10")),
            mr(ticket("t2", "上海", "长沙", "2026-06-12")),
            mr(refund),
        ];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "r1");
        assert_eq!(r.code, UnassignedReasonCode::DateOutOfRange);
        // 归趟用的是原航班日 5/20，理由也得指 5/20、写"原航班日期"，
        // 写成"开票日期 2026-05-23"既指错日期也与判定依据不符
        assert!(r.detail.starts_with("原航班日期 2026-05-20"), "详情: {}", r.detail);
        assert!(!r.detail.contains("开票日期"), "不应提及开票日期: {}", r.detail);
    }

    // 回归：退改签没解析出原航班日期 → 归趟本就退回开票日期，名词也应是开票日期
    #[test]
    fn test_reason_ticket_change_without_travel_date_says_invoice_date() {
        let refund = inv("r1", InvoiceCategory::TicketChange, "2026-05-23");
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-06-10")),
            mr(ticket("t2", "上海", "长沙", "2026-06-12")),
            mr(refund),
        ];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "r1");
        assert!(r.detail.starts_with("开票日期 2026-05-23"), "详情: {}", r.detail);
    }

    #[test]
    fn test_reason_city_transport_names_the_trip() {
        let mut ct = inv("c1", InvoiceCategory::CityTransport, "2026-05-21");
        ct.seller_name = "滴滴出行".to_string();
        ct.itineraries = vec![crate::models::invoice::Itinerary {
            date_time: "2026-05-21 09:00".to_string(),
            provider: "滴滴".to_string(),
            pickup: "西湖区".to_string(),
            dropoff: "滨江".to_string(),
            amount: 30.0,
            incomplete_fields: vec![],
            city: "杭州市".to_string(),
        row_pos: None,
        }];
        let results = vec![
            mr(ticket("t1", "长沙", "上海", "2026-05-20")),
            mr(ticket("t2", "上海", "长沙", "2026-05-22")),
            mr(ct),
        ];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "c1");
        // 日期能接上、但打车城市不在这趟链上 → 理由须区分于"日期不符"
        assert_eq!(r.code, UnassignedReasonCode::CityMismatch);
        assert!(r.detail.contains("上海"), "理由应指出是哪一趟: {}", r.detail);
    }

    #[test]
    fn test_reason_no_return_ticket() {
        let results = vec![mr(ticket("t1", "长沙", "武汉", "2026-05-20"))];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "t1");
        assert_eq!(r.code, UnassignedReasonCode::NoReturnTicket);
        assert!(r.detail.contains("武汉") && r.detail.contains("长沙"), "详情: {}", r.detail);
    }

    #[test]
    fn test_reason_origin_mismatch() {
        // 设定出发城市为长沙：北京出发的票无法参与分趟；长沙出发的去程缺返程
        let results = vec![
            mr(ticket("t1", "北京", "长沙", "2026-05-20")),
            mr(ticket("t2", "长沙", "北京", "2026-05-22")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        let r1 = reason_of(&seg, "t1");
        assert_eq!(r1.code, UnassignedReasonCode::OriginMismatch);
        assert!(r1.detail.contains("长沙"), "详情: {}", r1.detail);
        assert_eq!(reason_of(&seg, "t2").code, UnassignedReasonCode::NoReturnTicket);
    }

    #[test]
    fn test_reason_chain_broken() {
        // 长沙→武汉 开了链，下一张既不从武汉出发、也不是返长沙 → 断链
        let results = vec![
            mr(ticket("t1", "长沙", "武汉", "2026-05-20")),
            mr(ticket("t2", "上海", "广州", "2026-05-21")),
        ];
        let seg = segment_trips(&results, Some("长沙"));
        let r = reason_of(&seg, "t2");
        assert_eq!(r.code, UnassignedReasonCode::ChainBroken);
        assert!(r.detail.contains("武汉"), "理由应说明期望的衔接点: {}", r.detail);
    }

    #[test]
    fn test_reason_no_trips_yet() {
        // 无任何票据 → 无趟次可归；理由不应说成"不在区间内"
        let results = vec![mr(inv("m1", InvoiceCategory::Meal, "2026-05-21"))];
        let seg = segment_trips(&results, None);
        let r = reason_of(&seg, "m1");
        assert_eq!(r.code, UnassignedReasonCode::DateOutOfRange);
        assert!(r.detail.contains("还没有任何一趟出差可归入"), "详情: {}", r.detail);
    }
}
