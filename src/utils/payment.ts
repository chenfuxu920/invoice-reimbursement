import type { PaymentSource } from '../types'

export const PAYMENT_SOURCE_LABELS: Record<PaymentSource, string> = {
  Wechat: '微信',
  Alipay: '支付宝',
  Manual: '手动补录',
}

/// 来源徽标样式：微信=绿、支付宝=主色蓝、手动补录=中性灰（需与两种账单渠道区分开）
export const PAYMENT_SOURCE_BADGES: Record<PaymentSource, string> = {
  Wechat: 'bg-emerald-50 text-emerald-700 border-emerald-200/70',
  Alipay: 'bg-primary-50 text-primary-700 border-primary-200/70',
  Manual: 'bg-slate-100 text-slate-600 border-slate-200/70',
}

/// 图标底色变体（无边框），用于来源方块图标
export const PAYMENT_SOURCE_TILES: Record<PaymentSource, string> = {
  Wechat: 'bg-emerald-50 text-emerald-600',
  Alipay: 'bg-primary-50 text-primary-600',
  Manual: 'bg-slate-100 text-slate-600',
}

export function getPaymentSourceLabel(source: PaymentSource | null | undefined): string {
  return (source && PAYMENT_SOURCE_LABELS[source]) || '未知来源'
}

export function getPaymentSourceBadgeClass(source: PaymentSource | null | undefined): string {
  return (source && PAYMENT_SOURCE_BADGES[source]) || PAYMENT_SOURCE_BADGES.Manual
}

export function getPaymentSourceTileClass(source: PaymentSource | null | undefined): string {
  return (source && PAYMENT_SOURCE_TILES[source]) || PAYMENT_SOURCE_TILES.Manual
}
