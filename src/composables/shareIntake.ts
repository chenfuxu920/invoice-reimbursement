/**
 * 接管其它 App 分享进来的文件（Android）。
 *
 * ## 完整链路
 *
 * ```text
 * 微信/邮箱/文件管理器 ──分享──▶ MainActivity.onNewIntent / onCreate
 *    ─▶ ShareIntent.kt 把 content:// 复制到 cacheDir/share-inbox
 *    ─▶ Rust android_share_intent.rs 推进队列 + emit "library://shared"
 *    ─▶ 这里 take_shared_files() 取走 → intakeFiles()（入库 + 解析）
 * ```
 *
 * ## 为什么「先 listen 再 take」
 *
 * 冷启动时 Activity 可能先于前端 `listen()` 处理完文件，事件就发空了。所以：
 * 先建立监听，再无条件取一次队列。两条通道由后端 `take_shared_files()` 的原子取走
 * 保证不会重复处理同一批文件。
 *
 * 桌面端没有系统分享面板，`take_shared_files()` 恒返回空数组，这里等于空转。
 */

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { useLibraryStore } from '../stores/library'
import { intakeFiles } from './parsePipeline'
import { toast } from './toast'

/** Rust 侧发的事件名（见 platform/android_share_intent.rs 的 SHARED_EVENT） */
const SHARED_EVENT = 'library://shared'

let started = false

export async function initShareIntake(): Promise<void> {
  if (started) return
  started = true

  try {
    await listen<number>(SHARED_EVENT, () => {
      void intake()
    })
  } catch (e) {
    // 监听失败不致命：启动时的那次 take() 仍然能把已经收进来的文件处理掉
    console.warn('[share] 监听分享事件失败:', e)
  }

  await intake()
}

async function intake(): Promise<void> {
  let paths: string[]
  try {
    paths = await invoke<string[]>('take_shared_files')
  } catch (e) {
    console.error('[share] 读取分享文件失败:', e)
    return
  }
  if (paths.length === 0) return

  const library = useLibraryStore()
  try {
    const result = await intakeFiles(paths, 'share')
    const errCount = result.parse.errors.length
    const parts: string[] = []
    if (result.added > 0) parts.push(`新增文件 ${result.added} 个`)
    if (result.existing > 0) parts.push(`已在库中 ${result.existing} 个`)
    if (result.parse.invoiceCount > 0) parts.push(`发票 ${result.parse.invoiceCount} 张`)
    if (result.parse.paymentCount > 0) parts.push(`账单 ${result.parse.paymentCount} 条`)
    if (errCount > 0) parts.push(`失败 ${errCount} 个`)

    if (result.added === 0 && result.existing === 0) {
      const reason = result.skipped.length > 0 ? `（${result.skipped.slice(0, 3).join('、')}）` : ''
      toast(`分享的内容里没有可用的发票/账单文件${reason}`, 'info')
    } else if (errCount > 0) {
      toast(`已接收分享：${parts.join('，')}`, 'error')
    } else {
      toast(`已接收分享：${parts.join('，')}`, 'success')
    }

    // 后端 list 是权威顺序（按入库时间倒序），刷一次让 UI 顺序稳定
    await library.refresh()
  } catch (e) {
    console.error('[share] 处理分享文件失败:', e)
    toast('接收分享文件失败: ' + e, 'error')
  }
}
