import type { Invoice } from './invoice'

/// 住宿区间的识别来源（Rust StayDateSource 的 snake_case 序列化）
export type StayDateSource =
  | 'label'
  | 'detail_rows'
  | 'range'
  | 'single_plus_nights'
  | 'fallback'
  | 'none'

/// 水单与住宿发票的匹配强度（Rust WaterBillMatchLevel）
export type WaterBillMatchLevel =
  | 'exact_date_and_amount'
  | 'exact_date'
  | 'overlap_with_amount'
  | 'amount_only'
  | 'overlap'
  | 'none'

export interface WaterBill {
  id: string
  path: string
  name: string
  hotel_name?: string | null
  guest_name?: string | null
  room_number?: string | null
  check_in?: string | null
  check_out?: string | null
  nights?: number | null
  total_amount?: number | null
  date_source: StayDateSource
  confidence: number
  matched_invoice_id?: string | null
  match_level: WaterBillMatchLevel
  match_reason?: string | null
  error?: string | null
}

/// 区间识别依据的中文说明——要让用户看懂「日期是凭什么认出来的」
export const DATE_SOURCE_LABELS: Record<StayDateSource, string> = {
  label: '入住/离店日期标签',
  detail_rows: '逐日房费明细首尾',
  range: '票面日期区间',
  single_plus_nights: '入住日期 + 晚数',
  fallback: '票面全部日期',
  none: '未识别出日期',
}

export const MATCH_LEVEL_LABELS: Record<WaterBillMatchLevel, string> = {
  exact_date_and_amount: '日期 + 金额一致',
  exact_date: '日期一致',
  overlap_with_amount: '日期重叠 + 金额一致',
  amount_only: '金额一致',
  overlap: '日期重叠',
  none: '未匹配',
}

/// 达到该强度即可自动绑定（与 Rust WaterBillMatchLevel::is_auto_bindable 同口径）
export const AUTO_BIND_LEVELS: ReadonlySet<WaterBillMatchLevel> = new Set([
  'exact_date_and_amount',
  'exact_date',
  'overlap_with_amount',
  'amount_only',
])

export function isAutoBindable(level: WaterBillMatchLevel): boolean {
  return AUTO_BIND_LEVELS.has(level)
}

/// 水单相对住宿发票的展示分组，用于面板分区
export type WaterBillGroup = 'bound' | 'confirm' | 'unmatched' | 'failed'

export function groupOf(bill: WaterBill): WaterBillGroup {
  if (bill.error) return 'failed'
  if (bill.matched_invoice_id) {
    return isAutoBindable(bill.match_level) ? 'bound' : 'confirm'
  }
  return 'unmatched'
}

/// 住宿发票的可选下拉项：只列住宿类，并把入离区间写进标签里便于肉眼核对。
/// 标签控制在「区间 + 金额」两项——发票号有 20 位，加上后窄窗口里必然被截断，
/// 而区间在同一趟出差里本就唯一，够用户分辨。
export function invoiceOptions(invoices: Invoice[]): Array<{ id: string; label: string }> {
  return invoices
    .filter(i => i.category === 'Hotel')
    .map(i => {
      const d = i.hotel_detail
      const range = d?.check_in && d?.check_out
        ? `${d.check_in} ~ ${d.check_out}`
        : '无入离明细'
      return { id: i.id, label: `${range} · ¥${i.amount.toFixed(2)}` }
    })
    .sort((a, b) => a.label.localeCompare(b.label))
}

/// 水单相对某张发票的展示区间文本
export function stayRangeText(bill: WaterBill): string {
  if (!bill.check_in || !bill.check_out) return '未识别出住宿区间'
  return `${bill.check_in} ~ ${bill.check_out}`
}
