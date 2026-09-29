//! 水单解析单测。
//!
//! fixture 全部取自真实 OCR 输出（成都景澜美居酒店 2026-09 的三张结账单），
//! **坐标与框高都是实测量**——OCR 检出的框高 100~145px，
//! 且同一行元素的中心能差到 89px（「消费合计」与右侧「858.00」），
//! 用理想化的等高行做 fixture 会让空间判定测试失去意义。
use super::*;
use crate::ocr::OcrTextItem;
use serde_json::json;

/// 按真实规律造框：汉字/数字块高约 100~145，宽随字符数
fn box_at(text: &str, cx: f32, cy: f32) -> OcrTextItem {
    let h = 120.0 + (text.chars().count() as f32) * 4.0;
    let w = (text.chars().count() as f32 * 78.0).max(80.0);
    let x = cx - w / 2.0;
    let y = cy - h / 2.0;
    OcrTextItem {
        text: text.to_string(),
        confidence: 0.99,
        box_coords: Some(json!({
            "points": [
                {"x": x, "y": y},
                {"x": x + w, "y": y},
                {"x": x + w, "y": y + h},
                {"x": x, "y": y + h}
            ],
            "box_score": 0.99
        })),
    }
}

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").expect("日期")
}

/// 1.jpg：左右分栏版式，含微信原生支付付款日期干扰
fn sample_split_layout() -> Vec<OcrTextItem> {
    vec![
        box_at("成都景澜美居酒店", 598.0, 180.0),
        box_at("结账单", 600.0, 208.0),
        box_at("客人姓名", 252.0, 253.0),
        box_at(":陈福旭", 340.0, 253.0),
        box_at("房间号", 182.0, 296.0),
        box_at(":2306", 294.0, 297.0),
        box_at("入住日期", 190.0, 336.0),
        box_at(":2026-08-30", 318.0, 340.0),
        box_at("离店日期", 672.0, 346.0),
        box_at("2026-09-01", 824.0, 350.0),
        box_at("打印日期", 186.0, 422.0),
        box_at(":2026-09-28", 320.0, 424.0),
        box_at("收银员", 661.0, 432.0),
        box_at(":YANGCHUNSHAN0002", 846.0, 433.0),
        box_at("日期", 234.0, 503.0),
        box_at("项目", 582.0, 512.0),
        box_at("金额", 936.0, 512.0),
        box_at("2026-08-30", 238.0, 556.0),
        box_at("房费", 584.0, 565.0),
        box_at("369.00", 1024.0, 562.0),
        box_at("2026-08-31", 236.0, 612.0),
        box_at("房费", 586.0, 620.0),
        box_at("369.00", 1027.0, 614.0),
        box_at("消费合计", 233.0, 667.0),
        box_at("738.00", 1033.0, 670.0),
        // 付款日期：早于入住日期，是识别区间的头号干扰项
        box_at("2026-08-28", 233.0, 724.0),
        box_at("微信原生支付", 587.0, 728.0),
        box_at("738.00", 1036.0, 724.0),
        box_at("付款合计", 225.0, 778.0),
        box_at("738.00", 1041.0, 778.0),
    ]
}

/// 0.jpg：标签与值纵向错开 89px 的分栏版式；合计行两行的金额在垂直上挨得很近，
/// 「消费合计」既可能看到上一行金额也可能看到下一行金额——必须按横向最近选对
fn sample_offset_rows() -> Vec<OcrTextItem> {
    vec![
        box_at("成都景澜美居酒店", 1975.0, 504.0),
        box_at("结账单", 1981.0, 596.0),
        box_at("入住日期", 589.0, 1124.0),
        box_at(":2026-09-01", 1035.0, 1100.0),
        box_at("离店日期", 2218.0, 1050.0),
        box_at("2026-09-04", 2766.0, 1020.0),
        box_at("打印日期", 579.0, 1410.0),
        box_at("2026-09-28", 1029.0, 1388.0),
        box_at("2026-09-01", 744.0, 1862.0),
        box_at("房费", 1918.0, 1832.0),
        box_at("286.00", 3460.0, 1772.0),
        box_at("2026-09-02", 740.0, 2048.0),
        box_at("房费", 1922.0, 2020.0),
        box_at("286.00", 3474.0, 1960.0),
        box_at("2026-09-03", 734.0, 2234.0),
        box_at("房费", 1924.0, 2207.0),
        box_at("286.00", 3492.0, 2148.0),
        // 「合并结账」行也带日期，但不是房费明细，必须排除
        box_at("消费合计", 722.0, 2424.0),
        box_at("858.00", 3506.0, 2335.0),
        box_at("2026-09-03", 722.0, 2612.0),
        box_at("合并结账", 1928.0, 2587.0),
        box_at("-858.00", 3525.0, 2716.0),
        box_at("2026-09-03", 714.0, 2808.0),
        box_at("合并结账", 1933.0, 2780.0),
        box_at("付款合计", 686.0, 3008.0),
        box_at("858.00", 3554.0, 2918.0),
    ]
}

/// 2.jpg：7 晚长住，行距 56px 小于框高 120px（框会压到相邻行），
/// 金额带千分位，印章里混着「XX酒店管理有限公司」
fn sample_long_stay() -> Vec<OcrTextItem> {
    let mut v = vec![
        box_at("成都景澜美居酒店", 616.0, 132.0),
        box_at("结账单", 618.0, 164.0),
        box_at("入住日期", 192.0, 304.0),
        box_at("2026-09-04", 344.0, 308.0),
        box_at("离店日期", 690.0, 313.0),
        box_at(":2026-09-11", 836.0, 316.0),
        box_at("打印日期", 190.0, 396.0),
        box_at(":2026-09-28", 330.0, 400.0),
    ];
    for (i, day) in (4..=10).enumerate() {
        let y = 540.0 + i as f32 * 60.0;
        v.push(box_at(&format!("2026-09-{:02}", day), 244.0, y));
        v.push(box_at("房费", 600.0, y + 7.0));
        v.push(box_at(if day == 10 { "370" } else { "369" }, 1064.0, y + 6.0));
    }
    v.extend([
        box_at("消费合计", 234.0, 954.0),
        box_at("2,584.00", 1064.0, 950.0),
        box_at("付款合计", 222.0, 1078.0),
        box_at("2,584.00", 1070.0, 1073.0),
        // 印章残片：含「酒店管理有限」，不能当成店名
        box_at("调酒店管理有", 1044.0, 1342.0),
        box_at("有限", 1113.0, 1354.0),
    ]);
    v
}

#[test]
fn parses_split_layout_with_payment_date_noise() {
    let p = parse_fields(&sample_split_layout());
    assert_eq!(p.check_in, Some(d("2026-08-30")), "入住日期应取标签右侧值");
    assert_eq!(p.check_out, Some(d("2026-09-01")));
    assert_eq!(p.date_source, StayDateSource::Label);
    assert_eq!(p.total_amount, Some(738.0));
    assert_eq!(p.hotel_name.as_deref(), Some("成都景澜美居酒店"));
    assert_eq!(p.guest_name.as_deref(), Some("陈福旭"));
    assert_eq!(p.room_number.as_deref(), Some("2306"));
    // 付款日期 2026-08-28 早于入住日期，一旦混进来区间就整个错掉
    assert!(p.check_in.unwrap() > d("2026-08-28"));
}

#[test]
fn parses_labels_offset_from_values_by_row() {
    let p = parse_fields(&sample_offset_rows());
    assert_eq!(p.check_in, Some(d("2026-09-01")));
    assert_eq!(p.check_out, Some(d("2026-09-04")));
    assert_eq!(p.date_source, StayDateSource::Label);
    // 「消费合计」的上一行 858.00 与下一行 858.00 垂直都很近，选错行金额就废了
    assert_eq!(p.total_amount, Some(858.0));
    assert_eq!(p.detail_dates.len(), 3, "合并结账行的日期不算房费明细");
}

#[test]
fn long_stay_seven_nights_with_thousands_separator() {
    let p = parse_fields(&sample_long_stay());
    assert_eq!(p.check_in, Some(d("2026-09-04")));
    assert_eq!(p.check_out, Some(d("2026-09-11")));
    assert_eq!(p.total_amount, Some(2584.0), "2,584.00 的千分位要去掉");
    // 印章里的「XX酒店管理有限公司」不是店名，最靠上的「成都景澜美居酒店」才是
    assert_eq!(p.hotel_name.as_deref(), Some("成都景澜美居酒店"));
    assert_eq!(p.detail_dates.len(), 7, "行距小于框高，也不能把日期认串");
}

#[test]
fn detail_rows_carry_dates_when_labels_are_absent() {
    // 换一家酒店：没有入住/离店标签，只有逐日房费 + 合计
    let texts = vec![
        box_at("某国际酒店", 500.0, 100.0),
        box_at("消费清单", 520.0, 130.0),
        box_at("2026-10-02", 200.0, 500.0),
        box_at("住宿费", 600.0, 505.0),
        box_at("420.00", 1000.0, 500.0),
        box_at("2026-10-03", 200.0, 560.0),
        box_at("住宿费", 600.0, 565.0),
        box_at("420.00", 1000.0, 560.0),
        box_at("消费合计", 200.0, 640.0),
        box_at("840.00", 1000.0, 640.0),
    ];
    let p = parse_fields(&texts);
    assert_eq!(p.date_source, StayDateSource::DetailRows);
    assert_eq!(p.check_in, Some(d("2026-10-02")));
    // 明细只列到最后一晚，离店要 +1 天
    assert_eq!(p.check_out, Some(d("2026-10-04")));
    assert_eq!(p.total_amount, Some(840.0));
}

#[test]
fn date_range_pattern_without_labels() {
    let texts = vec![
        box_at("某商务宾馆", 500.0, 100.0),
        box_at("账单", 520.0, 130.0),
        box_at("入离日期:10-05至10-08", 300.0, 200.0),
        box_at("总计 1200.00", 300.0, 240.0),
    ];
    let p = parse_fields(&texts);
    assert_eq!(p.date_source, StayDateSource::Range);
    assert_eq!(p.check_in, Some(d("2026-10-05")));
    assert_eq!(p.check_out, Some(d("2026-10-08")));
    assert_eq!(p.total_amount, Some(1200.0));
}

#[test]
fn single_check_in_plus_nights_count() {
    let texts = vec![
        box_at("某客栈", 500.0, 100.0),
        box_at("账单", 520.0, 130.0),
        box_at("入住:2026-11-01", 300.0, 200.0),
        box_at("共3晚", 300.0, 240.0),
        box_at("合计 660.00", 300.0, 280.0),
    ];
    let p = parse_fields(&texts);
    assert_eq!(p.date_source, StayDateSource::SinglePlusNights);
    assert_eq!(p.check_in, Some(d("2026-11-01")));
    assert_eq!(p.check_out, Some(d("2026-11-04")));
}

#[test]
fn excludes_print_date_from_fallback_range() {
    // 没有任何标签/明细可用，只剩票面日期：打印日期必须被排除
    let texts = vec![
        box_at("某旅馆", 500.0, 100.0),
        box_at("2026-12-20", 300.0, 300.0),
        box_at("2026-12-22", 300.0, 400.0),
        box_at("打印日期", 300.0, 500.0),
        box_at("2027-01-15", 600.0, 500.0),
    ];
    let p = parse_fields(&texts);
    assert_eq!(p.date_source, StayDateSource::Fallback);
    assert_eq!(p.check_in, Some(d("2026-12-20")));
    assert_eq!(p.check_out, Some(d("2026-12-22")), "打印日期 2027-01-15 不该进来");
}

#[test]
fn cross_year_stay_rolls_over_year() {
    // 元旦前入住，1 月初离店：无年份日期要能跨年
    let texts = vec![
        box_at("某酒店", 500.0, 100.0),
        box_at("入住日期：12-30", 300.0, 200.0),
        box_at("离店日期：1-2", 300.0, 240.0),
        box_at("付款合计 900.00", 300.0, 300.0),
        box_at("打印日期：2027-01-05", 300.0, 340.0),
    ];
    let p = parse_fields(&texts);
    assert_eq!(p.check_in, Some(d("2026-12-30")));
    assert_eq!(p.check_out, Some(d("2027-01-02")));
}

#[test]
fn empty_input_is_safe() {
    let p = parse_fields(&[]);
    assert_eq!(p.date_source, StayDateSource::None);
    assert!(p.check_in.is_none());
    assert_eq!(p.confidence, 0.0);
}

#[test]
fn water_bill_carries_derived_nights() {
    let bill = parse_water_bill_texts(&sample_split_layout(), "1.jpg", "C:/tmp/1.jpg");
    assert_eq!(bill.nights, Some(2));
    assert_eq!(bill.name, "1.jpg");
    assert!(!bill.is_bound());
}

#[test]
fn amount_parsing_rejects_non_amounts() {
    assert_eq!(parse_amount("738.00"), Some(738.0));
    assert_eq!(parse_amount("¥2,584.00"), Some(2584.0));
    assert_eq!(parse_amount("-858.00"), Some(858.0), "负数取绝对值");
    assert_eq!(parse_amount("YANGCHUNSHAN0002"), None);
    assert_eq!(parse_amount("房费"), None);
    // 混合文本里的金额要求有小数位，否则「房号 2306」会被当成钱
    assert_eq!(parse_amount_in("总计 1200.00"), Some(1200.0));
    assert_eq!(parse_amount_in("消费合计 2,584.00"), Some(2584.0));
    assert_eq!(parse_amount_in("房间号 2306"), None);
}

#[test]
fn amounts_equal_tolerates_cent_rounding() {
    assert!(amounts_equal(2584.0, 2584.0));
    assert!(amounts_equal(369.13, 369.14));
    assert!(!amounts_equal(369.13, 369.5));
}

/// 全角「：」占 3 字节，按字节偏移 +1 切会落在字符中间 panic——
/// 真实 OCR 输出的「：陈福旭」就是这样，必须按字符步进。
#[test]
fn value_after_colon_handles_fullwidth_colon() {
    assert_eq!(value_after_colon("：陈福旭").as_deref(), Some("陈福旭"));
    assert_eq!(value_after_colon("：2026-08-30").as_deref(), Some("2026-08-30"));
    assert_eq!(value_after_colon("入住日期：12-30").as_deref(), Some("12-30"));
    assert_eq!(value_after_colon("room no:2306").as_deref(), Some("2306"));
    assert_eq!(value_after_colon("客人姓名"), None);
    assert_eq!(value_after_colon("："), None);
}
