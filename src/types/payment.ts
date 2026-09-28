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
