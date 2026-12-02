import { ref, onMounted, onUnmounted } from 'vue'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { isMobile } from './platform'

export const INVOICE_EXT = ['pdf', 'jpg', 'jpeg', 'png']
export const BILL_EXT = ['xlsx', 'xls', 'csv']

export function classifyPaths(paths: string[]) {
  const invoices: string[] = []
  const bills: string[] = []
  for (const p of paths) {
    const ext = p.toLowerCase().split('.').pop() || ''
    if (BILL_EXT.includes(ext)) bills.push(p)
    else invoices.push(p)
  }
  return { invoices, bills }
}

// 注册 webview 级拖放监听：窗口任意位置 drop 都会触发（含文件夹路径，展开交给 Rust collect_files）
export function useDropZone(onDrop: (invoices: string[], bills: string[]) => void) {
  const isDragging = ref(false)
  let unlisten: (() => void) | null = null

  onMounted(async () => {
    // 移动端 WebView 没有拖放：跳过注册，避免拿到不支持的事件而在控制台报错。
    // 组件侧照旧保留点击选择入口，拖拽状态永远是 false。
    if (isMobile) return
    unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === 'drop' && event.payload.paths.length > 0) {
        isDragging.value = false
        const { invoices, bills } = classifyPaths(event.payload.paths)
        onDrop(invoices, bills)
      }
    })
  })

  onUnmounted(() => {
    if (unlisten) unlisten()
  })

  return { isDragging }
}
