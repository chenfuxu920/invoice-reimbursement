use super::invoice::Invoice;
use super::payment::PaymentRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MatchType {
    OneToOne,        // 1张发票 → 1笔支付
    OneToMany,       // 1张发票 → 多笔支付（打车）
    Unmatched,       // 未匹配
    ManualConfirmed, // 手动确认
}

/// 行程条目与支付记录的显式配对关系。
/// 用于市内交通（网约车）等一对多场景：一张行程单发票含多条行程，
/// 每条行程对应一笔支付。此配对取代过去"按数组顺序隐式对应"的脆弱假设。
/// itinerary_index 对应 invoice.itineraries 的下标，payment_id 对应 payments 中的支付 id。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItineraryPaymentPair {
    pub itinerary_index: usize,
    pub payment_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchResult {
    pub invoice_id: String,
    pub invoice: Invoice,
    pub payment_ids: Vec<String>,
    pub payments: Vec<PaymentRecord>,
    pub match_type: MatchType,
    pub confidence: f64,  // 匹配置信度 0-1
    pub amount_diff: f64, // 金额差异
    /// 行程-支付显式配对。非行程场景或旧数据为空，导出层回退按 payments 索引对应。
    #[serde(default)]
    pub itinerary_payment_pairs: Vec<ItineraryPaymentPair>,
    /// 共享的支付ID（高速费 MatchResult 标记复用的支付）。
    #[serde(default)]
    pub shared_payment_ids: Vec<String>,
    /// 共享来源发票ID（高速费 MatchResult 指向行程发票ID）。
    #[serde(default)]
    pub shared_from_invoice_id: Option<String>,
}

impl MatchResult {
    /// 按行程索引查找对应支付。
    /// 优先用 `itinerary_payment_pairs` 显式配对查找；配对表为空（旧数据或非行程场景）
    /// 时回退按 `payments` 数组索引对应。配对表非空但缺该索引 = 该行程未配上支付，
    /// 返回 None（不得按索引误取他人支付）。
    pub fn payment_for_itinerary(&self, itinerary_index: usize) -> Option<&PaymentRecord> {
        if self.itinerary_payment_pairs.is_empty() {
            return self.payments.get(itinerary_index);
        }
        self.itinerary_payment_pairs
            .iter()
            .find(|p| p.itinerary_index == itinerary_index)
            .and_then(|pair| self.payments.iter().find(|p| p.id == pair.payment_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::invoice::{InvoiceCategory, InvoiceSource};
    use crate::models::payment::PaymentSource;
    use chrono::NaiveDate;

    fn make_invoice(id: &str) -> Invoice {
        Invoice {
            water_bills: Vec::new(),
            id: id.to_string(),
            invoice_number: String::new(),
            amount: 100.0,
            seller_name: String::new(),
            item_name: String::new(),
            date: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            travel_date: None,
            category: InvoiceCategory::Other,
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

    fn make_payment(id: &str) -> PaymentRecord {
        PaymentRecord {
            id: id.to_string(),
            transaction_id: format!("TX-{}", id),
            transaction_time: "2025-01-01 12:00".to_string(),
            amount: 50.0,
            original_amount: 50.0,
            refund_amount: 0.0,
            discount: 0.0,
            merchant_name: "M".to_string(),
            source: PaymentSource::Wechat,
            category: String::new(),
            payment_method: String::new(),
        }
    }

    fn make_result(payments: Vec<PaymentRecord>, pairs: Vec<ItineraryPaymentPair>) -> MatchResult {
        MatchResult {
            invoice_id: "inv1".to_string(),
            invoice: make_invoice("inv1"),
            payment_ids: payments.iter().map(|p| p.id.clone()).collect(),
            payments,
            match_type: MatchType::ManualConfirmed,
            confidence: 1.0,
            amount_diff: 0.0,
            itinerary_payment_pairs: pairs,
            shared_payment_ids: vec![],
            shared_from_invoice_id: None,
        }
    }

    #[test]
    fn test_payment_for_itinerary_uses_pairs_when_present() {
        // payments 顺序 [p1, p2]，但 pairs 显式指定 行程0→p2, 行程1→p1
        let result = make_result(
            vec![make_payment("p1"), make_payment("p2")],
            vec![
                ItineraryPaymentPair {
                    itinerary_index: 0,
                    payment_id: "p2".to_string(),
                },
                ItineraryPaymentPair {
                    itinerary_index: 1,
                    payment_id: "p1".to_string(),
                },
            ],
        );
        assert_eq!(result.payment_for_itinerary(0).unwrap().id, "p2");
        assert_eq!(result.payment_for_itinerary(1).unwrap().id, "p1");
    }

    #[test]
    fn test_payment_for_itinerary_falls_back_to_index_when_no_pairs() {
        // 无 pairs（旧数据），回退按索引
        let result = make_result(vec![make_payment("p1"), make_payment("p2")], vec![]);
        assert_eq!(result.payment_for_itinerary(0).unwrap().id, "p1");
        assert_eq!(result.payment_for_itinerary(1).unwrap().id, "p2");
    }

    #[test]
    fn test_payment_for_itinerary_returns_none_when_out_of_range() {
        let result = make_result(vec![make_payment("p1")], vec![]);
        assert!(result.payment_for_itinerary(5).is_none());
    }

    #[test]
    fn test_payment_for_itinerary_partial_pairs_no_index_fallback() {
        // 部分配对：pairs 非空但缺行程1 → 返回 None，不得按索引误取行程2的支付
        let result = make_result(
            vec![make_payment("p1"), make_payment("p3")],
            vec![
                ItineraryPaymentPair {
                    itinerary_index: 0,
                    payment_id: "p1".to_string(),
                },
                ItineraryPaymentPair {
                    itinerary_index: 2,
                    payment_id: "p3".to_string(),
                },
            ],
        );
        assert_eq!(result.payment_for_itinerary(0).unwrap().id, "p1");
        assert!(result.payment_for_itinerary(1).is_none());
        assert_eq!(result.payment_for_itinerary(2).unwrap().id, "p3");
    }

    #[test]
    fn test_match_result_shared_fields_default_empty() {
        let result = make_result(vec![make_payment("p1")], vec![]);
        assert!(result.shared_payment_ids.is_empty());
        assert!(result.shared_from_invoice_id.is_none());
    }

    #[test]
    fn test_match_result_serde_default_shared_fields() {
        // 旧数据无 shared 字段，反序列化应默认空
        let json = r#"{
            "invoice_id":"inv1","invoice":{"id":"inv1","invoice_number":"","amount":100.0,
            "seller_name":"","item_name":"","date":"2025-01-01","travel_date":null,
            "category":"Other","source":{"type":"Manual"},
            "itineraries":[],"itinerary_file":null,"remarks":"",
            "hotel_detail":null,"departure_city":null,"arrival_city":null,
            "toll_travel_time":null},
            "payment_ids":["p1"],"payments":[{"id":"p1","transaction_id":"TX-p1",
            "transaction_time":"2025-01-01 12:00","amount":50.0,"original_amount":50.0,
            "refund_amount":0.0,"discount":0.0,"merchant_name":"M",
            "source":"Wechat","category":"","payment_method":""}],
            "match_type":"ManualConfirmed","confidence":1.0,"amount_diff":0.0,
            "itinerary_payment_pairs":[]
        }"#;
        let result: MatchResult = serde_json::from_str(json).unwrap();
        assert!(result.shared_payment_ids.is_empty());
        assert!(result.shared_from_invoice_id.is_none());
    }
}
