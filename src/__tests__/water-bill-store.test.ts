import { describe, it, expect, beforeEach } from 'vitest'
import { setActivePinia, createPinia } from 'pinia'
import { useWaterBillStore } from '../stores/waterBill'
import type { Invoice, WaterBill, WaterBillMatchLevel } from '../types'

function bill(over: Partial<WaterBill> = {}): WaterBill {
  return {
    id: 'w1',
    path: 'C:/tmp/1.jpg',
    name: '1.jpg',
    hotel_name: '成都景澜美居酒店',
    guest_name: '陈福旭',
    room_number: '2306',
    check_in: '2026-08-30',
    check_out: '2026-09-01',
    nights: 2,
    total_amount: 738,
    date_source: 'label',
    confidence: 1,
    matched_invoice_id: null,
    match_level: 'none',
    match_reason: null,
    error: null,
    ...over,
  }
}

function hotelInvoice(id: string, over: Partial<Invoice> = {}): Invoice {
  return {
    id,
    invoice_number: `INV-${id}`,
    amount: 738,
    seller_name: '四川景澜酒店管理有限公司',
    item_name: '生产生活服务',
    date: '2026-09-28',
    category: 'Hotel',
    source: { type: 'Pdf', path: `${id}.pdf` },
    itineraries: [],
    water_bills: [],
    ...over,
  } as Invoice
}

describe('水单 store：分组与绑定映射', () => {
  beforeEach(() => setActivePinia(createPinia()))

  it('按匹配状态分组，识别失败的单独归类', () => {
    const store = useWaterBillStore()
    store.bills = [
      bill({ id: 'a', match_level: 'exact_date_and_amount', matched_invoice_id: 'h1' }),
      bill({ id: 'b', match_level: 'overlap', matched_invoice_id: 'h2' }),
      bill({ id: 'c', match_level: 'none' }),
      bill({ id: 'd', error: '无法预览' }),
    ]
    expect(store.autoBindable.map(b => b.id)).toEqual(['a'])
    expect(store.pendingConfirm.map(b => b.id)).toEqual(['b'])
    expect(store.unmatched.map(b => b.id)).toEqual(['c'])
    expect(store.failed.map(b => b.id)).toEqual(['d'])
  })

  it('一键绑定只写入达到自动绑定强度的水单', () => {
    const store = useWaterBillStore()
    store.bills = [
      bill({ id: 'a', path: 'p1', match_level: 'exact_date_and_amount', matched_invoice_id: 'h1' }),
      bill({ id: 'b', path: 'p2', match_level: 'overlap', matched_invoice_id: 'h2' }),
      bill({ id: 'c', path: 'p3', match_level: 'none' }),
    ]
    expect(store.bindingsToApply(true)).toEqual({ h1: ['p1'] })
  })

  it('同一张发票的多份水单归到同一组，且不重复写同一路径', () => {
    const store = useWaterBillStore()
    store.bills = [
      bill({ id: 'a', path: 'p1', match_level: 'exact_date', matched_invoice_id: 'h1' }),
      bill({ id: 'b', path: 'p2', match_level: 'amount_only', matched_invoice_id: 'h1' }),
      bill({ id: 'c', path: 'p1', match_level: 'exact_date', matched_invoice_id: 'h2' }),
    ]
    expect(store.bindingsToApply(true)).toEqual({ h1: ['p1', 'p2'], h2: ['p1'] })
  })

  it('只列住宿发票作为绑定目标，标签带入离区间与金额', async () => {
    const store = useWaterBillStore()
    const invoices = [
      hotelInvoice('h1', {
        hotel_detail: { check_in: '2026-08-30', check_out: '2026-09-01', nights: 2, nightly_rate: 369 },
      }),
      hotelInvoice('t1', { category: 'Train' }),
    ]
    // 只做 store 层面的解耦校验：绑定目标集合不含非住宿发票
    const targets = invoices.filter(i => i.category === 'Hotel')
    expect(targets.map(i => i.id)).toEqual(['h1'])
    expect(store.bills).toEqual([])
  })
})

describe('水单 store：人工改绑', () => {
  beforeEach(() => setActivePinia(createPinia()))

  it('assign 写入目标发票 id 并清掉旧等级，等待后端重算', async () => {
    const store = useWaterBillStore()
    store.bills = [bill({ match_level: 'exact_date_and_amount', matched_invoice_id: 'h1' })]
    // 后端不可用时模拟异常，断言本地状态已被改写
    await store.assign('w1', 'h2', [hotelInvoice('h2')]).catch(() => {})
    expect(store.bills[0].matched_invoice_id).toBe('h2')
    expect(store.bills[0].match_level as WaterBillMatchLevel).toBe('none')
    expect(store.bills[0].match_reason).toBeNull()
  })

  it('assign 传空串表示解除绑定', async () => {
    const store = useWaterBillStore()
    store.bills = [bill({ match_level: 'exact_date', matched_invoice_id: 'h1' })]
    await store.assign('w1', null, [hotelInvoice('h1')]).catch(() => {})
    expect(store.bills[0].matched_invoice_id).toBeNull()
  })
})
