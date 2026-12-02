import { invoke } from '@tauri-apps/api/core'
import { CMD_STAGE_INPUT_FILE_BYTES } from './nativeCommands'

/**
 * 运行时平台判定 + Android 输入文件桥。
 *
 * ponytail: 不引 @tauri-apps/plugin-os —— 只为判定一个平台再装一个插件不划算，
 * Android WebView 的 UA 必然带 "Android"，桌面三大平台必然不带，够用且不新增依赖。
 * 判定在模块加载时求值一次：平台在运行期不会变，不需要做成响应式。
 */

/// UA 是否 Android（纯函数，便于单测覆盖）
export function uaIsAndroid(ua: string): boolean {
  return /android/i.test(ua)
}

/// UA 是否移动端。Android 是当前移植目标，iOS 走同一套移动语义（无文件夹选择、无另存为、无自更新）
export function uaIsMobile(ua: string): boolean {
  return uaIsAndroid(ua) || /iphone|ipad|ipod/i.test(ua)
}

function currentUserAgent(): string {
  return typeof navigator !== 'undefined' && navigator.userAgent ? navigator.userAgent : ''
}

export const isAndroid = uaIsAndroid(currentUserAgent())
export const isMobile = uaIsMobile(currentUserAgent())
/// 桌面 = 非移动端：更新检查、文件夹选择、另存为对话框都只在这条分支上跑
export const isDesktop = !isMobile

/**
 * 分块转 base64。
 *
 * 一次性 String.fromCharCode(...bytes) 在几 MB 的发票 PDF 上会因参数过多爆栈，
 * 这里按 32 KiB 分段拼接：调用参数恒定，内存只多一份原串。
 */
export function bytesToBase64(bytes: Uint8Array): string {
  const CHUNK = 0x8000
  let binary = ''
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...Array.from(bytes.subarray(i, i + CHUNK)))
  }
  return btoa(binary)
}

/**
 * 把浏览器选中的 File 物化成后端可读的真实路径（仅 Android 需要）。
 *
 * 说明为什么是字节通道而不是路径：Android 的 dialog 只给 content:// URI，
 * Rust 侧没有公开的 android context API，走 JNI 拿 ContentResolver 风险太高；
 * 而 WebView 的原生 <input type="file"> 能直接拿到 File 对象（wry 实现了
 * onShowFileChooser），arrayBuffer() 之后交给后端落盘即可，顺带还带文件名（含扩展名）。
 */
export async function stageFile(file: File): Promise<string> {
  const data = new Uint8Array(await file.arrayBuffer())
  return invoke<string>(CMD_STAGE_INPUT_FILE_BYTES, {
    name: file.name,
    dataBase64: bytesToBase64(data),
  })
}

/// 批量物化：按顺序逐个送后端，避免多个几 MB 的文件同时 base64 把内存顶起来
export async function stageFiles(files: File[]): Promise<string[]> {
  const out: string[] = []
  for (const file of files) out.push(await stageFile(file))
  return out
}
