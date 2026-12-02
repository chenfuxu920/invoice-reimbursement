/**
 * 解析流水线：把「刚收进来的文件」变成「收集箱里的发票 / 账单记录」。
 *
 * ## 为什么从 InboxView 抽出来
 *
 * 现在有两条入口：用户手动选 / 拖拽，以及其它 App 分享进来。两条都必须走同一套解析
 * 逻辑，否则同一份文件从不同入口进来会产生不同结果。视图只负责触发和展示。
 *
 * ## 与文件库的关系
 *
 * [`intakeFiles`] 是唯一推荐的入口：**先入库（持久化原始文件）再解析**。这样即使解析
 * 失败、或者 App 被杀，文件本身还在库里，可以重新解析、可以批量导出。
 * [`parseFiles`] 只管解析，供「重新识别」这类已有文件的场景用。
 */

import { invoke } from '@tauri-apps/api/core'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import { useLibraryStore } from '../stores/library'
import { toast } from './toast'
import type { ParseError } from '../types'
import type { LibraryFileSource } from '../types/library'

/** 后端 `collect_files` 认的扩展名 */
const TICKET_EXTS = ['pdf', 'jpg', 'jpeg', 'png', 'xlsx', 'xls', 'csv']

/** 单个文件的解析结果 */
export interface FileParseOutcome {
  status: 'parsed' | 'failed'
  error?: string
}

export interface ParseOutcome {
  /** 新增发票数（不含重复跳过的） */
  invoiceCount: number
  /** 新增账单记录数 */
  paymentCount: number
  errors: ParseError[]
  /** 因发票号重复被跳过的发票号 */
  skipped: string[]
  /** 按文件路径索引的逐文件结果 */
  perFile: Record<string, FileParseOutcome>
}

/** 一次「收文件 + 解析」的完整结果 */
export interface IntakeOutcome {
  /** 新入库的文件数 */
  added: number
  /** 库里已有（内容相同）而复用的文件数 */
  existing: number
  /** 被跳过的项（不支持的类型等） */
  skipped: string[]
  parse: ParseOutcome
}

function emptyOutcome(): ParseOutcome {
  return { invoiceCount: 0, paymentCount: 0, errors: [], skipped: [], perFile: {} }
}

/** 路径末段 */
export function basename(p: string): string {
  return p.replace(/\\/g, '/').split('/').pop() || p
}

/** 这份文件会不会被当成账单（Excel / CSV） */
export function isBillPath(p: string): boolean {
  return /\.(xlsx|xls|csv)$/i.test(p)
}

/**
 * 解析一批文件路径（会先用后端 `collect_files` 展开目录、过滤扩展名）。
 *
 * 三类文件走三条不同的后端命令，失败互相隔离 —— 一份坏账单不会拖垮同批的发票。
 */
export async function parseFiles(paths: string[]): Promise<ParseOutcome> {
  const invoiceStore = useInvoiceStore()
  const paymentStore = usePaymentStore()

  const resolved = await invoke<string[]>('collect_files', {
    paths,
    extensions: TICKET_EXTS,
  })
  const outcome = emptyOutcome()
  if (resolved.length === 0) return outcome

  const bills = resolved.filter(isBillPath)
  const tickets = resolved.filter(p => !isBillPath(p))
  const images = tickets.filter(p => !p.toLowerCase().endsWith('.pdf'))
  const pdfs = tickets.filter(p => p.toLowerCase().endsWith('.pdf'))

  // 1) 账单（Excel / CSV）：逐份导入
  for (const filePath of bills) {
    const before = paymentStore.payments.length
    try {
      await paymentStore.importBill(filePath)
      outcome.paymentCount += paymentStore.payments.length - before
      outcome.perFile[filePath] = { status: 'parsed' }
    } catch (e) {
      outcome.perFile[filePath] = { status: 'failed', error: String(e) }
    }
  }

  // 2) 图片发票：逐张 OCR（慢，但能单独报错）
  for (const path of images) {
    try {
      const added = await invoiceStore.addInvoice(path, 'image')
      if (added) outcome.invoiceCount += 1
      outcome.perFile[path] = { status: 'parsed' }
    } catch (e) {
      outcome.perFile[path] = { status: 'failed', error: String(e) }
    }
  }

  // 3) PDF 发票：批量识别，一次调用由后端并行提取
  if (pdfs.length > 0) {
    try {
      const result = await invoke<{
        invoices: any[]
        errors: [string, string][]
        duplicates: string[]
      }>('batch_recognize', { filePaths: pdfs })

      const crossSkipped = invoiceStore.addInvoicesSkipDuplicates(result.invoices)
      outcome.skipped.push(...result.duplicates, ...crossSkipped)
      outcome.invoiceCount += result.invoices.length - crossSkipped.length

      // 后端返回的错误里名字可能是完整路径，也可能只有文件名，两种都比对
      const failedNames = new Set<string>()
      result.errors.forEach(([name, msg], i) => {
        failedNames.add(name)
        failedNames.add(basename(name))
        outcome.errors.push({
          id: `pdf-${Date.now()}-${i}`,
          filePath: name,
          fileName: basename(name),
          message: msg,
        })
      })
      for (const p of pdfs) {
        const failed = failedNames.has(p) || failedNames.has(basename(p))
        outcome.perFile[p] = failed
          ? { status: 'failed' }
          : { status: 'parsed' }
      }
      if (outcome.errors.length > 0) invoiceStore.addParseErrors(outcome.errors)
    } catch (e) {
      for (const p of pdfs) {
        outcome.perFile[p] = { status: 'failed', error: String(e) }
      }
    }
  }

  // 4) 跨批次配对：后端只在单批内配对，手机上网约车发票和行程单是一条一条进来的，
  //    行程单先到时会留下占位发票。这里把两边的占位记录并回金额相符的真实发票。
  const pairing = invoiceStore.reconcileItineraries()
  if (pairing.remaps.length > 0) {
    // 占位发票可能已经被自动匹配 / 分过趟，匹配关系要跟着搬到真实发票上
    const matchStore = useMatchStore()
    for (const r of pairing.remaps) matchStore.remapInvoiceId(r.from, r.to, r.invoice)
  }
  if (pairing.merged > 0) {
    toast(`已把 ${pairing.merged} 份行程单关联到对应发票`, 'success')
  }
  if (pairing.dropped > 0) {
    toast(`已清理 ${pairing.dropped} 条重复的行程单记录`, 'info')
  }

  return outcome
}

/**
 * 收文件 → 入库 → 解析。**所有导入入口都应该走这里**。
 *
 * 只解析这次新入库的文件；已在库里的（内容相同）直接复用，不重复解析
 * —— 它们的解析状态早就记着了。
 */
export async function intakeFiles(
  paths: string[],
  source: LibraryFileSource,
): Promise<IntakeOutcome> {
  const library = useLibraryStore()
  const result = await library.add(paths, source)

  if (result.added.length === 0) {
    return {
      added: 0,
      existing: result.existing.length,
      skipped: result.skipped,
      parse: emptyOutcome(),
    }
  }

  const parse = await parseFiles(result.added.map(f => f.path))

  // 把逐文件结果回填到文件库的状态表（这是收集箱筛选「待识别 / 已识别 / 失败」的数据源）
  for (const file of result.added) {
    const got = parse.perFile[file.path]
    library.setState(file.id, {
      status: got?.status ?? 'failed',
      error: got?.error ?? (got ? undefined : '没有被解析流程覆盖'),
      attempts: 1,
    })
  }

  return {
    added: result.added.length,
    existing: result.existing.length,
    skipped: result.skipped,
    parse,
  }
}
