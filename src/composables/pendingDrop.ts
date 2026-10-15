import { ref } from 'vue'

// 拖入的文件暂存：跳转到收集箱后由 InboxView 消费并清空
export const pendingDrop = ref<{ invoices: string[]; bills: string[] } | null>(null)

export function consumePendingDrop() {
  const drop = pendingDrop.value
  pendingDrop.value = null
  return drop
}
