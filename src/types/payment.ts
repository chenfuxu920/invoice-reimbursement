/// Manual = 手动补录的支付记录（无账单来源，如纸质收据 / 现金支付）
export type PaymentSource = 'Wechat' | 'Alipay' | 'Manual'

export interface PaymentRecord {
  id: string
  transaction_id: string
  transaction_time: string
  amount: number
  original_amount: number
  refund_amount: number
  discount: number
  merchant_name: string
  source: PaymentSource
  category: string
  payment_method: string
}

/// 补录表单的预填值：调用方按上下文（发票 / 某条行程）填好，用户只改差异部分。
/// 传入的字段会覆盖该字段的默认值，未传的字段保持默认（时间默认当前时刻、金额默认 0）。
export interface PaymentDraft {
  /// datetime-local 值（"YYYY-MM-DDTHH:MM"）
  time?: string
  amount?: number
  merchant_name?: string
  category?: string
  payment_method?: string
  transaction_id?: string
}
