import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
const saveMock = vi.fn()

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({
  save: (...args: unknown[]) => saveMock(...args),
}))

import {
  collectTripMaterials,
  exportTripMaterials,
  tripMaterialsTitle,
  tripMaterialsZipName,
} from '../composables/tripMaterials'
import type { Invoice, MatchResult, Trip } from '../types'
import type { LibraryFile } from '../types/library'

function invoice(over: Partial<Invoice> = {}): Invoice {
  return {
    id: 'inv-1',
    invoice_number: 'INV-1',
    amount: 100,
    seller_name: '某酒店',
    item_name: '住宿服务',
    date: '2026-05-10',
    category: 'Hotel',
    source: { type: 'Pdf', path: 'C:/data/library/blobs/aaa/住宿发票.pdf' },
    itineraries: [],
    ...over,
  }
}

function match(inv: Invoice): MatchResult {
  return {
    invoice_id: inv.id,
    invoice: inv,
    payment_ids: [],
    payments: [],
    match_type: 'OneToOne',
    confidence: 1,
    amount_diff: 0,
  }
}

function trip(over: Partial<Trip> = {}): Trip {
  return {
    id: 'trip-1',
    destination: '成都',
    travelStart: '2026-05-06',
    travelEnd: '2026-05-15',
    hotelLevel: '',
    ticketIds: [],
    matches: [],
    ...over,
  }
}

function libraryFile(over: Partial<LibraryFile> = {}): LibraryFile {
  return {
    id: 'f1',
    name: '账单.xlsx',
    path: 'C:/data/library/blobs/bbb/账单.xlsx',
    size: 1024,
    hash: 'bbb',
    kind: 'bill',
    addedAt: 1_700_000_000_000,
    source: 'share',
    ...over,
  }
}

describe('collectTripMaterials：一趟行程的原始素材清单', () => {
  it('收发票原件、行程单、水单三类票据', () => {
    const inv = invoice({
      source: { type: 'Pdf', path: 'C:/lib/blobs/aaa/滴滴发票.pdf' },
      itinerary_file: '滴滴行程单.pdf',
      water_bills: ['C:/tmp/水单1.jpg', 'C:/tmp/水单2.pdf'],
    })
    const entries = collectTripMaterials(trip({ matches: [match(inv)] }), [])

    expect(entries).toEqual([
      { path: 'C:/lib/blobs/aaa/滴滴发票.pdf', name: '滴滴发票.pdf', folder: '发票' },
      { name: '滴滴行程单.pdf', folder: '行程单' },
      { path: 'C:/tmp/水单1.jpg', name: '水单1.jpg', folder: '水单' },
      { path: 'C:/tmp/水单2.pdf', name: '水单2.pdf', folder: '水单' },
    ])
  })

  it('手动补录的发票没有原件，不产生条目', () => {
    const inv = invoice({ source: { type: 'Manual' } })
    expect(collectTripMaterials(trip({ matches: [match(inv)] }), [])).toEqual([])
  })

  it('文件库里全部账单都进「账单」目录（与行程匹配无关）', () => {
    const entries = collectTripMaterials(trip(), [
      libraryFile({ id: 'b1', name: '微信账单.xlsx', kind: 'bill' }),
      libraryFile({
        id: 'b2',
        name: '支付宝账单.csv',
        path: 'C:/data/library/blobs/ccc/支付宝账单.csv',
        kind: 'bill',
      }),
      libraryFile({
        id: 'i1',
        name: '发票.pdf',
        path: 'C:/data/library/blobs/ddd/发票.pdf',
        kind: 'invoice',
      }),
    ])
    expect(entries.map(e => `${e.folder}/${e.name}`)).toEqual([
      '账单/微信账单.xlsx',
      '账单/支付宝账单.csv',
    ])
  })

  it('同一份原件被多张发票引用时只出现一次', () => {
    // 一份行程单对多张发票、同一张水单被重复添加，都不该在包里变成两份
    const a = invoice({
      id: 'a',
      source: { type: 'Pdf', path: 'C:/lib/blobs/x/滴滴行程单.pdf' },
      itinerary_file: '滴滴行程单.pdf',
    })
    const b = invoice({
      id: 'b',
      source: { type: 'Pdf', path: 'C:/lib/blobs/x/滴滴行程单.pdf' },
      itinerary_file: '滴滴行程单.pdf',
      water_bills: ['C:/tmp/水单.jpg', 'C:/tmp/水单.jpg'],
    })
    const entries = collectTripMaterials(trip({ matches: [match(a), match(b)] }), [])
    // 前端按路径/文件名去重后剩 3 条；「发票原件」与「行程单」指向同一份文件时，
    // 由后端按解析出的真实路径再去一次重（见 trip_materials 的 Rust 单测）
    expect(entries.map(e => e.folder)).toEqual(['发票', '行程单', '水单'])
  })

  it('行程单即使存的是完整路径也只取文件名', () => {
    const inv = invoice({ itinerary_file: 'C:/somewhere/滴滴行程单.pdf' })
    const entries = collectTripMaterials(trip({ matches: [match(inv)] }), [])
    expect(entries.find(e => e.folder === '行程单')?.name).toBe('滴滴行程单.pdf')
  })
})

describe('zip 命名与清单标题', () => {
  it('按目的地 + 起止日期命名', () => {
    expect(tripMaterialsZipName(trip())).toBe('行程原始素材_成都_20260506-20260515.zip')
  })

  it('目的地或日期缺失时用中性兜底', () => {
    const name = tripMaterialsZipName(trip({ destination: '', travelStart: '', travelEnd: '' }))
    expect(name).toMatch(/^行程原始素材_未设置目的地_\d{8}\.zip$/)
  })

  it('标题带发票张数与合计金额', () => {
    const t = trip({ matches: [match(invoice({ id: 'a', amount: 100 })), match(invoice({ id: 'b', amount: 23.4 }))] })
    expect(tripMaterialsTitle(t)).toBe('成都 · 2026-05-06 至 2026-05-15 · 发票 2 张 · 合计 ¥123.40')
  })
})

describe('exportTripMaterials：两端交付方式', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    saveMock.mockReset()
  })

  const result = { path: 'C:/out/a.zip', count: 3, missing: [], shared: false }

  it('桌面：先另存为，把用户选的路径交给后端', async () => {
    saveMock.mockResolvedValue('C:/out/我的素材.zip')
    invokeMock.mockResolvedValue(result)

    const outcome = await exportTripMaterials(
      trip({ matches: [match(invoice())] }),
      [],
      false,
    )

    expect(saveMock).toHaveBeenCalledWith({
      defaultPath: '行程原始素材_成都_20260506-20260515.zip',
      filters: [{ name: 'ZIP 压缩包', extensions: ['zip'] }],
    })
    expect(invokeMock).toHaveBeenCalledWith('export_trip_materials', {
      entries: [{ path: 'C:/data/library/blobs/aaa/住宿发票.pdf', name: '住宿发票.pdf', folder: '发票' }],
      zipName: '行程原始素材_成都_20260506-20260515.zip',
      title: '成都 · 2026-05-06 至 2026-05-15 · 发票 1 张 · 合计 ¥100.00',
      outputPath: 'C:/out/我的素材.zip',
    })
    expect(outcome).toEqual({ cancelled: false, empty: false, result })
  })

  it('桌面：用户取消时什么也不做', async () => {
    saveMock.mockResolvedValue(null)
    const outcome = await exportTripMaterials(trip({ matches: [match(invoice())] }), [], false)

    expect(outcome.cancelled).toBe(true)
    expect(invokeMock).not.toHaveBeenCalled()
  })

  it('移动端：不弹另存为，交给后端落导出目录再走分享', async () => {
    invokeMock.mockResolvedValue({ ...result, shared: true })

    const outcome = await exportTripMaterials(trip({ matches: [match(invoice())] }), [], true)

    expect(saveMock).not.toHaveBeenCalled()
    expect(invokeMock).toHaveBeenCalledWith('export_trip_materials', {
      entries: [{ path: 'C:/data/library/blobs/aaa/住宿发票.pdf', name: '住宿发票.pdf', folder: '发票' }],
      zipName: '行程原始素材_成都_20260506-20260515.zip',
      title: '成都 · 2026-05-06 至 2026-05-15 · 发票 1 张 · 合计 ¥100.00',
    })
    expect(outcome.result?.shared).toBe(true)
  })

  it('没有任何素材时不打空包', async () => {
    const outcome = await exportTripMaterials(trip(), [], true)

    expect(outcome.empty).toBe(true)
    expect(invokeMock).not.toHaveBeenCalled()
  })
})
