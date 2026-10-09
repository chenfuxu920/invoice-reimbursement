//! 回归：全电发票（航空运输电子客票行程单）备注栏中文日期（无时刻）的航班日期提取。
//!
//! 备注栏格式：`陈福旭 8762487150268 3U7902 长沙-成都 2026年09月27日`
//! （姓名 票号 航班号 航线 航班日期）——日期只有"YYYY年MM月DD日"，无时刻、无"开"，
//! 历史上 `extract_ticket_travel_date` 的格式1/2/2b~2d/3 全都不命中 → travel_date = None。
//! 同时表头"开票日期：2026年10月09日"必须被排除，不能退化成开票日期。
//!
//! 走生产路径 `parse_invoice_from_pdf`（pdfplumber 单元格建票 + 备注栏提取），
//! 用 `OcrEngine::uninitialized()` 避免依赖 OCR 模型。
//!
//! fixture 位于 gitignore 的 `data/回归样本/`（**不在** `data/机票/` —— 该目录属于
//! e2e 快照语料，多一个文件会让快照比对报「多出该文件」），缺失时跳过而非失败，
//! 以免在没有本地测试数据的机器上误报。

use invoice_reimbursement_lib::models::invoice::InvoiceCategory;
use invoice_reimbursement_lib::ocr::OcrEngine;
use invoice_reimbursement_lib::pdf::invoice_pipeline::{parse_invoice_from_pdf, ExtractionConfig};

const FIXTURE: &str = "../data/回归样本/26517000000688228228.pdf";

#[test]
fn flight_travel_date_from_remark_cn_date() {
    if !std::path::Path::new(FIXTURE).exists() {
        eprintln!("跳过：缺少 fixture {FIXTURE}");
        return;
    }

    let mut engine = OcrEngine::uninitialized();
    let inv = parse_invoice_from_pdf(FIXTURE, &mut engine, &ExtractionConfig::default())
        .expect("川航机票款全电发票解析失败");

    assert_eq!(inv.category, InvoiceCategory::Flight, "类别应为 Flight");
    assert_eq!(inv.date.to_string(), "2026-10-09", "开票日期应为 2026-10-09");
    assert!(
        inv.remarks.contains("2026年09月27日"),
        "备注栏应含中文航班日期，实际 remarks=[{}]",
        inv.remarks
    );
    assert_eq!(
        inv.travel_date.map(|d| d.to_string()),
        Some("2026-09-27".to_string()),
        "航班日期应从备注栏取 2026-09-27，而不是开票日期 2026-10-09"
    );
    assert_eq!(inv.travel_time, None, "备注栏无时刻，travel_time 应为 None");
    assert_eq!(inv.departure_city.as_deref(), Some("长沙"));
    assert_eq!(inv.arrival_city.as_deref(), Some("成都"));
}
