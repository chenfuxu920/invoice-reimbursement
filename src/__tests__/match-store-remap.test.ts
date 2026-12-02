import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))

import { createPinia, setActivePinia } from 'pinia'
import { useMatchStore } from '../stores/match'
import type { Invoice, MatchResult, PaymentRecord, Trip } from '../types'

function makeInvoice(id: string, amount = 30): Invoice {
  return {
    id,
    invoice_number: id === 'placeholder' ? '' : `INV-${id}`,
    amount,
    seller_name: id === 'placeholder' ? '市内交通' : '滴滴出行',
    item_name: '市内交通',
    date: '2026-05-20',
    category: 'CityTransport',
    source: { type: 'Pdf', path: `/x/${id}.pdf` },
    itineraries: [],
  }
}

function makePayment(id: string, amount: number): PaymentRecord {
  return {
    id,
    transaction_id: `TX-${id}`,
    transaction_time: '2026-05-20 09:00',
    amount,
    original_amount: amount,
    refund_amount: 0,
    discount: 0,
    merchant_name: '滴滴出行',
    source: 'Wechat',
    category: '交通',
    payment_method: '',
  }
}

function makeMatch(invoice: Invoice, payments: PaymentRecord[]): MatchResult {
  return {
    invoice_id: invoice.id,
    invoice,
    payment_ids: payments.map(p => p.id),
    payments,
    match_type: payments.length > 1 ? 'OneToMany' : 'OneToOne',
    confidence: 1,
    amount_diff: Math.abs(invoice.amount - payments.reduce((s, p) => s + p.amount, 0)),
    itinerary_payment_pairs: [],
  }
}

function makeTrip(id: string, match: MatchResult): Trip {
  return {
    id,
    destination: '北京',
    travelStart: '2026-05-20',
    travelEnd: '2026-05-22',
    hotelLevel: '',
    ticketIds: [],
    matches: [match],
  }
}

describe('matchStore 占位发票合并后的匹配迁移', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    invokeMock.mockReset()
  })

  it('占位发票的匹配记录改挂到真实发票上', () => {
    const store = useMatchStore()
    const pay = makePayment('p1', 30)
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)
    store.matches = [makeMatch(ph, [pay])]

    store.remapInvoiceId(ph.id, real.id, real)

    expect(store.matches).toHaveLength(1)
    expect(store.matches[0].invoice_id).toBe('real')
    expect(store.matches[0].invoice.id).toBe('real')
    expect(store.matches[0].payment_ids).toEqual(['p1'])
  })

  it('真实发票已有匹配时：付款合并去重，占位那条被丢弃', () => {
    const store = useMatchStore()
    const pay1 = makePayment('p1', 30)
    const pay2 = makePayment('p2', 12)
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)
    const realMatch = makeMatch(real, [pay1])
    store.matches = [makeMatch(ph, [pay2]), realMatch]

    store.remapInvoiceId(ph.id, real.id, real)

    expect(store.matches).toHaveLength(1)
    expect(store.matches[0].invoice_id).toBe('real')
    expect(store.matches[0].payment_ids).toEqual(['p1', 'p2'])
    // 金额差按合并后的付款重算：30 - (30 + 12) = 12
    expect(store.matches[0].amount_diff).toBeCloseTo(12)
  })

  it('趟内引用跟着换成真实发票', () => {
    const store = useMatchStore()
    const pay = makePayment('p1', 30)
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)
    const phMatch = makeMatch(ph, [pay])
    store.matches = [phMatch]
    store.trips = [makeTrip('t1', phMatch)]

    store.remapInvoiceId(ph.id, real.id, real)

    expect(store.trips[0].matches).toHaveLength(1)
    expect(store.trips[0].matches[0].invoice_id).toBe('real')
    expect(store.trips[0].matches[0].invoice.id).toBe('real')
  })

  it('同一趟里已经有真实发票时不留两份', () => {
    const store = useMatchStore()
    const pay1 = makePayment('p1', 30)
    const pay2 = makePayment('p2', 12)
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)
    const phMatch = makeMatch(ph, [pay2])
    const realMatch = makeMatch(real, [pay1])
    store.matches = [phMatch, realMatch]
    const trip = makeTrip('t1', phMatch)
    trip.matches.push(realMatch)
    store.trips = [trip]

    store.remapInvoiceId(ph.id, real.id, real)

    expect(store.trips[0].matches).toHaveLength(1)
    expect(store.trips[0].matches[0].invoice_id).toBe('real')
  })

  it('未归趟原因与未匹配列表跟着迁移', () => {
    const store = useMatchStore()
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)
    store.unmatchedInvoices = [ph]
    store.unassignedReasons = { placeholder: { invoice_id: 'placeholder', code: 'CityMismatch', detail: '打车城市不属于该趟' } }

    store.remapInvoiceId(ph.id, real.id, real)

    expect(store.unmatchedInvoices.some(i => i.id === 'placeholder')).toBe(false)
    expect(store.reasonFor('placeholder')).toBeUndefined()
    expect(store.reasonFor('real')?.detail).toBe('打车城市不属于该趟')
    expect(store.reasonFor('real')?.invoice_id).toBe('real')
  })

  it('没有匹配记录的占位发票不会报错', () => {
    const store = useMatchStore()
    const ph = makeInvoice('placeholder', 30)
    const real = makeInvoice('real', 30)

    expect(() => store.remapInvoiceId(ph.id, real.id, real)).not.toThrow()
    expect(store.matches).toHaveLength(0)
  })

  it('from 与 to 相同时不做任何事', () => {
    const store = useMatchStore()
    const inv = makeInvoice('inv', 30)
    const pay = makePayment('p1', 30)
    store.matches = [makeMatch(inv, [pay])]

    store.remapInvoiceId('inv', 'inv', inv)

    expect(store.matches).toHaveLength(1)
    expect(store.matches[0].payment_ids).toEqual(['p1'])
  })
})
