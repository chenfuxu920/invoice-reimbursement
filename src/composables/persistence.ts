/**
 * 状态持久化：把收集箱的业务数据整体存到后端，启动时原样还原。
 *
 * ## 为什么放后端
 *
 * 原始文件已经落在 `app_data_dir/library`（见 Rust `library.rs`），如果业务数据只存在
 * 前端内存里，就会「文件还在但发票记录没了」。两边同源，才能做到真正的持久化。
 *
 * ## 存什么
 *
 * 各 store 的响应式状态整体序列化。**瞬时字段**（`loading` / `progress`）不存 ——
 * 还原成 `loading: true` 会让界面卡在加载态。
 *
 * `library.files` 不存：它是后端的镜像，权威数据在后端，启动时 `library.refresh()` 重拉。
 * 但 `library.fileStates`（逐文件识别状态）要存，那是纯前端产生的业务状态。
 *
 * ## 写盘策略
 *
 * - **防抖 600ms**：批量解析会连续触发几百次变更，不能每次都写盘；
 * - **原子写**：后端先写 `.tmp` 再 rename（见 Rust `state.rs`）；
 * - **版本号**：结构变了就 +1，旧快照直接丢弃，不尝试半吊子迁移。
 */

import { invoke } from '@tauri-apps/api/core'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import { useWaterBillStore } from '../stores/waterBill'
import { useLibraryStore } from '../stores/library'
import { toast } from './toast'

/** 快照结构版本：字段增删时 +1 */
const STATE_VERSION = 1

/** 变更后多久落盘 */
const SAVE_DEBOUNCE_MS = 600

/** 不持久化的瞬时字段 */
const TRANSIENT_KEYS = new Set(['loading', 'progress'])

interface PersistedState {
  version: number
  savedAt: number
  stores: Record<string, Record<string, unknown>>
}

/** 需要持久化的 store 名 → store 工厂 */
function allStores() {
  return {
    invoice: useInvoiceStore(),
    payment: usePaymentStore(),
    match: useMatchStore(),
    waterBill: useWaterBillStore(),
    library: useLibraryStore(),
  }
}

type StoreMap = ReturnType<typeof allStores>
type StoreName = keyof StoreMap

let started = false
let saveTimer: ReturnType<typeof setTimeout> | null = null
let saving = false

/** 从 store 的快照里挑出要持久化的字段 */
function pickState(store: { $state: Record<string, unknown> }): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [key, value] of Object.entries(store.$state)) {
    if (TRANSIENT_KEYS.has(key)) continue
    out[key] = value
  }
  return out
}

function applyState(store: { $patch: (p: never) => void }, data: Record<string, unknown>) {
  const patch: Record<string, unknown> = {}
  for (const [key, value] of Object.entries(data)) {
    if (TRANSIENT_KEYS.has(key)) continue
    patch[key] = value
  }
  store.$patch(patch as never)
}

/**
 * 启动时调用一次：先还原业务状态、再拉文件库，最后开始监听变更。
 *
 * 顺序很重要 —— 还原过程中产生的变更不应该触发一次多余的写盘。
 */
export async function initPersistence(): Promise<void> {
  if (started) return
  started = true

  const stores = allStores()

  // 1) 还原业务状态
  try {
    const raw = await invoke<string | null>('state_load')
    if (raw) {
      const parsed = JSON.parse(raw) as PersistedState
      if (parsed.version === STATE_VERSION) {
        const saved = parsed.stores ?? {}
        for (const name of Object.keys(stores) as StoreName[]) {
          const data = saved[name]
          if (data && typeof data === 'object') {
            applyState(stores[name] as unknown as { $patch: (p: never) => void }, data)
          }
        }
      } else {
        console.warn(
          `[persist] 状态快照版本不符（${parsed.version} !== ${STATE_VERSION}），已忽略旧数据`,
        )
      }
    }
  } catch (e) {
    console.error('[persist] 还原状态失败:', e)
  }

  // 2) 文件库以后端为准重新拉一次（顺便清掉孤儿解析状态）
  await stores.library.refresh()

  // 3) 修复历史错配：早期手机上文件是一个一个导入的，网约车行程单先到时会被后端记成
  //    「没有发票号的市内交通占位发票」，发票后到也不会回头认领它。这里做一次全量重配
  //    （幂等，已配好的数据不受影响），只在真的修好了东西时提示一次。
  try {
    const pairing = stores.invoice.reconcileItineraries()
    if (pairing.remaps.length > 0) {
      // 占位发票可能已经被自动匹配 / 分过趟，匹配关系要跟着搬到真实发票上
      for (const r of pairing.remaps) stores.match.remapInvoiceId(r.from, r.to, r.invoice)
    }
    if (pairing.merged > 0) {
      toast(`已自动关联 ${pairing.merged} 份行程单到对应发票`, 'info')
    }
    if (pairing.dropped > 0) {
      toast(`已清理 ${pairing.dropped} 条重复的行程单记录`, 'info')
    }
  } catch (e) {
    console.error('[persist] 行程单配对修复失败:', e)
  }

  // 4) 开始监听：之后任何 store 变更都会触发防抖保存
  for (const store of Object.values(stores)) {
    ;(store as unknown as { $subscribe: (cb: () => void, o: { detached: boolean }) => void })
      .$subscribe(() => scheduleSave(), { detached: true })
  }

  // 5) 切到后台时立刻落盘：Android 上后台进程随时可能被回收，别指望防抖那 600ms
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') void flushState()
  })
}

function scheduleSave() {
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    saveTimer = null
    void doSave()
  }, SAVE_DEBOUNCE_MS)
}

/** 立即落盘（窗口关闭 / 页面隐藏时调用，别让最后几次变更丢掉） */
export async function flushState(): Promise<void> {
  if (saveTimer) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
  await doSave()
}

async function doSave(): Promise<void> {
  if (!started) return
  // 正在写就跳过这一次：变更监听会在后续变更时再次触发，不必排队重放
  if (saving) return
  saving = true
  try {
    const stores = allStores()
    const payload: PersistedState = {
      version: STATE_VERSION,
      savedAt: Date.now(),
      stores: {},
    }
    for (const name of Object.keys(stores) as StoreName[]) {
      payload.stores[name] = pickState(
        stores[name] as unknown as { $state: Record<string, unknown> },
      )
    }
    await invoke('state_save', { json: JSON.stringify(payload) })
  } catch (e) {
    console.error('[persist] 保存状态失败:', e)
  } finally {
    saving = false
  }
}

/**
 * 彻底清空持久化数据（「清空全部」用）。
 *
 * 只删 `state.json`；文件库里的原始文件由调用方通过 `library.remove` 显式删除
 * —— 用户可能只想清空解析结果、保留收进来的文件。
 */
export async function clearPersistedState(): Promise<void> {
  if (saveTimer) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
  try {
    await invoke('state_clear')
  } catch (e) {
    console.error('[persist] 清除持久化状态失败:', e)
  }
}
