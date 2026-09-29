//! 水单（酒店结账单 / 付款水单）模型。
//!
//! 水单与发票是两回事：发票有税号、票号、开票日期这些强结构字段，
//! 水单则是各酒店自印的结账单，样式千差万别（美居/如家/希尔顿各有版式），
//! 唯一相对稳定的语义是「谁在哪住到哪天、付了多少钱」。
//!
//! 所以这里的模型以**住宿区间**为中心，识别结果附带「从哪儿判出来的」，
//! 让匹配依据可追溯、可人工纠正（见 `parser::water_bill_parser`）。
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// 住宿区间的识别来源。序列化后是小写 snake_case，前端据此显示中文说明。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StayDateSource {
    /// 「入住日期 / 离店日期」等标签 + 邻近值（最可靠，但依赖版式）
    Label,
    /// 逐日明细行（日期 + 房费）的首尾日期，跨样式最稳
    DetailRows,
    /// 票面「X 至 Y」形式的区间
    Range,
    /// 只认出单个日期 + 晚数/天数推算
    SinglePlusNights,
    /// 全文日期兜底（无标签、无明细行）
    Fallback,
    /// 没识别出住宿区间
    #[default]
    None,
}

impl StayDateSource {
    /// 前端展示用的中文说明
    pub fn label_zh(&self) -> &'static str {
        match self {
            StayDateSource::Label => "来自入住/离店日期标签",
            StayDateSource::DetailRows => "来自逐日房费明细首尾",
            StayDateSource::Range => "来自票面日期区间",
            StayDateSource::SinglePlusNights => "来自入住日期 + 住宿天数",
            StayDateSource::Fallback => "来自票面全部日期",
            StayDateSource::None => "未识别出住宿日期",
        }
    }
}

/// 水单与住宿发票的匹配强度。
///
/// 从高到低即贪心分配的优先级：强匹配先占发票，弱匹配只能捡剩下的，
/// 避免「区间重叠」这种弱信号把唯一的正确发票先抢走。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WaterBillMatchLevel {
    /// 住宿区间完全一致且金额一致——可直接自动绑定
    ExactDateAndAmount,
    /// 住宿区间完全一致
    ExactDate,
    /// 没有日期可比，但金额一致
    AmountOnly,
    /// 区间有交集且金额一致
    OverlapWithAmount,
    /// 仅区间有交集——需要人工确认
    Overlap,
    /// 未能自动匹配，留待人工指定
    #[default]
    None,
}

impl WaterBillMatchLevel {
    /// 是否达到「无需人工确认即可自动绑定」的强度
    pub fn is_auto_bindable(&self) -> bool {
        matches!(
            self,
            WaterBillMatchLevel::ExactDateAndAmount
                | WaterBillMatchLevel::ExactDate
                | WaterBillMatchLevel::AmountOnly
                | WaterBillMatchLevel::OverlapWithAmount
        )
    }

    /// 相对优先级，数值越大越优先分配发票
    pub fn rank(&self) -> u8 {
        match self {
            WaterBillMatchLevel::ExactDateAndAmount => 5,
            WaterBillMatchLevel::ExactDate => 4,
            WaterBillMatchLevel::OverlapWithAmount => 3,
            WaterBillMatchLevel::AmountOnly => 2,
            WaterBillMatchLevel::Overlap => 1,
            WaterBillMatchLevel::None => 0,
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            WaterBillMatchLevel::ExactDateAndAmount => "日期 + 金额一致",
            WaterBillMatchLevel::ExactDate => "入住离店日期一致",
            WaterBillMatchLevel::AmountOnly => "金额一致",
            WaterBillMatchLevel::OverlapWithAmount => "日期重叠 + 金额一致",
            WaterBillMatchLevel::Overlap => "日期重叠，待确认",
            WaterBillMatchLevel::None => "未匹配",
        }
    }
}

/// 一份水单：文件路径 + OCR 识别结果 + 匹配状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaterBill {
    pub id: String,
    /// 水单文件绝对路径（图片或 PDF）
    pub path: String,
    /// 展示用文件名
    pub name: String,
    /// 酒店名称（若能识别）
    #[serde(default)]
    pub hotel_name: Option<String>,
    /// 住客姓名（若能识别）
    #[serde(default)]
    pub guest_name: Option<String>,
    /// 房间号（若能识别）
    #[serde(default)]
    pub room_number: Option<String>,
    /// 入住日期
    #[serde(default)]
    pub check_in: Option<NaiveDate>,
    /// 离店日期
    #[serde(default)]
    pub check_out: Option<NaiveDate>,
    /// 住宿晚数（= 离店 - 入住）
    #[serde(default)]
    pub nights: Option<usize>,
    /// 水单金额（付款/消费合计）
    #[serde(default)]
    pub total_amount: Option<f64>,
    /// 住宿区间的识别来源
    #[serde(default)]
    pub date_source: StayDateSource,
    /// 整体识别置信度 0~1
    #[serde(default)]
    pub confidence: f64,
    /// 自动匹配到的发票 id
    #[serde(default)]
    pub matched_invoice_id: Option<String>,
    /// 匹配强度
    #[serde(default)]
    pub match_level: WaterBillMatchLevel,
    /// 匹配依据（中文，可追溯）
    #[serde(default)]
    pub match_reason: Option<String>,
    /// 识别失败时的原因
    #[serde(default)]
    pub error: Option<String>,
}

impl WaterBill {
    /// 住宿区间是否完整（两端都有）
    pub fn has_stay_range(&self) -> bool {
        self.check_in.is_some() && self.check_out.is_some()
    }

    /// 是否已绑到某张发票
    pub fn is_bound(&self) -> bool {
        self.matched_invoice_id.is_some()
    }
}
