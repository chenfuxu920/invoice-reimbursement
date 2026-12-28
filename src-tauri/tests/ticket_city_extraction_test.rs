/// 验证火车票/机票城市自动提取功能
/// 使用 pdfplumber 文本提取（无需 OCR），适合 Windows 无 pdftoppm 环境
use invoice_reimbursement_lib::models::invoice::InvoiceSource;
use invoice_reimbursement_lib::pdf::text_extractor::{
    extract_pdf_column_aware, has_sufficient_text,
};
use std::path::{Path, PathBuf};

fn data_dir(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../data")
        .join(relative)
}

fn find_pdf(env_key: &str, relative_dir: &str, must_contain: &[&str]) -> Option<String> {
    if let Ok(path) = std::env::var(env_key) {
        let path = PathBuf::from(path);
        return path
            .exists()
            .then(|| path.to_string_lossy().into_owned());
    }
    let mut pdfs: Vec<PathBuf> = std::fs::read_dir(data_dir(relative_dir))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("pdf"))
                .unwrap_or(false)
        })
        .filter(|p| {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            must_contain.iter().all(|k| name.contains(k))
        })
        .collect();
    pdfs.sort();
    pdfs.first()
        .map(|p| p.to_string_lossy().into_owned())
}

#[test]
fn test_extract_cities_from_sample_tickets() {
    let cases = vec![
        (
            "机票 A",
            find_pdf(
                "TICKET_CITY_FLIGHT_OUT",
                "机票",
                &["成都-长沙", "机票款凭证"],
            ),
            Some("成都"),
            Some("长沙"),
        ),
        (
            "机票 B",
            find_pdf(
                "TICKET_CITY_FLIGHT_BACK",
                "机票",
                &["长沙-成都", "机票款凭证"],
            ),
            Some("长沙"),
            Some("成都"),
        ),
        (
            "火车票",
            find_pdf("TICKET_CITY_TRAIN", "火车票", &[]),
            None,
            None,
        ),
    ];

    println!("\n========== 票据城市提取验证 ==========\n");

    for (label, path, expected_departure, expected_arrival) in cases {
        let Some(path) = path else {
            eprintln!("SKIP: 缺少 {label} 样例 PDF（可设置环境变量覆盖）");
            continue;
        };
        println!("--- {} ---", label);
        println!("  文件: {}", path);

        // Step 1: 用 pdfplumber 提取文本
        let extraction = extract_pdf_column_aware(&path)
            .unwrap_or_else(|e| panic!("  ✗ {} pdfplumber 文本提取失败: {}", label, e));
        let items: Vec<_> = extraction
            .pages
            .iter()
            .flat_map(|p| p.texts.clone())
            .collect();
        let char_count: usize = items.iter().map(|t| t.text.chars().count()).sum();
        println!(
            "  pdfplumber 提取成功: {} 段文字, {} 字符",
            items.len(),
            char_count
        );

        assert!(
            has_sufficient_text(&items, 20),
            "  ✗ {} 文本不足 20 字符（提取质量回退？）",
            label
        );

        // Step 2: 用 parse_invoice_text 解析
        use invoice_reimbursement_lib::parser::invoice_parser::parse_invoice_text;
        let source = InvoiceSource::Pdf(path.clone());

        let inv = parse_invoice_text(&items, source)
            .unwrap_or_else(|e| panic!("  ✗ {} 解析失败: {}", label, e));
        println!("  类别: {:?}", inv.category);
        println!("  金额: {:.2}", inv.amount);
        println!("  销售方: {}", inv.seller_name);
        println!("  开票日期: {}", inv.date);
        println!("  出行日期: {:?}", inv.travel_date);
        println!("  出发城市: {:?}", inv.departure_city);
        println!("  到达城市: {:?}", inv.arrival_city);

        if let Some(expected) = expected_departure {
            assert_eq!(
                inv.departure_city.as_deref(),
                Some(expected),
                "出发城市应为 {expected}"
            );
        }
        if let Some(expected) = expected_arrival {
            assert_eq!(
                inv.arrival_city.as_deref(),
                Some(expected),
                "到达城市应为 {expected}"
            );
        }
        println!();
    }

    println!("========== 验证完成 ==========\n");
}
