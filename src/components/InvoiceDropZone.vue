<template>
  <div>
    <div
      class="relative overflow-hidden rounded-[10px] border-2 border-dashed transition-all duration-300 cursor-pointer group"
      :class="zoneClass"
      @dragover.prevent="isDragging = true"
      @dragleave="isDragging = false"
      @click="openFilePicker"
    >
      <!-- 拖入高亮 -->
      <div v-if="isDragging" class="absolute inset-0 pointer-events-none">
        <div class="absolute inset-0 bg-primary-50/70 animate-fade-in" />
        <div class="absolute inset-0 rounded-[10px] ring-2 ring-primary-600/50 ring-offset-2 ring-offset-white" />
      </div>

      <div class="py-12 px-8 flex flex-col items-center text-center">
        <div v-if="loading" class="flex flex-col items-center gap-3">
          <span class="w-14 h-14 rounded-lg bg-primary-50 text-primary-700 flex items-center justify-center animate-pulse-soft">
            <Loader2 :size="26" class="animate-spin" />
          </span>
          <p class="text-sm font-medium text-primary-700">正在识别...</p>
        </div>
        <template v-else>
          <span class="w-16 h-16 rounded-lg bg-primary-700 text-[#fdf9f3] shadow-glow-sm flex items-center justify-center mb-4 -rotate-3 transition-transform duration-300 group-hover:scale-110"
                :class="isDragging ? 'scale-110' : ''">
            <UploadCloud :size="30" />
          </span>
          <p class="font-display text-lg font-bold text-slate-800">
            {{ isMobile ? '点击选择发票和账单' : (isDragging ? '松开，自动分类识别' : '把发票和账单拖到这里') }}
          </p>
          <p class="text-sm text-slate-400 mt-1.5">
            {{ isMobile
              ? '支持多选 · 自动识别：PDF / 图片 → 发票，Excel → 账单（微信 / 支付宝自动区分）'
              : '也可点击选择文件 · 自动识别：PDF / 图片 → 发票，Excel → 账单（微信/支付宝自动区分）' }}
          </p>
        </template>
      </div>
    </div>

    <!-- 支持格式提示条 -->
    <div class="mt-3 flex flex-wrap items-center gap-2">
      <span class="chip bg-white text-slate-500 border border-slate-200 shadow-card"><FileText :size="12" /> PDF 发票</span>
      <span class="chip bg-white text-slate-500 border border-slate-200 shadow-card"><Image :size="12" /> JPG / PNG 发票</span>
      <span class="chip bg-white text-slate-500 border border-slate-200 shadow-card"><Table2 :size="12" /> Excel 账单</span>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { UploadCloud, FileText, Table2, Image, Loader2 } from 'lucide-vue-next'
import { INVOICE_EXT, BILL_EXT, classifyPaths, useDropZone } from '../composables/useDropZone'
import { isMobile } from '../composables/platform'
import { ACCEPT_TICKETS, pickFiles } from '../composables/filePicker'
import { toast } from '../composables/toast'

defineProps<{ loading?: boolean }>()
const emit = defineEmits<{
  (e: 'files-selected', paths: string[]): void
  (e: 'bills-import', paths: string[]): void
}>()

const { isDragging } = useDropZone((invoices, bills) => {
  if (invoices.length) emit('files-selected', invoices)
  if (bills.length) emit('bills-import', bills)
})

async function openFilePicker() {
  let paths: string[]
  try {
    // 桌面=plugin-dialog、Android=隐藏 file input + 后端字节落盘，两边拿到的都是真实路径，
    // 扩展名也一定还在，下面的分类才分得对
    paths = await pickFiles({
      multiple: true,
      filters: [{ name: '发票与账单', extensions: [...INVOICE_EXT, ...BILL_EXT] }],
      accept: ACCEPT_TICKETS,
    })
  } catch (e) {
    console.error('读取所选文件失败:', e)
    toast('读取所选文件失败：' + e, 'error')
    return
  }
  if (!paths.length) return
  const { invoices, bills } = classifyPaths(paths)
  if (invoices.length) emit('files-selected', invoices)
  if (bills.length) emit('bills-import', bills)
}

const zoneClass = computed(() => isDragging.value
  ? 'border-primary-500 bg-primary-50/60 shadow-glow'
  : 'border-slate-300 bg-white/80 hover:border-primary-400 hover:bg-primary-50/30 hover:shadow-card')
</script>
