import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))

import { createPinia, setActivePinia } from 'pinia'
import { useMatchStore } from '../stores/match'
import type { Invoice, MatchResult } from '../types'

function makeInvoice(id: string, opts: Partial<Invoice> = {}): Invoice {
  return {
    id,
    invoice_number: '',
    amount: 100,
    seller_name: '',
    item_name: '',
    date: '2026-05-20',
    category: 'Train',
    source: { type: 'Manual' },
    itineraries: [],
    ...opts,
  }
}

function makeMatch(id: string, opts: Partial<Invoice> = {}): MatchResult {
  const invoice = makeInvoice(id, opts)
  return {
    invoice_id: id,
    invoice,
    payment_ids: [],
    payments: [],
    match_type: 'OneToOne',
    confidence: 1,
    amount_diff: 0,
    itinerary_payment_pairs: [],
  }
}

describe('matchStore 分趟逻辑', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    invokeMock.mockReset()
  })

  it('resegment 映射 trips 与 unassigned', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1', 't2'], invoice_ids: ['t1', 't2'],
      }],
      unassigned_ids: ['m1'],
    })
    const matches = [
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('t2', { departure_city: '上海', arrival_city: '长沙', travel_date: '2026-05-22' }),
      makeMatch('m1', { category: 'Meal' }),
    ]
    await store.resegment(matches, '')
    expect(store.trips).toHaveLength(1)
    expect(store.trips[0].destination).toBe('上海')
    expect(store.trips[0].travelStart).toBe('2026-05-20')
    expect(store.trips[0].travelEnd).toBe('2026-05-22')
    expect(store.trips[0].ticketIds).toEqual(['t1', 't2'])
    expect(store.trips[0].matches.map(m => m.invoice_id)).toEqual(['t1', 't2'])
    expect(store.unassigned.map(m => m.invoice_id)).toEqual(['m1'])
    expect(invokeMock).toHaveBeenCalledWith('segment_trips', {
      matchResults: matches,
      origin: null,
    })
  })

  it('resegment 携带 origin', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({ trips: [], unassigned_ids: ['t1'] })
    await store.resegment([makeMatch('t1')], '长沙')
    expect(invokeMock).toHaveBeenCalledWith('segment_trips', {
      matchResults: expect.anything(),
      origin: '长沙',
    })
  })

  it('无票据时兜底为单趟', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({ trips: [], unassigned_ids: ['m1', 'm2'] })
    const matches = [
      makeMatch('m1', { category: 'Meal' }),
      makeMatch('m2', { category: 'Hotel' }),
    ]
    await store.resegment(matches, '')
    expect(store.trips).toHaveLength(1)
    expect(store.trips[0].matches).toHaveLength(2)
    expect(store.unassigned).toHaveLength(0)
  })

  it('moveToTrip 移到另一趟/待调整', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] },
        { id: 'trip-2', destination: '成都', travel_start: '2026-06-01', travel_end: '2026-06-03', ticket_ids: ['t2'], invoice_ids: ['t2'] },
      ],
      unassigned_ids: [],
    })
    const matches = [makeMatch('t1'), makeMatch('t2')]
    await store.resegment(matches, '')

    store.moveToTrip('t1', 'trip-2')
    expect(store.trips[0].matches).toHaveLength(0)
    expect(store.trips[1].matches.map(m => m.invoice_id)).toEqual(['t2', 't1'])

    store.moveToTrip('t1', null)
    expect(store.unassigned.map(m => m.invoice_id)).toEqual(['t1'])

    store.moveToTrip('t1', 'trip-1')
    expect(store.trips[0].matches.map(m => m.invoice_id)).toEqual(['t1'])
    expect(store.unassigned).toHaveLength(0)
  })

  it('moveToTrip 同步票据 ticketIds', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] },
        { id: 'trip-2', destination: '成都', travel_start: '2026-06-01', travel_end: '2026-06-03', ticket_ids: ['t2'], invoice_ids: ['t2'] },
      ],
      unassigned_ids: [],
    })
    const matches = [makeMatch('t1'), makeMatch('t2')]
    await store.resegment(matches, '')

    store.moveToTrip('t1', 'trip-2')
    expect(store.trips[0].ticketIds).toEqual([])
    expect(store.trips[1].ticketIds).toEqual(['t2', 't1'])

    store.moveToTrip('t1', null)
    expect(store.trips[1].ticketIds).toEqual(['t2'])
    expect(store.unassigned.map(m => m.invoice_id)).toEqual(['t1'])

    store.moveToTrip('t1', 'trip-1')
    expect(store.trips[0].ticketIds).toEqual(['t1'])
    expect(store.unassigned).toHaveLength(0)
  })

  it('moveToTrip 非票据不改变 ticketIds', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1', 'm1'] },
      ],
      unassigned_ids: [],
    })
    const matches = [makeMatch('t1'), makeMatch('m1', { category: 'Meal' })]
    await store.resegment(matches, '')

    store.moveToTrip('m1', null)
    expect(store.trips[0].ticketIds).toEqual(['t1'])
    expect(store.unassigned.map(m => m.invoice_id)).toEqual(['m1'])
  })

  it('createTripFromTicket 从待调整票据新建出差', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({ trips: [], unassigned_ids: ['t1'] })
    const ticket = makeMatch('t1', {
      departure_city: '长沙', arrival_city: '武汉', travel_date: '2026-05-20',
    })
    await store.resegment([ticket], '')
    store.createTripFromTicket(ticket)
    expect(store.trips).toHaveLength(1)
    expect(store.trips[0].destination).toBe('武汉')
    expect(store.trips[0].travelStart).toBe('2026-05-20')
    expect(store.trips[0].travelEnd).toBe('2026-05-20')
    expect(store.trips[0].ticketIds).toEqual(['t1'])
    expect(store.unassigned).toHaveLength(0)
  })

  it('deleteInvoice(keepTrips) 删待调整发票：只掉这一条，趟次与人工归趟保留', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1'],
      }],
      unassigned_ids: ['m1', 'm2'],
      unassigned_reasons: [
        { invoice_id: 'm1', code: 'DateOutOfRange', detail: '开票日期不在任何一趟区间内' },
        { invoice_id: 'm2', code: 'DateOutOfRange', detail: '开票日期不在任何一趟区间内' },
      ],
    })
    const matches = [
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('m1', { category: 'Meal' }),
      makeMatch('m2', { category: 'Meal' }),
    ]
    await store.resegment(matches, '')
    // 人工把 m1 移进这一趟，删除 m2 不该把用户的归趟结果一起作废
    store.moveToTrip('m1', 'trip-1')

    store.deleteInvoice('m2', true)

    expect(store.matches.map(m => m.invoice_id)).toEqual(['t1', 'm1'])
    expect(store.trips).toHaveLength(1)
    expect(store.trips[0].matches.map(m => m.invoice_id)).toEqual(['t1', 'm1'])
    expect(store.needsSegmentation()).toBe(false)
    expect(store.unassigned).toHaveLength(0)
    // 只清掉被删发票自己的原因，其余保留
    expect(store.reasonFor('m2')).toBeUndefined()
    expect(store.reasonFor('m1')).toBeUndefined()
  })

  it('deleteInvoice 默认仍作废趟次（匹配页删除，匹配结果变了需重算）', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1'],
      }],
      unassigned_ids: ['m1'],
    })
    await store.resegment([makeMatch('t1'), makeMatch('m1', { category: 'Meal' })], '')

    store.deleteInvoice('m1')

    expect(store.trips).toHaveLength(0)
    expect(store.needsSegmentation()).toBe(true)
  })

  it('resegment 记录后端返回的未归趟原因', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1', 't2'], invoice_ids: ['t1', 't2'],
      }],
      unassigned_ids: ['m1', 't9'],
      unassigned_reasons: [
        { invoice_id: 'm1', code: 'DateOutOfRange', detail: '开票日期 2026-07-01，不在任何一趟出差区间内' },
        { invoice_id: 't9', code: 'NoReturnTicket', detail: '行程止于 武汉，未找到返回 长沙 的票据' },
      ],
    })
    const matches = [
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('t2', { departure_city: '上海', arrival_city: '长沙', travel_date: '2026-05-22' }),
      makeMatch('m1', { category: 'Meal' }),
      makeMatch('t9', { departure_city: '长沙', arrival_city: '武汉', travel_date: '2026-06-10' }),
    ]
    await store.resegment(matches, '')

    expect(store.reasonFor('m1')?.code).toBe('DateOutOfRange')
    expect(store.reasonFor('m1')?.detail).toContain('2026-07-01')
    expect(store.reasonFor('t9')?.code).toBe('NoReturnTicket')
  })

  // 旧后端不返回 unassigned_reasons 时不得崩溃：理由缺失应如实表现为 undefined
  it('resegment 兼容缺失 unassigned_reasons 的旧后端', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [],
      unassigned_ids: ['m1'],
    })
    await store.resegment([makeMatch('m1', { category: 'Meal' })], '')
    expect(store.reasonFor('m1')).toBeUndefined()
  })

  // 重分趟后原因必须刷新，否则已归趟的发票仍带着上一次的过时理由
  it('resegment 重跑后丢弃旧原因', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [],
      unassigned_ids: ['m1'],
      unassigned_reasons: [{ invoice_id: 'm1', code: 'DateOutOfRange', detail: '不在区间内' }],
    })
    await store.resegment([makeMatch('m1', { category: 'Meal' })], '')
    expect(store.reasonFor('m1')).toBeDefined()

    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1', 'm1'],
      }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('m1', { category: 'Meal' })], '')
    expect(store.reasonFor('m1')).toBeUndefined()
    expect(store.unassigned).toHaveLength(0)
  })

  it('moveToTrip 移出趟时补写原因，移回后清除', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] },
      ],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1')], '')

    store.moveToTrip('t1', null)
    expect(store.reasonFor('t1')?.code).toBe('MovedOut')
    expect(store.reasonFor('t1')?.detail).toContain('上海')

    store.moveToTrip('t1', 'trip-1')
    expect(store.reasonFor('t1')).toBeUndefined()
  })

  // 关键不变式：匹配与分趟是两步。匹配（含手动）只改发票↔支付，不得顺手分趟，
  // 否则"分趟在最后"不成立，会出现停在未分趟的半成品状态。
  it('manualMatch 不触发分趟，只标记待分趟', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1'],
      }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1')], '')

    // 分趟已发生一次；记录调用次数，断言手动匹配本身不再调后端分趟
    const segCallsBefore = invokeMock.mock.calls.filter(c => c[0] === 'segment_trips').length

    const h1 = makeMatch('h1', { category: 'Hotel' })
    invokeMock.mockResolvedValue(h1)
    await store.manualMatch(h1.invoice, [])

    // 匹配后不得再调 segment_trips
    const segCallsAfter = invokeMock.mock.calls.filter(c => c[0] === 'segment_trips').length
    expect(segCallsAfter).toBe(segCallsBefore)
    // 旧趟次作废，标记为需要分趟，交由导出页重算
    expect(store.trips).toHaveLength(0)
    expect(store.needsSegmentation()).toBe(true)
  })

  it('autoMatch 不再触发分趟', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      matched: [makeMatch('m1', { category: 'Meal' })],
      unmatched_invoices: [],
      unmatched_payments: [],
    })
    await store.autoMatch([], [])

    expect(invokeMock).not.toHaveBeenCalledWith('segment_trips', expect.anything())
    expect(store.needsSegmentation()).toBe(true)
  })

  it('分趟后 needsSegmentation 为假，再次进入导出页不会重算', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1'],
      }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1')], '')

    expect(store.needsSegmentation()).toBe(false)
    expect(invokeMock).toHaveBeenCalledTimes(1)
  })

  // 用户在导出页的人工调整不能被"重新进入页面"冲掉
  it('已分趟且未匹配时重复进入导出页不重算，保留人工调整', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] },
        { id: 'trip-2', destination: '成都', travel_start: '2026-06-01', travel_end: '2026-06-03', ticket_ids: ['t2'], invoice_ids: ['t2'] },
      ],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1'), makeMatch('t2')], '')

    // 人工把 t1 移到 trip-2
    store.moveToTrip('t1', 'trip-2')
    expect(store.needsSegmentation()).toBe(false)

    // 模拟再次进入导出页：needsSegmentation 为假 → 不重算，人工调整仍在
    expect(store.trips[1].matches.map(m => m.invoice_id)).toEqual(['t2', 't1'])
    expect(invokeMock).toHaveBeenCalledTimes(1)
  })

  it('改发票类别会作废趟次（类别决定归趟口径）', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{ id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1')], '')

    store.updateInvoiceCategory('t1', 'Flight')

    expect(store.needsSegmentation()).toBe(true)
  })

  it('手动移出/移回不影响分趟标记（导出页内调整，不算匹配变更）', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{ id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment([makeMatch('t1')], '')

    store.moveToTrip('t1', null)
    expect(store.needsSegmentation()).toBe(false)
  })

  it('clearMatches 清空未归趟原因', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [],
      unassigned_ids: ['m1'],
      unassigned_reasons: [{ invoice_id: 'm1', code: 'DateOutOfRange', detail: '不在区间内' }],
    })
    await store.resegment([makeMatch('m1', { category: 'Meal' })], '')
    expect(store.reasonFor('m1')).toBeDefined()

    store.clearMatches()
    expect(store.reasonFor('m1')).toBeUndefined()
  })

  it('createTripFromTicket 守卫：已在 trip 中的票据不重复归入', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValue({
      trips: [
        { id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22', ticket_ids: ['t1'], invoice_ids: ['t1'] },
        { id: 'trip-2', destination: '成都', travel_start: '2026-06-01', travel_end: '2026-06-03', ticket_ids: ['t2'], invoice_ids: ['t2'] },
      ],
      unassigned_ids: [],
    })
    const matches = [makeMatch('t1'), makeMatch('t2')]
    await store.resegment(matches, '')

    store.moveToTrip('t1', 'trip-2')
    store.createTripFromTicket(store.trips[1].matches[0])

    expect(store.trips).toHaveLength(2)
    expect(store.trips[1].matches.map(m => m.invoice_id)).toEqual(['t2', 't1'])
    expect(store.unassigned).toHaveLength(0)
  })

  it('updateMatchInvoice 就地更新匹配中的发票（趟内同步）', () => {
    const store = useMatchStore()
    const m = makeMatch('t1', { category: 'Hotel' })
    store.matches.push(m)
    store.trips.push({
      id: 'trip-1', destination: '上海', travelStart: '2026-05-20', travelEnd: '2026-05-22',
      hotelLevel: '其他人员', ticketIds: ['t1'], matches: [m],
    })

    store.updateMatchInvoice({ ...m.invoice, amount: 999 })

    expect(store.matches[0].invoice.amount).toBe(999)
    expect(store.trips[0].matches[0].invoice.amount).toBe(999)
  })

  // 匹配改动后趟次作废、进入待分趟；由导出页重算后再断言归趟结果
  it('手动补匹配作废趟次，重分趟后新发票按规则归入', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1', 't2'], invoice_ids: ['t1', 't2'],
      }],
      unassigned_ids: [],
    })
    await store.resegment([
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('t2', { departure_city: '上海', arrival_city: '长沙', travel_date: '2026-05-22' }),
    ], '')

    const hotel = makeMatch('h1', { category: 'Hotel', date: '2026-05-21' })
    invokeMock.mockResolvedValue(hotel)
    await store.manualMatch(hotel.invoice, [])
    expect(store.trips).toHaveLength(0)

    // 导出页进入时重算：住宿日期落在趟内，应归入该趟
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1', 't2'], invoice_ids: ['t1', 't2', 'h1'],
      }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment(store.matches, '')

    expect(store.trips[0].matches.map(m => m.invoice_id)).toEqual(['t1', 't2', 'h1'])
    expect(store.unassigned).toHaveLength(0)
  })

  it('调整已归趟发票的匹配：趟次作废，重分趟后新匹配进入对应趟', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1', 'h1'],
      }],
      unassigned_ids: [],
    })
    const matches = [
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('h1', { category: 'Hotel' }),
    ]
    await store.resegment(matches, '')

    const updated = makeMatch('h1', { category: 'Hotel', amount: 888 })
    invokeMock.mockResolvedValue(updated)
    await store.manualMatch(matches[1].invoice, [])
    expect(store.matches).toContainEqual(updated)
    expect(store.trips).toHaveLength(0)
    expect(store.needsSegmentation()).toBe(true)

    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1', 'h1'],
      }],
      unassigned_ids: [],
      unassigned_reasons: [],
    })
    await store.resegment(store.matches, '')

    expect(store.trips[0].matches).toHaveLength(2)
    // store 状态是响应式代理，用内容断言重分趟后的新匹配对象
    expect(store.trips[0].matches[1].invoice.amount).toBe(888)
    expect(store.unassigned).toHaveLength(0)
  })

  it('取消匹配后发票不再留在趟内，也不进待调整', async () => {
    const store = useMatchStore()
    invokeMock.mockResolvedValueOnce({
      trips: [{
        id: 'trip-1', destination: '上海', travel_start: '2026-05-20', travel_end: '2026-05-22',
        ticket_ids: ['t1'], invoice_ids: ['t1', 'h1'],
      }],
      unassigned_ids: [],
    })
    const matches = [
      makeMatch('t1', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-05-20' }),
      makeMatch('h1', { category: 'Hotel' }),
    ]
    await store.resegment(matches, '')

    store.unmatchInvoice('h1')

    expect(store.matches.map(m => m.invoice_id)).toEqual(['t1'])
    expect(store.trips[0].matches.map(m => m.invoice_id)).toEqual(['t1'])
    expect(store.unassigned).toHaveLength(0)
    expect(store.unmatchedInvoices.map(i => i.id)).toEqual(['h1'])
  })

  it('未归趟票据可新建出差（分趟后剩单程的场景）', async () => {
    const store = useMatchStore()
    // 后端判定：长沙→上海 缺返程票，整链进待调整
    invokeMock.mockResolvedValueOnce({
      trips: [],
      unassigned_ids: ['t9'],
      unassigned_reasons: [{ invoice_id: 't9', code: 'NoReturnTicket', detail: '行程止于 上海，未找到返回 长沙 的票据' }],
    })
    const t9 = makeMatch('t9', { departure_city: '长沙', arrival_city: '上海', travel_date: '2026-06-01' })
    await store.resegment([t9], '')

    expect(store.unassigned.map(m => m.invoice_id)).toEqual(['t9'])

    store.createTripFromTicket(store.unassigned[0])
    expect(store.trips).toHaveLength(1)
    expect(store.trips[0].ticketIds).toEqual(['t9'])
    expect(store.unassigned).toHaveLength(0)
    // 已归趟，理由应清除
    expect(store.reasonFor('t9')).toBeUndefined()
  })
})
