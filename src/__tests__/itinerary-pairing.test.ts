import { describe, it, expect } from 'vitest'
import {
  isItineraryPlaceholder,
  reconcileItineraryPairing,
} from '../composables/itineraryPairing'
import type { Invoice, Itinerary } from '../types'

let seq = 0
function nextId(prefix: string): string {
  seq += 1
  return `${prefix}-${seq}`
}

function makeItinerary(amount: number, over: Partial<Itinerary> = {}): Itinerary {
  return {
    date_time: '2026-11-20 09:12',
    provider: '滴滴出行',
    pickup: '天府三街',
    dropoff: '天府广场',
    amount,
    incomplete_fields: [],
    row_pos: null,
    ...over,
  }
}

/** 真实发票（滴滴电子发票这类） */
function makeInvoice(over: Partial<Invoice> = {}): Invoice {
  return {
    id: nextId('inv'),
    invoice_number: '26517000000383784514',
    amount: 30,
    seller_name: '滴滴出行科技有限公司',
    item_name: '运输服务',
    date: '2026-11-20',
    category: 'CityTransport',
    source: { type: 'Pdf', path: '/library/blobs/ab/滴滴电子发票.pdf' },
    itineraries: [],
    itinerary_file: null,
    ...over,
  }
}

/** 后端为「没配上发票的行程单」生成的占位发票 */
function makePlaceholder(total: number, over: Partial<Invoice> = {}): Invoice {
  return makeInvoice({
    invoice_number: '',
    amount: total,
    seller_name: '市内交通',
    item_name: '市内交通',
    date: '0001-01-01',
    category: 'CityTransport',
    source: { type: 'Pdf', path: '/library/blobs/cd/滴滴行程单.pdf' },
    itineraries: [makeItinerary(total - 12.5), makeItinerary(12.5)],
    itinerary_file: '滴滴行程单.pdf',
    ...over,
  })
}

describe('isItineraryPlaceholder', () => {
  it('识别占位发票', () => {
    expect(isItineraryPlaceholder(makePlaceholder(30))).toBe(true)
  })

  it('有发票号的不是占位', () => {
    const inv = makePlaceholder(30, { invoice_number: '12345678' })
    expect(isItineraryPlaceholder(inv)).toBe(false)
  })

  it('没有行程明细的不是占位', () => {
    const inv = makePlaceholder(30, { itineraries: [] })
    expect(isItineraryPlaceholder(inv)).toBe(false)
  })

  it('销售方不是「市内交通」的不是占位', () => {
    const inv = makePlaceholder(30, { seller_name: '滴滴出行科技有限公司' })
    expect(isItineraryPlaceholder(inv)).toBe(false)
  })
})

describe('reconcileItineraryPairing', () => {
  // 手机上最典型的场景：行程单先到、发票后到
  it('行程单先入库、发票后入库时自动关联，并删掉占位发票', () => {
    const inv = makeInvoice({ amount: 30 })
    const ph = makePlaceholder(30)
    const invoices = [ph, inv]

    expect(reconcileItineraryPairing(invoices).merged).toBe(1)

    expect(invoices).toHaveLength(1)
    expect(invoices[0].id).toBe(inv.id)
    expect(invoices[0].itineraries).toHaveLength(2)
    expect(invoices[0].itinerary_file).toBe('滴滴行程单.pdf')
    expect(invoices[0].category).toBe('CityTransport')
  })

  it('没有占位发票时不动数组', () => {
    const a = makeInvoice({ amount: 30 })
    const b = makeInvoice({ amount: 88, invoice_number: '9988' })
    const invoices = [a, b]
    const snapshot = JSON.parse(JSON.stringify(invoices))

    expect(reconcileItineraryPairing(invoices).merged).toBe(0)
    expect(invoices).toEqual(snapshot)
  })

  it('已经配对好的发票不重复挂行程', () => {
    const paired = makeInvoice({
      amount: 30,
      itineraries: [makeItinerary(30)],
      itinerary_file: '滴滴行程单.pdf',
    })
    const invoices = [paired]
    expect(reconcileItineraryPairing(invoices).merged).toBe(0)
    expect(invoices[0].itineraries).toHaveLength(1)
  })

  it('金额差超过 2 元不合并', () => {
    const inv = makeInvoice({ amount: 52.5 })
    const ph = makePlaceholder(30)
    const invoices = [ph, inv]

    expect(reconcileItineraryPairing(invoices).merged).toBe(0)
    expect(invoices).toHaveLength(2)
  })

  it('金额在 2 元宽松容差内会合并', () => {
    const inv = makeInvoice({ amount: 31.5 })
    const ph = makePlaceholder(30)
    const invoices = [ph, inv]

    expect(reconcileItineraryPairing(invoices).merged).toBe(1)
    expect(invoices).toHaveLength(1)
    expect(invoices[0].itineraries).toHaveLength(2)
  })

  it('精确匹配优先于宽松匹配', () => {
    const loose = makeInvoice({ amount: 31.5 })
    const exact = makeInvoice({ amount: 30 })
    const ph = makePlaceholder(30)
    const invoices = [loose, exact, ph]

    expect(reconcileItineraryPairing(invoices).merged).toBe(1)
    expect(invoices).toHaveLength(2)
    expect(exact.itineraries).toHaveLength(2)
    expect(loose.itineraries).toHaveLength(0)
  })

  it('多张同额发票与多张行程单一一配对，不重复认领', () => {
    const inv1 = makeInvoice({ amount: 30 })
    const inv2 = makeInvoice({ amount: 30, invoice_number: '26517000000383784515' })
    const ph1 = makePlaceholder(30, { itinerary_file: '滴滴行程单-1.pdf' })
    const ph2 = makePlaceholder(30, { itinerary_file: '滴滴行程单-2.pdf' })
    const invoices = [ph1, ph2, inv1, inv2]

    expect(reconcileItineraryPairing(invoices).merged).toBe(2)
    expect(invoices).toHaveLength(2)
    expect(inv1.itineraries).toHaveLength(2)
    expect(inv2.itineraries).toHaveLength(2)
  })

  it('找不到发票的占位发票保留下来，等后续导入再配', () => {
    const ph = makePlaceholder(30)
    const invoices = [ph]

    expect(reconcileItineraryPairing(invoices).merged).toBe(0)
    expect(invoices).toHaveLength(1)
    // 之后再来了金额相符的发票 → 这一轮就能合上
    const later = makeInvoice({ amount: 30 })
    invoices.push(later)
    expect(reconcileItineraryPairing(invoices).merged).toBe(1)
    expect(invoices).toHaveLength(1)
    expect(invoices[0].id).toBe(later.id)
  })

  it('幂等：连续执行两次结果一致', () => {
    const inv = makeInvoice({ amount: 30 })
    const invoices = [makePlaceholder(30), inv]

    expect(reconcileItineraryPairing(invoices).merged).toBe(1)
    const snapshot = JSON.parse(JSON.stringify(invoices))
    expect(reconcileItineraryPairing(invoices).merged).toBe(0)
    expect(invoices).toEqual(snapshot)
  })

  // 同一份行程单点两次「重新识别」会再生成一条占位记录，必须清掉
  it('重复识别同一份行程单产生的占位记录会被丢弃', () => {
    const inv = makeInvoice({ amount: 30 })
    const first = makePlaceholder(30)
    const invoices = [first, inv]
    expect(reconcileItineraryPairing(invoices).merged).toBe(1)
    expect(invoices).toHaveLength(1)

    // 用户又对同一份行程单文件点了一次「重新识别」
    invoices.push(makePlaceholder(30))
    const again = reconcileItineraryPairing(invoices)
    expect(again.merged).toBe(0)
    expect(again.dropped).toBe(1)
    expect(invoices).toHaveLength(1)
    expect(invoices[0].itineraries).toHaveLength(2)
  })

  it('两张不同行程单文件不会被当成重复记录', () => {
    const inv = makeInvoice({ amount: 30 })
    const paired = makeInvoice({
      amount: 30,
      itineraries: [makeItinerary(30)],
      itinerary_file: '行程单A.pdf',
    })
    const other = makePlaceholder(30, { itinerary_file: '行程单B.pdf' })
    const invoices = [paired, other, inv]

    const res = reconcileItineraryPairing(invoices)
    expect(res.dropped).toBe(0)
    expect(res.merged).toBe(1)
    expect(invoices).toHaveLength(2)
  })
})
