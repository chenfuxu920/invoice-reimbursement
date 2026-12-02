/**
 * 行程单 ↔ 网约车发票的「跨批次」配对修复。
 *
 * ## 为什么需要它
 *
 * 后端 `pair_invoices_with_itineraries` 只在**一次解析批次内**配对：批里找不到金额相符的
 * 发票时，它会造一张占位发票（`seller_name="市内交通"`、无发票号、`itinerary_file` 指向
 * 行程单），至少让行程明细不丢。
 *
 * 桌面端一次拖入整个报销文件夹，发票和行程单同批到达，所以几乎不会留下占位发票。
 * 手机上每个文件是单独进来的（分享一条、从文件管理器打开一条、收件箱再补一条），于是：
 *
 *   - 先导入行程单 → 批里没有发票 → 生成占位发票；
 *   - 后导入发票 → 这一批只有它自己，不会回头认领那张占位发票。
 *
 * 结果就是用户看到的「行程单自己形成了一张没有发票号的空发票」，报销时对不上账。
 *
 * ## 做法
 *
 * 把配对提升到**发票集合级别**：每批解析完（以及每次启动）做一次全量重配——
 * 把占位发票的行程明细并回金额相符的真实发票，再删掉占位发票。
 *
 * 算法是**幂等**的：已经配对好的数据再执行一遍不产生任何改动，所以可以无脑地在
 * 每个导入出口和启动流程里调用。
 */

import type { Invoice } from '../types'

/**
 * 后端给「没配上发票的行程单」生成的占位发票，销售方固定为这个字符串
 * （见 Rust `pdf/invoice_pipeline.rs` 的 `pair_invoices_with_itineraries`）。
 */
export const PLACEHOLDER_SELLER = '市内交通'

/** 金额精确匹配容差（元）：行程单带印制合计时，后端就是按分匹配的 */
const EXACT_TOLERANCE = 0.01

/** 金额宽松匹配容差（元）：与后端 `pair_invoices_with_itineraries` 的回退值一致 */
const LOOSE_TOLERANCE = 2.0

/**
 * 这张发票是不是「行程单没配上发票」时留下的占位记录。
 *
 * 四个条件缺一不可：有行程明细、没有发票号、销售方是占位固定值、命中行程单文件。
 * 用户一旦给占位发票补上发票号（详情页可编辑），它就被当成真实发票，不再被合并。
 */
export function isItineraryPlaceholder(inv: Invoice): boolean {
  return (
    inv.itineraries.length > 0 &&
    inv.invoice_number.trim() === '' &&
    inv.seller_name === PLACEHOLDER_SELLER &&
    Boolean(inv.itinerary_file)
  )
}

/** 一次占位发票 → 真实发票的迁移，供调用方同步匹配/分趟数据 */
export interface PairingRemap {
  from: string
  to: string
  invoice: Invoice
}

/** 一次重配的结果 */
export interface PairingResult {
  /** 成功合并到真实发票、被删掉的占位发票数 */
  merged: number
  /** 判定为「同一份行程单被重复识别」而直接丢弃的占位记录数 */
  dropped: number
  /** 合并明细：占位发票 id → 真实发票。调用方据此把匹配关系搬过去 */
  remaps: PairingRemap[]
}

/**
 * 把占位发票的行程明细合并回金额相符的真实发票。
 *
 * 直接原地修改传入的数组（store 里的 `invoices` 是 `ref`，原地增删同样触发响应式）。
 * 没有可处理的项时数组一个字节都不动。
 */
export function reconcileItineraryPairing(invoices: Invoice[]): PairingResult {
  const result: PairingResult = { merged: 0, dropped: 0, remaps: [] }
  const placeholders = invoices.filter(isItineraryPlaceholder)
  if (placeholders.length === 0) return result

  /** 已经被占位发票认领的真实发票 id —— 防止两张占位发票抢同一张 */
  const claimed = new Set<string>()
  /** 已合并/已丢弃、待删除的占位发票 id */
  const consumed = new Set<string>()

  for (const ph of placeholders) {
    // 同一份行程单被「重新识别」过：真实发票早就认领了它，这张占位记录是重复产物。
    // 不清理的话每次重新识别都会在收集箱里多一张金额相同的空发票。
    // 注意判据只能看**真实发票**——两条占位记录之间不能互相判重。
    if (
      invoices.some(
        inv =>
          inv.id !== ph.id &&
          !isItineraryPlaceholder(inv) &&
          inv.itineraries.length > 0 &&
          inv.itinerary_file === ph.itinerary_file,
      )
    ) {
      consumed.add(ph.id)
      result.dropped += 1
      continue
    }

    // 先按分精确匹配；找不到再放宽到 2 元（与后端的回退逻辑一致）
    const target =
      findTarget(invoices, ph, claimed, EXACT_TOLERANCE) ??
      findTarget(invoices, ph, claimed, LOOSE_TOLERANCE)
    if (!target) continue

    target.itineraries = ph.itineraries
    target.itinerary_file = ph.itinerary_file ?? null
    target.category = 'CityTransport'
    claimed.add(target.id)
    consumed.add(ph.id)
    result.merged += 1
    result.remaps.push({ from: ph.id, to: target.id, invoice: target })
  }

  if (consumed.size === 0) return result

  // 倒着删，避免下标错位
  for (let i = invoices.length - 1; i >= 0; i--) {
    if (consumed.has(invoices[i].id)) invoices.splice(i, 1)
  }
  return result
}

/**
 * 找一张可以接收这些行程明细的发票：金额相符、还没有行程明细、没被别人认领。
 *
 * `itineraries.length === 0` 天然排除了占位发票自己（它一定有行程明细）。
 */
function findTarget(
  invoices: Invoice[],
  ph: Invoice,
  claimed: Set<string>,
  tolerance: number,
): Invoice | undefined {
  return invoices.find(
    inv =>
      inv.id !== ph.id &&
      !claimed.has(inv.id) &&
      inv.itineraries.length === 0 &&
      Math.abs(inv.amount - ph.amount) <= tolerance,
  )
}
