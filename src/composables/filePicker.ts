import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { CMD_PICK_INPUT_DIRECTORY } from './nativeCommands'
import { isAndroid, stageFiles } from './platform'

/**
 * 统一的文件选择入口，返回【后端可读的真实路径】。
 *
 * - 桌面：@tauri-apps/plugin-dialog 的 open()，拿到的就是原生路径，一行不变；
 * - Android：plugin-dialog 只给 content:// URI（而且不保证带扩展名），改用隐藏的
 *   <input type="file">。wry 的 RustWebChromeClient 实现了 onShowFileChooser，
 *   WebView 里点这个 input 会唤起系统选择器，拿到的 File 直接带去文件名与字节。
 *
 * 两边对调用方语义一致：都是 string[] 路径，调用方不需要知道当前平台。
 */

export interface PickFilesOptions {
  /// 桌面 plugin-dialog 的标题
  title?: string
  /// 是否多选（默认单选）
  multiple?: boolean
  /// 桌面 plugin-dialog 的扩展名过滤
  filters?: { name: string; extensions: string[] }[]
  /// Android <input type="file"> 的 accept，MIME 与扩展名可混写
  accept?: string
}

// Android 的 accept 同时写 MIME 与扩展名：DocumentsUI 认 MIME，部分机器对扩展名映射不全，
// 两者都给才不容易出现「账单选不到」这种哑巴问题
export const ACCEPT_PDF_AND_IMAGES = 'application/pdf,image/*'
export const ACCEPT_BILLS =
  '.xlsx,.xls,.csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet,application/vnd.ms-excel,text/csv'
export const ACCEPT_TICKETS = `${ACCEPT_PDF_AND_IMAGES},${ACCEPT_BILLS}`
export const ACCEPT_WATER_BILLS = `${ACCEPT_PDF_AND_IMAGES},.bmp,.tif,.tiff`

/// 选择文件；用户取消返回空数组
export async function pickFiles(opts: PickFilesOptions = {}): Promise<string[]> {
  if (isAndroid) {
    const files = await pickWithInput(opts)
    if (!files.length) return []
    return stageFiles(files)
  }
  const picked = await open({
    title: opts.title,
    multiple: opts.multiple ?? false,
    filters: opts.filters,
  })
  if (!picked) return []
  return Array.isArray(picked) ? picked : [picked]
}

/// 单选版本：用户取消返回 null
export async function pickFile(opts: PickFilesOptions = {}): Promise<string | null> {
  const paths = await pickFiles({ ...opts, multiple: false })
  return paths[0] ?? null
}

/**
 * 选择【文件夹】并返回其中的文件路径。
 *
 * - Android：走自定义的 SAF 桥（`pick_input_directory`）—— WebView 的
 *   `<input webkitdirectory>` 在 Android 上会退化成普通文件选择器，
 *   plugin-dialog 与 wry 也只支持文件。Kotlin 侧选中目录树后递归把允许的
 *   扩展名复制到应用缓存，返回**真实路径**，后续链路与桌面完全一致。
 * - 桌面：不支持（返回空数组），调用方应走 `plugin-dialog` 的
 *   `open({ directory: true })`，让后端 `collect_files` 去递归展开。
 *
 * 返回空数组表示用户取消（或目录里没有可用文件），调用方据此直接结束、不要再弹一次选择器。
 */
export async function pickDirectory(): Promise<string[]> {
  if (!isAndroid) return []
  return invoke<string[]>(CMD_PICK_INPUT_DIRECTORY)
}

/// 上一次还没收尾的选择：用户取消时部分 WebView 不派发任何事件，Promise 会一直悬着。
/// 下次再点选择时先把它当取消收掉，避免调用方永远 await 住。
let cancelActivePicker: (() => void) | null = null

/// 隐藏 file input 拉起系统选择器，返回用户选中的 File 列表
function pickWithInput(opts: PickFilesOptions): Promise<File[]> {
  // 非浏览器环境（单测 / SSR）没有 document：直接返回空，不要让选择器代码炸掉
  if (typeof document === 'undefined') return Promise.resolve([])
  // 上次选择还没收尾（用户取消且 WebView 没派发事件）：先按取消收掉
  cancelActivePicker?.()

  return new Promise<File[]>((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.multiple = opts.multiple ?? false
    if (opts.accept) input.accept = opts.accept
    // 不参与布局即可，程序化 click() 不要求元素可见
    input.style.position = 'fixed'
    input.style.left = '-9999px'
    input.style.top = '0'
    input.style.width = '1px'
    input.style.height = '1px'
    document.body.appendChild(input)

    let settled = false
    // 先用 let 占位：settle 与 cancel 互相引用，避免 const 的暂时性死区
    let cancel: () => void = () => {}
    const settle = (files: File[]) => {
      if (settled) return
      settled = true
      console.log('[filePicker] settle with', files.length, 'file(s)', files.map((f) => `${f.name}:${f.size}`))
      if (cancelActivePicker === cancel) cancelActivePicker = null
      input.removeEventListener('change', onChange)
      input.removeEventListener('cancel', onCancel)
      input.remove()
      resolve(files)
    }
    const onChange = () => {
      console.log('[filePicker] change fired, files=', input.files?.length ?? -1)
      settle(Array.from(input.files ?? []))
    }
    // cancel 是新标准事件（较新 WebView 支持）：用户取消时能及时收尾
    const onCancel = () => {
      console.log('[filePicker] cancel event fired')
      settle([])
    }
    cancel = () => settle([])
    cancelActivePicker = cancel

    input.addEventListener('change', onChange)
    input.addEventListener('cancel', onCancel)
    // 必须在用户手势的调用栈里同步 click，异步之后再点部分 WebView 会拦掉
    console.log('[filePicker] clicking input, accept=', opts.accept)
    input.click()
  })
}
