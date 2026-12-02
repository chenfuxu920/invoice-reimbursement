import { invoke } from '@tauri-apps/api/core'
import { isMobile } from './platform'
import type { Trip } from '../types'
import type { LibraryFile, MaterialEntry, TripMaterialsExportResult } from '../types/library'

/**
 * 行程原始素材打包导出。
 *
 * ## 为什么需要它
 *
 * 文件在手机上是一条一条进来的（微信分享、文件管理器「用其他应用打开」、SAF 选目录），
 * 落进持久文件库后就没有「这是哪趟行程的哪张票」这个视角了。报销时真正要交付的是
 * 「这趟出差的原始票据」，所以按行程把原件重新归拢成一个 zip 才有意义。
 *
 * ## 前端只收集「引用」，不解析路径
 *
 * 发票原件有绝对路径，但**行程单只有文件名**（`invoice.itinerary_file` 是
 * `doc.file_name`），水单还可能是已经失效的缓存路径。所以这里只负责说出「我要哪个文件、
 * 归到哪个目录」，由后端统一做「路径存在就用 → 否则按名字回文件库找 → 都没有就记缺失」
 * 的解析，一份规则、一处实现。
 */

/** zip 内的分类目录 */
export const MATERIAL_FOLDER = {
  invoice: '发票',
  itinerary: '行程单',
  waterBill: '水单',
  bill: '账单',
} as const

export interface TripMaterialsOutcome {
  /** 用户在另存为里点了取消 */
  cancelled: boolean
  /** 这趟行程没有任何可打包的素材 */
  empty: boolean
  result?: TripMaterialsExportResult
}

/** 取路径末段（兼容 Windows 反斜杠与 Android 正斜杠） */
export function baseName(path: string): string {
  return path.replace(/\\/g, '/').split('/').pop() || path
}

/** 去重键：有绝对路径按路径（大小写不敏感），只有名字的按名字 */
function dedupeKey(entry: MaterialEntry): string {
  return entry.path
    ? entry.path.replace(/\\/g, '/').toLowerCase()
    : `name:${entry.name.toLowerCase()}`
}

/**
 * 收集一趟行程的原始素材引用。
 *
 * 四类来源：发票原件（`source.path`）、行程单（`itinerary_file`，只有文件名）、
 * 住宿水单（`water_bills`，绝对路径）、文件库里全部账单（整份账单是这趟对账的原始依据）。
 */
export function collectTripMaterials(trip: Trip, libraryFiles: LibraryFile[]): MaterialEntry[] {
  const out: MaterialEntry[] = []
  const seen = new Set<string>()
  const push = (entry: MaterialEntry) => {
    const key = dedupeKey(entry)
    if (seen.has(key)) return
    seen.add(key)
    out.push(entry)
  }

  for (const m of trip.matches) {
    const inv = m.invoice
    if (!inv) continue

    // 1) 发票原件：只有 Pdf / Photo 才有文件，手动补录的没有
    const path = inv.source?.path
    if (path && (inv.source.type === 'Pdf' || inv.source.type === 'Photo')) {
      push({ path, name: baseName(path), folder: MATERIAL_FOLDER.invoice })
    }

    // 2) 行程单：正常只存文件名，历史数据可能是完整路径，统一取末段
    if (inv.itinerary_file) {
      push({ name: baseName(inv.itinerary_file), folder: MATERIAL_FOLDER.itinerary })
    }

    // 3) 住宿水单（绝对路径；失效的由后端回文件库按名找回）
    for (const bill of inv.water_bills ?? []) {
      if (!bill) continue
      push({ path: bill, name: baseName(bill), folder: MATERIAL_FOLDER.waterBill })
    }
  }

  // 4) 账单：文件库里所有账单文件（xlsx / csv），不按行程拆分
  for (const file of libraryFiles) {
    if (file.kind !== 'bill') continue
    push({ path: file.path, name: file.name, folder: MATERIAL_FOLDER.bill })
  }

  return out
}

function stamp(): string {
  const d = new Date()
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}`
}

/** zip 名：`行程原始素材_成都_20260506-20260515.zip` */
export function tripMaterialsZipName(trip: Trip): string {
  const dest = (trip.destination || '').trim() || '未设置目的地'
  const start = (trip.travelStart || '').replace(/-/g, '')
  const end = (trip.travelEnd || '').replace(/-/g, '')
  const range = start && end ? `${start}-${end}` : stamp()
  return `行程原始素材_${dest}_${range}.zip`
}

/** 包内清单标题：目的地、日期、发票张数与合计金额 */
export function tripMaterialsTitle(trip: Trip): string {
  const dest = (trip.destination || '').trim() || '未设置目的地'
  const range =
    trip.travelStart && trip.travelEnd ? `${trip.travelStart} 至 ${trip.travelEnd}` : '日期未设置'
  const total = trip.matches.reduce((sum, m) => sum + (m.invoice?.amount ?? 0), 0)
  return `${dest} · ${range} · 发票 ${trip.matches.length} 张 · 合计 ¥${total.toFixed(2)}`
}

/**
 * 打包导出这趟行程的原始素材。
 *
 * - 桌面：先弹「另存为」拿用户选的路径，后端直接把 zip 写到那里；
 * - 移动端：没有另存为，后端写进应用导出目录，再走系统分享面板（`publish_output_file`）。
 *
 * `mobile` 参数默认取运行时平台判定，显式传入只为单测能覆盖两条分支。
 */
export async function exportTripMaterials(
  trip: Trip,
  libraryFiles: LibraryFile[],
  mobile = isMobile,
): Promise<TripMaterialsOutcome> {
  const entries = collectTripMaterials(trip, libraryFiles)
  if (entries.length === 0) return { cancelled: false, empty: true }

  const zipName = tripMaterialsZipName(trip)
  const title = tripMaterialsTitle(trip)

  if (mobile) {
    const result = await invoke<TripMaterialsExportResult>('export_trip_materials', {
      entries,
      zipName,
      title,
    })
    return { cancelled: false, empty: false, result }
  }

  const { save } = await import('@tauri-apps/plugin-dialog')
  const outputPath = await save({
    defaultPath: zipName,
    filters: [{ name: 'ZIP 压缩包', extensions: ['zip'] }],
  })
  if (!outputPath) return { cancelled: true, empty: false }

  const result = await invoke<TripMaterialsExportResult>('export_trip_materials', {
    entries,
    zipName,
    title,
    outputPath,
  })
  return { cancelled: false, empty: false, result }
}
