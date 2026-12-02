import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import type { Invoice } from '../types'
import type { WaterBill } from '../types/water-bill'
import { groupOf, isAutoBindable } from '../types/water-bill'
import { WATER_BILL_EXTENSIONS } from '../composables/useWaterBill'
import { isAndroid } from '../composables/platform'
import { ACCEPT_WATER_BILLS, pickFiles as pickNativeFiles } from '../composables/filePicker'

/// 进度事件载荷（Rust 侧 emit 的 water-bill-progress）
export interface WaterBillProgress {
  index: number
  total: number
  fileName: string
}

/**
 * 水单池：识别结果 + 匹配状态。
 *
 * 水单独立于发票存放，而不是直接塞进 `invoice.water_bills`——
 * 这样「哪些水单还没配上」「这份水单是凭什么认出来的」才看得见，
 * 人工调整也才有地方落脚。真正落到发票上的是 `applyBindings` 这一步。
 */
export const useWaterBillStore = defineStore('waterBill', () => {
  const bills = ref<WaterBill[]>([])
  const loading = ref(false)
  const progress = ref<WaterBillProgress | null>(null)
  /// 匹配依据存在后端，这里只保留最近一次结果供界面回显
  const lastMatchAt = ref(0)

  const bound = computed(() => bills.value.filter(b => b.matched_invoice_id))
  const pendingConfirm = computed(() =>
    bills.value.filter(b => !b.error && b.matched_invoice_id && !isAutoBindable(b.match_level)),
  )
  const unmatched = computed(() => bills.value.filter(b => groupOf(b) === 'unmatched'))
  const failed = computed(() => bills.value.filter(b => !!b.error))
  /// 可以直接一键绑定的水单
  const autoBindable = computed(() => bills.value.filter(b => isAutoBindable(b.match_level)))

  const hasWaterBills = computed(() => bills.value.length > 0)

  function setProgress(p: WaterBillProgress | null) {
    progress.value = p
  }

  /// 打开文件选择器挑水单；传 folder=true 时选目录并递归收集。
  /// Android 不支持文件夹选择，folder 退化为「多选文件」——用户把该文件夹里的水单全选上即可
  async function pickFiles(folder = false): Promise<string[]> {
    if (folder && !isAndroid) {
      const dir = await open({ directory: true, multiple: false, title: '选择水单所在文件夹' })
      if (!dir || Array.isArray(dir)) return []
      const files: string[] = await invoke('collect_files', {
        paths: [dir],
        extensions: [...WATER_BILL_EXTENSIONS],
      })
      return files
    }
    // 桌面=plugin-dialog、Android=隐藏 file input + 后端字节落盘；两边返回的都是真实路径
    return pickNativeFiles({
      title: '选择水单文件',
      multiple: true,
      filters: [{ name: '水单文件', extensions: [...WATER_BILL_EXTENSIONS] }],
      accept: ACCEPT_WATER_BILLS,
    })
  }

  /// 识别一批水单文件并并入水单池（同名同路径的会被替换，避免重复识别）
  async function recognize(filePaths: string[]): Promise<WaterBill[]> {
    if (!filePaths.length) return []
    loading.value = true
    progress.value = null
    try {
      const parsed: WaterBill[] = await invoke('recognize_water_bills', { filePaths })
      for (const b of parsed) {
        const idx = bills.value.findIndex(x => x.path === b.path)
        if (idx >= 0) bills.value[idx] = b
        else bills.value.push(b)
      }
      return parsed
    } finally {
      loading.value = false
      progress.value = null
    }
  }

  /// 让后端按住宿发票重算匹配关系
  async function rematch(invoices: Invoice[]): Promise<void> {
    if (!bills.value.length) return
    bills.value = await invoke('match_water_bills', {
      waterBills: bills.value,
      invoices,
    })
    lastMatchAt.value = Date.now()
  }

  /// 人工指定/改绑：写回发票 id，再让后端重算等级与依据
  async function assign(billId: string, invoiceId: string | null, invoices: Invoice[]): Promise<void> {
    const bill = bills.value.find(b => b.id === billId)
    if (!bill) return
    bill.matched_invoice_id = invoiceId
    // 人工指定的绑定不参与自动判定，先摘掉等级再让后端统一处理
    bill.match_level = 'none'
    bill.match_reason = null
    await rematch(invoices)
  }

  function remove(billId: string) {
    bills.value = bills.value.filter(b => b.id !== billId)
  }

  function clear() {
    bills.value = []
    progress.value = null
    lastMatchAt.value = 0
  }

  /**
   * 把匹配结果落到发票上，返回「发票 id → 新增水单路径」的映射。
   * 只处理达到自动绑定强度的绑定；待确认的留给用户点确认。
   * 已存在的路径不重复写入，也不从发票上摘除历史水单。
   */
  function bindingsToApply(onlyAuto = true): Record<string, string[]> {
    const out: Record<string, string[]> = {}
    for (const b of bills.value) {
      if (!b.matched_invoice_id) continue
      if (onlyAuto && !isAutoBindable(b.match_level)) continue
      const list = out[b.matched_invoice_id] ?? (out[b.matched_invoice_id] = [])
      if (!list.includes(b.path)) list.push(b.path)
    }
    return out
  }

  return {
    bills,
    loading,
    progress,
    bound,
    pendingConfirm,
    unmatched,
    failed,
    autoBindable,
    hasWaterBills,
    lastMatchAt,
    setProgress,
    pickFiles,
    recognize,
    rematch,
    assign,
    remove,
    clear,
    bindingsToApply,
  }
})
