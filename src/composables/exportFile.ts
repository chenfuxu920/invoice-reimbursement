import { invoke } from '@tauri-apps/api/core'
import { isAndroid } from './platform'
import { CMD_GET_EXPORT_DIR, CMD_PUBLISH_OUTPUT_FILE } from './nativeCommands'

/**
 * 报表导出（HTML / PDF / Excel）的平台分叉封装。
 *
 * - 桌面：弹「另存为」对话框拿用户路径 → 后端把文件写到该路径（移植前的老路子）。
 * - Android：没有任意路径写入权限，也没有 save()；导出目录由后端给
 *   （get_export_dir，省掉前端 path 插件依赖），后端先写到那里，
 *   再把真实路径交给 publish_output_file 交付给用户。
 *
 * 生成动作由调用方以 `run(outputPath)` 传入：本封装只决定「写到哪」和「怎么交付」。
 */

/// saved=用户选了位置并已写入；shared=已走系统交付；cancelled=用户取消
export type ExportOutcome = 'saved' | 'shared' | 'cancelled'

export interface ExportRequest {
  /// 默认文件名（含扩展名），桌面预填到另存为、Android 作为发布时的显示名
  fileName: string
  /// 桌面「另存为」的文件类型过滤，Android 用不到
  filters?: { name: string; extensions: string[] }[]
  /// 生成动作：把文件写到 outputPath（由本封装决定）
  run: (outputPath: string) => Promise<void>
}

/// Android 导出落盘目录：由后端创建并返回（应用缓存目录下的导出子目录）
export async function androidExportDir(): Promise<string> {
  return invoke<string>(CMD_GET_EXPORT_DIR)
}

/// 导出目录里的产物路径。
/// 不额外建子目录：后端给的就是可写目录，写文件的父目录必须已存在。
export function androidExportPath(dir: string, fileName: string): string {
  return `${dir.replace(/[\\/]+$/, '')}/${fileName}`
}

/// 取路径最后一段作为文件名（兼容 Windows 反斜杠与 Android 正斜杠）
export function baseName(path: string): string {
  return path.replace(/\\/g, '/').split('/').pop() || path
}

/// 把后端生成的本地文件交付给用户。
/// - Android：后端经 ShareBridge 走 FileProvider + ACTION_SEND 弹出系统分享面板，
///   返回 `shared:<path>`；
/// - 桌面：文件已经在用户选定的位置，返回原路径。
export async function publishOutputFile(localPath: string, suggestedName: string): Promise<string> {
  return invoke<string>(CMD_PUBLISH_OUTPUT_FILE, { localPath, suggestedName })
}

/**
 * 统一导出入口。
 * android 参数默认取运行时平台判定；显式传入只为单测能覆盖两条分支。
 */
export async function exportWithSaveDialog(req: ExportRequest, android = isAndroid): Promise<ExportOutcome> {
  if (android) {
    const dir = await androidExportDir()
    const outputPath = androidExportPath(dir, req.fileName)
    await req.run(outputPath)
    await publishOutputFile(outputPath, req.fileName)
    return 'shared'
  }
  const { save } = await import('@tauri-apps/plugin-dialog')
  const outputPath = await save({
    defaultPath: req.fileName,
    filters: req.filters,
  })
  if (!outputPath) return 'cancelled'
  await req.run(outputPath)
  return 'saved'
}
