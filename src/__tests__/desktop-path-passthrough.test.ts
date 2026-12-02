import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))

import { createPinia, setActivePinia } from 'pinia'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import type { Invoice } from '../types'

function makeInvoice(id: string): Invoice {
  return {
    id,
    invoice_number: 'INV' + id,
    amount: 100.0,
    seller_name: '测试销售方',
    item_name: '测试项目',
    date: '2025-01-15',
    category: 'Hotel',
    source: { type: 'Photo', path: `/img/${id}.jpg` },
    itineraries: [],
  }
}

/// 桌面端的路径必须原样进后端：移植新增的物化层不能改写桌面路径，也不能多发命令
describe('桌面路径直传：Android 适配零回归', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    invokeMock.mockReset()
  })

  it('addInvoice 把用户选择的路径原样交给 recognize_invoice', async () => {
    invokeMock.mockResolvedValue(makeInvoice('inv1'))
    const store = useInvoiceStore()

    const added = await store.addInvoice('C:\\票据\\住宿发票.pdf', 'pdf')

    expect(added).toBe(true)
    expect(invokeMock).toHaveBeenCalledTimes(1)
    expect(invokeMock).toHaveBeenCalledWith('recognize_invoice', {
      filePath: 'C:\\票据\\住宿发票.pdf',
      fileType: 'pdf',
    })
    expect(store.invoices).toHaveLength(1)
  })

  it('importBill 把账单路径原样交给 import_bill', async () => {
    invokeMock.mockResolvedValue([])
    const store = usePaymentStore()

    await store.importBill('C:\\账单\\微信支付账单.xlsx')

    expect(invokeMock).toHaveBeenCalledTimes(1)
    expect(invokeMock).toHaveBeenCalledWith('import_bill', {
      filePath: 'C:\\账单\\微信支付账单.xlsx',
    })
  })

  it('桌面整条链路只发业务命令，不触发 Android 字节通道 / 导出目录命令', async () => {
    const invoiceStore = useInvoiceStore()
    const paymentStore = usePaymentStore()

    invokeMock.mockResolvedValue(makeInvoice('inv2'))
    await invoiceStore.addInvoice('C:\\票据\\a.pdf', 'pdf')
    invokeMock.mockResolvedValue([])
    await paymentStore.importBill('C:\\账单\\b.xlsx')

    const commands = invokeMock.mock.calls.map(c => c[0])
    expect(commands).toEqual(['recognize_invoice', 'import_bill'])
    expect(commands).not.toContain('stage_input_file_bytes')
    expect(commands).not.toContain('get_export_dir')
    expect(commands).not.toContain('publish_output_file')
  })
})
