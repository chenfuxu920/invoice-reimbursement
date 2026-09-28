import { describe, it, expect, vi } from 'vitest'
import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createPinia } from 'pinia'
import { createRouter, createMemoryHistory } from 'vue-router'
import { defineComponent, h } from 'vue'

vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => ({ matched: [], unmatched_invoices: [], unmatched_payments: [] }) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
// SSR 环境无 window：InvoiceDetailModal 的 keydown 监听需要它
vi.stubGlobal('window', { addEventListener() {}, removeEventListener() {} })

import ExportView from '../views/ExportView.vue'
import { useMatchStore } from '../stores/match'
import type { MatchResult } from '../types'

function match(id: string, over: Record<string, unknown> = {}): MatchResult {
  return {
    invoice_id: id,
    invoice: {
      id, invoice_number: '', amount: 128.5, seller_name: '滴滴出行', item_name: '',
      date: '2026-07-01', category: 'Meal', source: { type: 'Manual' }, itineraries: [],
      ...over,
    } as MatchResult['invoice'],
    payment_ids: [], payments: [], match_type: 'OneToOne', confidence: 1, amount_diff: 0,
  }
}

describe('ExportView 待调整区渲染', () => {
  it('每张未归趟发票都渲染出原因行', async () => {
    const pinia = createPinia()
    const store = useMatchStore(pinia)
    store.matches = [match('m1'), match('m2')]
    store.unassignedReasons = {
      m1: { invoice_id: 'm1', code: 'DateOutOfRange', detail: '开票日期 2026-07-01，不在任何一趟出差区间内' },
      m2: { invoice_id: 'm2', code: 'MovedOut', detail: '已手动从「上海」这趟移出' },
    }

    const Stub = defineComponent({ setup: () => () => h('div') })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: Stub },
        { path: '/export', component: ExportView },
        { path: '/match', component: Stub },
      ],
    })
    router.push('/export')
    await router.isReady()

    const app = createSSRApp(ExportView)
    app.use(pinia)
    app.use(router)
    const html = await renderToString(app)

    expect(html).toContain('未归入原因')
    expect(html).toContain('开票日期 2026-07-01，不在任何一趟出差区间内')
    expect(html).toContain('已手动从「上海」这趟移出')
  })

  it('缺少原因时不留空行，如实说明未记录', async () => {
    const pinia = createPinia()
    const store = useMatchStore(pinia)
    store.matches = [match('m1')]

    const Stub = defineComponent({ setup: () => () => h('div') })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: Stub },
        { path: '/export', component: ExportView },
        { path: '/match', component: Stub },
      ],
    })
    router.push('/export')
    await router.isReady()

    const app = createSSRApp(ExportView)
    app.use(pinia)
    app.use(router)
    const html = await renderToString(app)

    expect(html).toContain('未记录原因')
  })
})
