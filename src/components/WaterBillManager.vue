<template>
  <!-- 卡片内的紧凑入口：随时想起随时加，状态一眼可见 -->
  <button v-if="compact" type="button" class="chip border transition-all"
          :class="compactClass" :title="tip" @click.stop="handleAdd">
    <Landmark :size="12" />
    <span>水单</span>
    <span v-if="bills.length" class="min-w-[16px] h-4 px-1 rounded-full bg-white/85 text-[10px] font-semibold inline-flex items-center justify-center tabular-nums">
      {{ bills.length }}
    </span>
  </button>

  <!-- 详情弹窗内的完整区块：缩略图 + 增删 -->
  <div v-else class="mb-4">
    <div class="flex items-center justify-between mb-2">
      <h4 class="text-sm font-medium text-slate-700 flex items-center gap-1.5">
        <Landmark :size="14" class="text-slate-400" />
        水单
        <span v-if="bills.length" class="text-slate-400 font-normal">({{ bills.length }})</span>
      </h4>
      <AppButton size="sm" variant="soft" @click="handleAdd">
        <Plus :size="13" /> 添加水单
      </AppButton>
    </div>

    <p v-if="needsWaterBill && !bills.length"
       class="mb-2 rounded-lg bg-amber-50 border border-amber-200/80 px-3 py-2 text-xs text-amber-700">
      住宿 {{ nights }} 晚，按规定超过 1 天需补充水单。点击「添加水单」选择图片或 PDF。
    </p>

    <div v-if="bills.length" class="grid grid-cols-4 gap-2">
      <figure v-for="item in billItems" :key="item.path"
              class="relative group border rounded-lg overflow-hidden bg-slate-100">
        <template v-if="item.status === 'loading'">
          <div class="h-24 flex items-center justify-center text-slate-400">
            <Loader2 class="animate-spin" :size="15" />
          </div>
        </template>
        <template v-else-if="item.status === 'error'">
          <div class="h-24 flex flex-col items-center justify-center gap-1 text-rose-500 px-1.5 text-center">
            <FileWarning :size="16" />
            <span class="text-[11px] leading-tight">预览失败</span>
          </div>
        </template>
        <template v-else>
          <button type="button"
                  class="block w-full cursor-zoom-in group/thumb focus-visible:outline-2 focus-visible:outline-primary-500"
                  :aria-label="`放大查看水单 ${item.name}`" @click.stop="openViewer(item)">
            <img :src="item.pages[0]" :alt="item.name" class="w-full h-24 object-contain" />
            <span class="absolute inset-0 flex items-center justify-center bg-slate-950/0 group-hover/thumb:bg-slate-950/35 transition-colors pointer-events-none">
              <span class="w-7 h-7 rounded-full bg-white/95 text-slate-700 flex items-center justify-center opacity-0 group-hover/thumb:opacity-100 transition-opacity shadow-card">
                <ZoomIn :size="14" />
              </span>
            </span>
          </button>
        </template>

        <button type="button"
                class="absolute top-1 right-1 w-6 h-6 rounded-md bg-white/90 text-slate-500 hover:text-rose-600 flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity shadow-card"
                :aria-label="`移除水单 ${item.name}`" :title="`移除 ${item.name}`" @click.stop="handleRemove(item.path)">
          <Trash2 :size="13" />
        </button>

        <figcaption class="text-[11px] text-slate-500 bg-white/85 px-1.5 py-0.5 truncate border-t border-slate-100"
                    :title="item.name">
          {{ item.name }}
        </figcaption>
      </figure>
    </div>

    <p v-else-if="!needsWaterBill" class="text-xs text-slate-400">
      尚未添加。若这张发票对应的住宿超过 1 天，需要补充水单。
    </p>
  </div>

  <WaterBillConfirmModal :visible="confirmVisible" :files="pending" @confirm="handleConfirm"
                         @cancel="closeConfirm" @reselect="handleAdd" />

  <WaterBillLightbox :visible="viewerOpen" :pages="viewerPages" :title="viewerTitle"
                     @close="viewerOpen = false" />
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { Landmark, Plus, Loader2, FileWarning, Trash2, ZoomIn } from 'lucide-vue-next'
import type { Invoice } from '../types'
import AppButton from './ui/AppButton.vue'
import WaterBillConfirmModal from './WaterBillConfirmModal.vue'
import WaterBillLightbox from './WaterBillLightbox.vue'
import { toast } from '../composables/toast'
import {
  pickWaterBillFiles,
  renderWaterBillPreviews,
  type WaterBillPreview,
} from '../composables/useWaterBill'

const props = defineProps<{ invoice: Invoice; compact?: boolean }>()
const emit = defineEmits<{ (e: 'save', waterBills: string[]): void }>()

const bills = ref<string[]>([...(props.invoice.water_bills ?? [])])
const pending = ref<WaterBillPreview[]>([])
const confirmVisible = ref(false)
const billItems = ref<WaterBillPreview[]>([])
let renderToken = 0

// 全屏放大查看已添加的水单
const viewerOpen = ref(false)
const viewerPages = ref<string[]>([])
const viewerTitle = ref('')

function openViewer(item: WaterBillPreview) {
  if (!item.pages.length) return
  viewerPages.value = item.pages
  viewerTitle.value = item.name
  viewerOpen.value = true
}

// 父级回写或切换发票时同步本地列表
watch(() => props.invoice, inv => {
  bills.value = [...(inv.water_bills ?? [])]
}, { immediate: true })

const nights = computed(() => props.invoice.hotel_detail?.nights ?? 0)
const needsWaterBill = computed(() => props.invoice.category === 'Hotel' && nights.value > 1)

const compactClass = computed(() => {
  if (!bills.value.length && needsWaterBill.value) return 'border-amber-300 bg-amber-50 text-amber-700 hover:bg-amber-100'
  if (bills.value.length) return 'border-emerald-300 bg-emerald-50 text-emerald-700 hover:bg-emerald-100'
  return 'border-slate-200 bg-white text-slate-500 hover:border-primary-300 hover:text-primary-700'
})

const tip = computed(() => {
  if (bills.value.length) return `已添加 ${bills.value.length} 份水单，点击继续添加`
  if (needsWaterBill.value) return '住宿超过 1 天需补水单，点击添加'
  return '添加水单文件'
})

// 已添加水单的缩略预览（仅详情区块需要）
async function loadThumbnails() {
  if (props.compact || !bills.value.length) {
    billItems.value = []
    return
  }
  const token = ++renderToken
  const files = await renderWaterBillPreviews(bills.value)
  if (token === renderToken) billItems.value = files
}
watch(bills, loadThumbnails, { immediate: true })

async function handleAdd() {
  let paths: string[]
  try {
    paths = await pickWaterBillFiles()
  } catch (e) {
    toast(`打开文件选择器失败：${e instanceof Error ? e.message : e}`, 'error')
    return
  }
  if (!paths.length) return
  pending.value = await renderWaterBillPreviews(paths)
  confirmVisible.value = true
}

function closeConfirm() {
  confirmVisible.value = false
  pending.value = []
}

function handleConfirm(paths: string[]) {
  if (!paths.length) {
    closeConfirm()
    return
  }
  const next = [...bills.value]
  let added = 0
  for (const p of paths) {
    if (!next.includes(p)) {
      next.push(p)
      added++
    }
  }
  closeConfirm()
  if (!added) {
    toast('所选文件已在列表中', 'info')
    return
  }
  bills.value = next
  emit('save', next)
  toast(`已添加 ${added} 份水单`, 'success')
}

function handleRemove(path: string) {
  const next = bills.value.filter(p => p !== path)
  bills.value = next
  emit('save', next)
  toast('已移除水单', 'info')
}
</script>
