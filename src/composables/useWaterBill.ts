import { invoke } from '@tauri-apps/api/core'
import { ACCEPT_WATER_BILLS, pickFiles } from './filePicker'

/// 水单可选格式：银行/第三方支付导出的水单可能是图片也可能是 PDF
export const WATER_BILL_EXTENSIONS = ['pdf', 'jpg', 'jpeg', 'png', 'bmp', 'tiff']

/// 水单预览渲染分辨率：确认弹窗与详情缩略图都能点开放大看明细，需要足够的像素
export const WATER_BILL_PREVIEW_DPI = 300

export type WaterBillStatus = 'loading' | 'ready' | 'error'

export interface WaterBillPreview {
  path: string
  name: string
  /// 渲染出的每一页（data URI），未就绪时为空
  pages: string[]
  status: WaterBillStatus
  error?: string
}

/// 取路径最后一段作为文件名（兼容 Windows 反斜杠）
export function fileNameOf(path: string): string {
  const parts = path.replace(/\\/g, '/').split('/')
  return parts[parts.length - 1] || path
}

/// 打开文件选择器挑选水单文件，用户取消时返回空数组。
/// 桌面=plugin-dialog、Android=隐藏 file input + 后端字节落盘，返回的都是后端可读的真实路径
export async function pickWaterBillFiles(): Promise<string[]> {
  return pickFiles({
    multiple: true,
    filters: [{ name: '水单文件', extensions: WATER_BILL_EXTENSIONS }],
    accept: ACCEPT_WATER_BILLS,
  })
}

/// 逐个渲染水单预览（图片直接给原图，PDF 渲成每页图片），单个失败不影响其余文件
export async function renderWaterBillPreviews(paths: string[]): Promise<WaterBillPreview[]> {
  const items: WaterBillPreview[] = paths.map(path => ({
    path,
    name: fileNameOf(path),
    pages: [],
    status: 'loading',
  }))
  await Promise.all(items.map(async item => {
    try {
      const pages: string[] = await invoke('render_pdf_preview', {
        filePath: item.path,
        dpi: WATER_BILL_PREVIEW_DPI,
      })
      if (!pages.length) throw new Error('没有可预览的内容')
      item.pages = pages
      item.status = 'ready'
    } catch (e) {
      item.status = 'error'
      item.error = e instanceof Error ? e.message : String(e)
    }
  }))
  return items
}

export const readyPaths = (files: WaterBillPreview[]): string[] =>
  files.filter(f => f.status === 'ready').map(f => f.path)
