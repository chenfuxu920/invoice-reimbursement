import type { Invoice } from './invoice'
import type { PaymentRecord } from './payment'

export type MatchType = 'OneToOne' | 'OneToMany' | 'Unmatched' | 'ManualConfirmed'

/// 行程条目与支付记录的显式配对（市内交通一对多场景）。
/// itinerary_index 对应 invoice.itineraries 下标，payment_id 对应 payments 中的支付 id。
export interface ItineraryPaymentPair {
  itinerary_index: number
  payment_id: string
}

export interface MatchResult {
  invoice_id: string
  invoice: Invoice
  payment_ids: string[]
  payments: PaymentRecord[]
  match_type: MatchType
  confidence: number
  amount_diff: number
  /// 行程-支付显式配对。非行程场景或旧数据为空。
  itinerary_payment_pairs?: ItineraryPaymentPair[]
}

/// 未归入任何一趟出差的原因分类。与后端 UnassignedReasonCode 一一对应。
export type UnassignedReasonCode =
  /// 票据链没找到返程票，凑不成完整往返
  | 'NoReturnTicket'
  /// 设定出发城市后，该票据不是从出发城市出发的
  | 'OriginMismatch'
  /// 票据与上一程衔接不上
  | 'ChainBroken'
  /// 出行/入住/开票日期不在任何一趟区间内
  | 'DateOutOfRange'
  /// 市内交通日期能接上，但打车城市不属于该趟
  | 'CityMismatch'
  /// 在导出页被手动移出某趟
  | 'MovedOut'

/// 单张发票未归趟的原因。detail 为可直接展示的中文说明。
export interface UnassignedReason {
  invoice_id: string
  code: UnassignedReasonCode
  detail: string
}

/// 一趟出差分组：destination/travelStart/travelEnd 预填自票据，用户可手动修改
export interface Trip {
  id: string
  destination: string
  travelStart: string
  travelEnd: string
  hotelLevel: string
  ticketIds: string[]
  matches: MatchResult[]
}
