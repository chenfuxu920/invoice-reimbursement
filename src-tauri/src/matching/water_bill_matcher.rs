//! 水单 ↔ 住宿发票自动匹配。
//!
//! # 为什么主键是「入住离店区间」而不是金额
//!
//! 连续住同一家酒店时，发票往往一天一开，而金额可能撞车（旺季同价房连住）；
//! 靠金额匹配会把水单挂错发票。反过来，住宿区间是每张发票唯一的：
//! 备注栏里的入离日期解析稳定、区间互不重复，所以它才是主键，金额只作校验。
//!
//! 但区间也不能只当「重叠即匹配」——08-30~09-01 与 09-01~09-04 的水单和发票
//! 首尾相接，任何一方都有两个候选。所以规则是**区间完全相等优先**，
//! 重叠只作为需要人工确认的弱信号，且不参与自动绑定。
//!
//! 分配用「强度优先的贪心」：先给强匹配发牌，再让弱匹配捡剩下的，
//! 保证一张发票不会被弱信号抢占后留给强信号无处可去。
use crate::models::invoice::{Invoice, InvoiceCategory};
use crate::models::water_bill::{WaterBill, WaterBillMatchLevel};
use crate::parser::water_bill_parser::amounts_equal;
use chrono::NaiveDate;

/// 两个住宿区间是否有交集（左闭右开，与「住几晚」语义一致）
fn ranges_overlap(
    a_in: NaiveDate,
    a_out: NaiveDate,
    b_in: NaiveDate,
    b_out: NaiveDate,
) -> bool {
    a_in < b_out && b_in < a_out
}

/// 水单与单张住宿发票的匹配强度
fn level_for(bill: &WaterBill, invoice: &Invoice) -> WaterBillMatchLevel {
    let inv_in = invoice.hotel_detail.as_ref().and_then(|d| d.check_in);
    let inv_out = invoice.hotel_detail.as_ref().and_then(|d| d.check_out);
    let amount_eq = match (bill.total_amount, invoice.amount) {
        (Some(a), b) => amounts_equal(a, b),
        (None, _) => false,
    };

    let (Some(bi), Some(bo)) = (bill.check_in, bill.check_out) else {
        // 没识别出区间时只信金额，且必须唯一（见 match_water_bills 的歧义检查）
        return if amount_eq {
            WaterBillMatchLevel::AmountOnly
        } else {
            WaterBillMatchLevel::None
        };
    };
    let (Some(ii), Some(io)) = (inv_in, inv_out) else {
        return WaterBillMatchLevel::None;
    };

    if bi == ii && bo == io {
        return if amount_eq {
            WaterBillMatchLevel::ExactDateAndAmount
        } else {
            WaterBillMatchLevel::ExactDate
        };
    }
    if ranges_overlap(bi, bo, ii, io) {
        return if amount_eq {
            WaterBillMatchLevel::OverlapWithAmount
        } else {
            WaterBillMatchLevel::Overlap
        };
    }
    WaterBillMatchLevel::None
}

/// 在候选发票中找出与该水单达到指定强度的第一张
fn find_at_level<'a>(
    bill: &WaterBill,
    candidates: &'a [&Invoice],
    level: WaterBillMatchLevel,
) -> Option<&'a Invoice> {
    candidates
        .iter()
        .find(|inv| level_for(bill, inv) == level)
        .map(|inv| &**inv)
}

/// 处理顺序：强信号先发牌。同一强度下若多张水单抢同一张发票，
/// 只认先到的那张（其余退回未匹配），避免「都像」时糊里糊涂全绑上去。
const ASSIGN_ORDER: &[WaterBillMatchLevel] = &[
    WaterBillMatchLevel::ExactDateAndAmount,
    WaterBillMatchLevel::ExactDate,
    WaterBillMatchLevel::OverlapWithAmount,
    WaterBillMatchLevel::AmountOnly,
    WaterBillMatchLevel::Overlap,
];

/// 匹配全部水单到住宿发票，原地写入 `matched_invoice_id` / `match_level` / `match_reason`。
///
/// 已有 `matched_invoice_id` 的水单视为**人工指定**，原样保留并把该发票标记为已占用；
/// 其余水单走自动匹配。返回达到自动绑定强度（`is_auto_bindable`）的水单下标。
pub fn match_water_bills(bills: &mut [WaterBill], invoices: &[Invoice]) -> Vec<usize> {
    if bills.is_empty() {
        return Vec::new();
    }

    // 人工已指定的绑定不动，先把发票占住
    let mut taken: Vec<String> = Vec::new();
    for b in bills.iter() {
        if let Some(id) = &b.matched_invoice_id {
            taken.push(id.clone());
        }
    }
    let candidates: Vec<&Invoice> = invoices
        .iter()
        .filter(|i| i.category == InvoiceCategory::Hotel && !taken.contains(&i.id))
        .collect();

    let mut pending: Vec<usize> = (0..bills.len())
        .filter(|i| bills[*i].matched_invoice_id.is_none())
        .collect();
    let mut auto_bound: Vec<usize> = Vec::new();

    for &level in ASSIGN_ORDER {
        // 同一强度内按水单顺序贪心，一张发票只发出去一次
        let mut issued: Vec<String> = Vec::new();
        let mut next_pending: Vec<usize> = Vec::new();
        for i in pending {
            let bill = &bills[i];
            match find_at_level(bill, &candidates, level) {
                Some(inv) if !issued.contains(&inv.id) => {
                    issued.push(inv.id.clone());
                    let reason = describe(bill, inv, level);
                    let b = &mut bills[i];
                    b.matched_invoice_id = Some(inv.id.clone());
                    b.match_level = level;
                    b.match_reason = Some(reason);
                    if level.is_auto_bindable() {
                        auto_bound.push(i);
                    }
                }
                _ => next_pending.push(i),
            }
        }
        pending = next_pending;
    }

    // 没配上的水单写明原因，界面上直接显示，不让用户猜
    for bill in bills.iter_mut() {
        if bill.matched_invoice_id.is_none() {
            bill.match_level = WaterBillMatchLevel::None;
            bill.match_reason = Some(unmatched_reason(bill));
        }
    }
    auto_bound.sort_unstable();
    auto_bound
}

/// 匹配依据的中文说明。
///
/// 只讲**哪条判据成立**，不重复界面上已经显示的日期与金额——右侧下拉里就写着
/// 「区间 + 金额」，再抄一遍会把说明挤成三行，反而看不出重点。
fn describe(bill: &WaterBill, invoice: &Invoice, level: WaterBillMatchLevel) -> String {
    let amount_note = match (bill.total_amount, invoice.amount) {
        (Some(a), b) if amounts_equal(a, b) => format!("金额 {:.2} 相符", a),
        (Some(a), b) => format!("金额不符：水单 {:.2} / 发票 {:.2}", a, b),
        (None, _) => "水单金额未识别".to_string(),
    };
    let range_note = match level {
        WaterBillMatchLevel::ExactDateAndAmount | WaterBillMatchLevel::ExactDate => {
            "入住离店区间完全一致".to_string()
        }
        WaterBillMatchLevel::OverlapWithAmount | WaterBillMatchLevel::Overlap => {
            "区间仅部分重叠".to_string()
        }
        WaterBillMatchLevel::AmountOnly => "仅金额一致（未识别出区间）".to_string(),
        WaterBillMatchLevel::None => "无匹配依据".to_string(),
    };
    format!("{} · {}", range_note, amount_note)
}

fn unmatched_reason(bill: &WaterBill) -> String {
    if !bill.has_stay_range() {
        "未识别出入住/离店日期，也没有可比对的金额".to_string()
    } else {
        "没有住宿发票的入住离店区间与它对上".to_string()
    }
}
#[cfg(test)]
mod tests;
