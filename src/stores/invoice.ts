import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { Invoice, InvoiceCategory, ParseError } from '../types'
import { invoke } from '@tauri-apps/api/core'
import { reconcileItineraryPairing } from '../composables/itineraryPairing'
import type { PairingResult } from '../composables/itineraryPairing'

export const useInvoiceStore = defineStore('invoice', () => {
  const invoices = ref<Invoice[]>([])
  const loading = ref(false)
  const parseErrors = ref<ParseError[]>([])

  /// 注意：filePath 必须是后端可读的真实路径 ——
  /// 桌面由 plugin-dialog / 拖拽给出，Android 由 filePicker 物化后给出。
  async function addInvoice(filePath: string, fileType: string): Promise<boolean> {
    loading.value = true
    try {
      const invoice: Invoice = await invoke('recognize_invoice', { filePath, fileType })
      // 跨批次去重：有发票号且已存在则跳过
      if (invoice.invoice_number && invoices.value.some(i => i.invoice_number === invoice.invoice_number)) {
        return false
      }
      invoices.value.push(invoice)
      return true
    } catch (e) {
      console.error('识别发票失败:', e)
      throw e
    } finally {
      loading.value = false
    }
  }

  /// 批量追加发票，跳过与已有列表发票号重复的项；
  /// 无发票号的项放行（与后端 dedup 语义一致）。
  /// 返回被跳过的发票号列表。
  function addInvoicesSkipDuplicates(newInvoices: Invoice[]): string[] {
    const skipped: string[] = []
    for (const inv of newInvoices) {
      if (inv.invoice_number && invoices.value.some(i => i.invoice_number === inv.invoice_number)) {
        skipped.push(inv.invoice_number)
        continue
      }
      invoices.value.push(inv)
    }
    return skipped
  }

  function removeInvoice(id: string) {
    invoices.value = invoices.value.filter(i => i.id !== id)
  }

  function updateCategory(invoiceId: string, category: InvoiceCategory) {
    const invoice = invoices.value.find(i => i.id === invoiceId)
    if (invoice) {
      invoice.category = category
    }
  }

  function updateInvoice(updated: Invoice) {
    const idx = invoices.value.findIndex(i => i.id === updated.id)
    if (idx >= 0) {
      invoices.value[idx] = updated
    }
  }

  function clearInvoices() {
    invoices.value = []
    parseErrors.value = []
  }

  function addParseErrors(errors: ParseError[]) {
    parseErrors.value.push(...errors)
  }

  function removeParseError(id: string) {
    parseErrors.value = parseErrors.value.filter(e => e.id !== id)
  }

  function clearParseErrors() {
    parseErrors.value = []
  }

  function addManualInvoice(invoice: Invoice) {
    invoices.value.push(invoice)
  }

  /**
   * 跨批次修复「行程单没配上发票」的占位记录：把行程明细并回金额相符的真实发票并
   * 删掉占位发票，返回合并的数量。
   *
   * 后端只在单次解析批次内配对，手机上文件是一条一条进来的，所以每批解析完和启动时
   * 都要调一次。算法幂等，随时调都安全（见 `composables/itineraryPairing.ts`）。
   */
  function reconcileItineraries(): PairingResult {
    return reconcileItineraryPairing(invoices.value)
  }

  return { invoices, loading, parseErrors, addInvoice, addInvoicesSkipDuplicates, removeInvoice, updateCategory, updateInvoice, clearInvoices, addParseErrors, removeParseError, clearParseErrors, addManualInvoice, reconcileItineraries }
})
