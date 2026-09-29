//! 水单 ↔ 住宿发票匹配单测。
//!
//! 用真实数据形状：成都 2026-08/09 连住 11 晚，发票一天一开，
//! 三张有水单（08-30~09-01 / 09-01~09-04 / 09-04~09-11），
//! 五张没水单。相邻区间首尾相接，是这套匹配最容易被做错的地方。
use super::*;
use crate::models::invoice::{HotelDetail, InvoiceCategory, InvoiceSource};
use chrono::NaiveDate;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").expect("日期")
}

fn hotel_invoice(id: &str, amount: f64, check_in: &str, check_out: &str) -> Invoice {
    let ci = d(check_in);
    let co = d(check_out);
    let nights = (co - ci).num_days() as usize;
    Invoice {
        id: id.to_string(),
        invoice_number: format!("INV-{}", id),
        amount,
        seller_name: "四川景澜酒店管理有限公司".to_string(),
        item_name: "生产生活服务".to_string(),
        date: d("2026-09-28"),
        travel_date: None,
        travel_time: None,
        category: InvoiceCategory::Hotel,
        source: InvoiceSource::Pdf(format!("{}.pdf", id)),
        itineraries: vec![],
        itinerary_file: None,
        water_bills: Vec::new(),
        remarks: String::new(),
        hotel_detail: Some(HotelDetail {
            check_in: Some(ci),
            check_out: Some(co),
            nights,
            nightly_rate: amount / nights.max(1) as f64,
        }),
        departure_city: None,
        arrival_city: None,
        toll_travel_time: None,
    }
}

fn bill(id: &str, amount: f64, check_in: &str, check_out: &str) -> WaterBill {
    WaterBill {
        id: id.to_string(),
        path: format!("C:/tmp/{}.jpg", id),
        name: format!("{}.jpg", id),
        hotel_name: Some("成都景澜美居酒店".to_string()),
        guest_name: Some("陈福旭".to_string()),
        room_number: Some("2306".to_string()),
        check_in: Some(d(check_in)),
        check_out: Some(d(check_out)),
        nights: Some((d(check_out) - d(check_in)).num_days() as usize),
        total_amount: Some(amount),
        date_source: Default::default(),
        confidence: 0.9,
        matched_invoice_id: None,
        match_level: WaterBillMatchLevel::None,
        match_reason: None,
        error: None,
    }
}

/// 真实数据集：8 张住宿发票，3 张有水单
fn fixture() -> (Vec<Invoice>, Vec<WaterBill>) {
    let invoices = vec![
        hotel_invoice("h1", 2364.0, "2026-08-16", "2026-08-22"),
        hotel_invoice("h2", 2195.0, "2026-08-22", "2026-08-28"),
        hotel_invoice("h3", 313.0, "2026-09-11", "2026-09-12"),
        hotel_invoice("h4", 2214.0, "2026-09-12", "2026-09-18"),
        hotel_invoice("h5", 2218.0, "2026-09-18", "2026-09-24"),
        hotel_invoice("h6", 2584.0, "2026-09-04", "2026-09-11"),
        hotel_invoice("h7", 858.0, "2026-09-01", "2026-09-04"),
        hotel_invoice("h8", 738.0, "2026-08-30", "2026-09-01"),
    ];
    let bills = vec![
        bill("w1", 2584.0, "2026-09-04", "2026-09-11"),
        bill("w2", 858.0, "2026-09-01", "2026-09-04"),
        bill("w3", 738.0, "2026-08-30", "2026-09-01"),
    ];
    (invoices, bills)
}

#[test]
fn matches_all_three_real_water_bills_to_correct_invoices() {
    let (invoices, mut bills) = fixture();
    let auto = match_water_bills(&mut bills, &invoices);
    assert_eq!(auto.len(), 3, "三张水单都应达到自动绑定强度");
    assert_eq!(bills[0].matched_invoice_id.as_deref(), Some("h6"));
    assert_eq!(bills[1].matched_invoice_id.as_deref(), Some("h7"));
    assert_eq!(bills[2].matched_invoice_id.as_deref(), Some("h8"));
    for b in &bills {
        assert_eq!(b.match_level, WaterBillMatchLevel::ExactDateAndAmount);
        let reason = b.match_reason.clone().unwrap();
        // 依据只讲判据，不重复界面上已有的日期/金额明细
        assert!(reason.contains("区间完全一致"), "依据要写明日期判据：{}", reason);
        assert!(reason.contains("相符"), "依据要写明金额校验：{}", reason);
        assert!(!reason.contains("水单 09"), "不该把日期抄一遍：{}", reason);
    }
}

/// 相邻区间：09-01 既是上一张的离店也是下一张的入住。
/// 若退化成「重叠即匹配」，w2/w3 会互相抢对方的发票。
#[test]
fn adjacent_ranges_do_not_cross_bind() {
    let (invoices, mut bills) = fixture();
    match_water_bills(&mut bills, &invoices);
    let map: Vec<(&str, Option<String>)> = bills
        .iter()
        .map(|b| (b.id.as_str(), b.matched_invoice_id.clone()))
        .collect();
    assert_eq!(
        map,
        vec![
            ("w1", Some("h6".to_string())),
            ("w2", Some("h7".to_string())),
            ("w3", Some("h8".to_string())),
        ]
    );
}

#[test]
fn exact_date_without_amount_match_still_auto_binds() {
    let invoices = vec![hotel_invoice("h1", 999.0, "2026-09-01", "2026-09-04")];
    let mut bills = vec![bill("w1", 858.0, "2026-09-01", "2026-09-04")];
    let auto = match_water_bills(&mut bills, &invoices);
    assert_eq!(bills[0].match_level, WaterBillMatchLevel::ExactDate);
    assert_eq!(auto, vec![0], "日期完全一致即可自动绑定，金额差异只记在依据里");
    assert!(bills[0].match_reason.as_ref().unwrap().contains("金额不符"));
}

/// 只有「日期重叠」不够——必须人工确认
#[test]
fn overlap_alone_does_not_auto_bind() {
    let invoices = vec![hotel_invoice("h1", 5000.0, "2026-09-02", "2026-09-08")];
    let mut bills = vec![bill("w1", 999.0, "2026-09-01", "2026-09-04")];
    let auto = match_water_bills(&mut bills, &invoices);
    assert_eq!(bills[0].match_level, WaterBillMatchLevel::Overlap);
    assert!(auto.is_empty(), "重叠且金额不符，不应自动绑定");
    assert_eq!(bills[0].matched_invoice_id.as_deref(), Some("h1"), "仍作为候选展示");
}

/// 水单没识别出日期时只信金额
#[test]
fn amount_only_match_when_dates_missing() {
    let invoices = vec![
        hotel_invoice("h1", 736.5, "2026-08-30", "2026-09-01"),
        hotel_invoice("h2", 858.0, "2026-09-01", "2026-09-04"),
    ];
    let mut b = bill("w1", 858.0, "2026-09-01", "2026-09-04");
    b.check_in = None;
    b.check_out = None;
    b.nights = None;
    let mut bills = vec![b];
    let auto = match_water_bills(&mut bills, &invoices);
    assert_eq!(bills[0].matched_invoice_id.as_deref(), Some("h2"));
    assert_eq!(bills[0].match_level, WaterBillMatchLevel::AmountOnly);
    assert_eq!(auto, vec![0]);
}

#[test]
fn one_invoice_takes_at_most_one_water_bill() {
    // 两张同区间水单抢同一张发票：只有第一张拿到，其余退回未匹配
    let invoices = vec![hotel_invoice("h1", 858.0, "2026-09-01", "2026-09-04")];
    let mut bills = vec![
        bill("w1", 858.0, "2026-09-01", "2026-09-04"),
        bill("w2", 858.0, "2026-09-01", "2026-09-04"),
    ];
    match_water_bills(&mut bills, &invoices);
    assert_eq!(bills[0].matched_invoice_id.as_deref(), Some("h1"));
    assert!(bills[1].matched_invoice_id.is_none());
    assert!(bills[1].match_reason.as_ref().unwrap().contains("没有住宿发票"));
}

#[test]
fn manual_assignment_is_preserved_and_blocks_others() {
    let (invoices, mut bills) = fixture();
    // 用户手动把 w1 指给了 h1（区间完全不同），自动匹配不得覆盖
    bills[0].matched_invoice_id = Some("h1".to_string());
    let auto = match_water_bills(&mut bills, &invoices);
    assert_eq!(bills[0].matched_invoice_id.as_deref(), Some("h1"));
    assert!(!auto.contains(&0), "人工指定的绑定不算自动绑定结果");
    // h1 被占用后不再参与其余水单的候选
    assert_eq!(bills[1].matched_invoice_id.as_deref(), Some("h7"));
    assert_eq!(bills[2].matched_invoice_id.as_deref(), Some("h8"));
}

#[test]
fn skips_non_hotel_invoices() {
    let mut train = hotel_invoice("t1", 858.0, "2026-09-01", "2026-09-04");
    train.category = InvoiceCategory::Train;
    let invoices = vec![train];
    let mut bills = vec![bill("w1", 858.0, "2026-09-01", "2026-09-04")];
    match_water_bills(&mut bills, &invoices);
    assert!(bills[0].matched_invoice_id.is_none());
    assert!(!bills[0].match_reason.as_ref().unwrap().is_empty());
}

#[test]
fn invoice_without_hotel_detail_cannot_match_by_date() {
    let mut inv = hotel_invoice("h1", 858.0, "2026-09-01", "2026-09-04");
    inv.hotel_detail = None;
    let mut bills = vec![bill("w1", 999.0, "2026-09-01", "2026-09-04")];
    match_water_bills(&mut bills, &[inv]);
    assert!(bills[0].matched_invoice_id.is_none());
}

#[test]
fn same_nightly_rate_different_stays_disambiguated_by_dates() {
    // 旺季同价房连住：金额完全一样，只有日期能区分
    let invoices = vec![
        hotel_invoice("h1", 369.0, "2026-10-01", "2026-10-03"),
        hotel_invoice("h2", 369.0, "2026-10-05", "2026-10-07"),
    ];
    let mut bills = vec![bill("w1", 369.0, "2026-10-05", "2026-10-07")];
    match_water_bills(&mut bills, &invoices);
    assert_eq!(
        bills[0].matched_invoice_id.as_deref(),
        Some("h2"),
        "金额撞车时必须靠区间区分"
    );
}

#[test]
fn empty_inputs_are_safe() {
    let (_, bills) = fixture();
    let mut empty: Vec<WaterBill> = Vec::new();
    assert!(match_water_bills(&mut empty, &[]).is_empty());
    let mut bills = bills;
    assert!(match_water_bills(&mut bills, &[]).is_empty());
    assert!(bills.iter().all(|b| b.matched_invoice_id.is_none()));
}
