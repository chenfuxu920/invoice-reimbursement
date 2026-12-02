import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { PaymentRecord } from '../types'
import { invoke } from '@tauri-apps/api/core'

export const usePaymentStore = defineStore('payment', () => {
  const payments = ref<PaymentRecord[]>([])

  // 三个导入命令的入参 filePath 都必须是后端可读的真实路径：
  // 桌面由 plugin-dialog / 拖拽给出，Android 由 filePicker 物化后给出。
  async function importWechatBill(filePath: string) {
    const records: PaymentRecord[] = await invoke('import_wechat_bill', { filePath })
    payments.value.push(...records)
  }

  async function importAlipayBill(filePath: string) {
    const records: PaymentRecord[] = await invoke('import_alipay_bill', { filePath })
    payments.value.push(...records)
  }

  /// 自动识别账单类型（微信/支付宝）导入
  async function importBill(filePath: string) {
    const records: PaymentRecord[] = await invoke('import_bill', { filePath })
    payments.value.push(...records)
  }

  /// 手动补录的支付记录（现金/纸质收据等账单中不存在的支出）
  function addManualPayment(payment: PaymentRecord) {
    payments.value.push(payment)
  }

  function removePayment(id: string) {
    payments.value = payments.value.filter(p => p.id !== id)
  }

  function clearPayments() {
    payments.value = []
  }

  return { payments, importWechatBill, importAlipayBill, importBill, addManualPayment, removePayment, clearPayments }
})
