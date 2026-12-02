<template>
  <section class="card overflow-hidden">
    <!-- 头部：状态摘要 + 入口 -->
    <header class="flex flex-wrap items-center justify-between gap-x-4 gap-y-3 px-4 py-3.5 border-b border-slate-100">
      <div class="flex items-center gap-2.5 min-w-0">
        <span class="w-8 h-8 rounded-xl bg-primary-50 text-primary-600 flex items-center justify-center shrink-0">
          <Landmark :size="16" />
        </span>
        <h3 class="font-display text-base font-bold text-slate-800">水单自动绑定</h3>
        <p v-if="store.hasWaterBills" class="text-xs text-slate-500 tabular-nums">
          <span class="text-emerald-600 font-semibold">{{ store.autoBindable.length }}</span> 可自动绑定
          <span v-if="store.pendingConfirm.length" class="text-amber-600 font-semibold"> · {{ store.pendingConfirm.length }} 待确认</span>
          <span v-if="store.unmatched.length" class="text-slate-500"> · {{ store.unmatched.length }} 未匹配</span>
          <span v-if="store.failed.length" class="text-rose-600"> · {{ store.failed.length }} 识别失败</span>
        </p>
        <p v-else class="text-xs text-slate-400">按住宿发票的入住/离店日期自动归位</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <AppButton size="sm" variant="soft" :loading="store.loading" @click="handlePick(false)">
          <FileUp :size="13" /> 选择水单
        </AppButton>
        <!-- Android 没有文件夹选择：多选的「选择水单」已能覆盖同一场景，入口隐藏避免误导 -->
        <AppButton v-if="!isAndroid" size="sm" :loading="store.loading" @click="handlePick(true)">
          <FolderOpen :size="13" /> 选择文件夹
        </AppButton>
        <AppButton v-if="store.autoBindable.length" size="sm" variant="primary"
                   :disabled="appliedCount === store.autoBindable.length" @click="handleBindAll">
          <Link2 :size="13" />
          {{ appliedCount === store.autoBindable.length ? '已全部绑定' : `一键绑定 ${store.autoBindable.length} 份` }}
        </AppButton>
      </div>
    </header>

    <!-- 空态：说明清楚该做什么，而不是只留一个按钮 -->
    <div v-if="!store.hasWaterBills" class="px-4 py-6">
      <p class="text-sm text-slate-500 leading-relaxed">
        住宿发票超过 1 晚需补充水单。选入水单照片或 PDF 后，助手会读出每份水单的<b class="text-slate-700">入住 / 离店日期与金额</b>，
        再按日期区间与住宿发票对上号——连住多晚拆成多张发票时也认得准。
      </p>
      <p class="mt-2 text-xs text-slate-400">
        没有住宿发票时无法自动归位，仍可逐张在发票详情里手动添加。
      </p>
    </div>

    <!-- 识别进度 -->
    <div v-else-if="store.loading" class="px-4 py-3 flex items-center gap-2.5 text-sm text-slate-500">
      <Loader2 :size="15" class="animate-spin text-primary-500 shrink-0" />
      <span v-if="store.progress">
        正在识别 {{ store.progress.fileName }}（{{ store.progress.index + 1 }}/{{ store.progress.total }}）
      </span>
      <span v-else>正在识别水单…</span>
    </div>

    <ul v-else class="divide-y divide-slate-100">
      <li v-for="(bill, i) in store.bills" :key="bill.id"
          class="px-4 py-3 flex flex-wrap items-start gap-x-3.5 gap-y-2.5 animate-fade-in-up"
          :style="{ animationDelay: `${Math.min(i, 8) * 55}ms` }">
        <!-- 缩略图：可点开放大核对原图 -->
        <button type="button"
                class="w-14 h-14 rounded-lg border border-slate-200 bg-slate-50 overflow-hidden shrink-0
                       cursor-zoom-in hover:border-primary-300 focus-visible:outline-2 focus-visible:outline-primary-500"
                :aria-label="`放大查看水单 ${bill.name}`" @click="openPreview(bill)">
          <img v-if="previewOf(bill.path)" :src="previewOf(bill.path)!" :alt="bill.name"
               class="w-full h-full object-cover" />
          <FileWarning v-else :size="16" class="mx-auto mt-4 text-slate-300" />
        </button>

        <!-- 识别结果 -->
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2 flex-wrap">
            <p class="text-sm font-medium text-slate-800 truncate" :title="bill.name">
              {{ bill.hotel_name || bill.name }}
            </p>
            <AppBadge :tone="toneOf(bill)" :dot="false">{{ badgeText(bill) }}</AppBadge>
          </div>
          <p class="text-xs text-slate-500 mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <span class="tabular-nums">{{ stayRangeText(bill) }}</span>
            <span v-if="bill.nights" class="text-slate-400">{{ bill.nights }} 晚</span>
            <span v-if="bill.total_amount" class="font-semibold text-slate-700 tabular-nums">
              ¥{{ bill.total_amount.toFixed(2) }}
            </span>
          </p>
          <p class="text-[11px] text-slate-400 mt-0.5 truncate" :title="bill.error ?? ''">
            <template v-if="bill.error">{{ bill.error }}</template>
            <template v-else>
              <span v-if="bill.guest_name || bill.room_number">{{ [bill.guest_name, bill.room_number && `房 ${bill.room_number}`].filter(Boolean).join(' · ') }} · </span>日期{{ DATE_SOURCE_LABELS[bill.date_source] }}识别
            </template>
          </p>
          <!-- 匹配依据独占一行：放在 chip 旁边会被截断，而这正是「凭什么这么绑」的唯一说明 -->
          <p v-if="bill.match_reason" class="text-[11px] text-slate-500 mt-1 leading-relaxed">
            {{ bill.match_reason }}
          </p>
        </div>

        <!-- 目标发票：下拉即改绑 -->
        <div class="w-full sm:w-72 shrink-0 flex items-center gap-1.5">
          <select class="input-sm !py-1 cursor-pointer" :value="bill.matched_invoice_id ?? ''"
                  :disabled="!!bill.error || store.loading" @change="handleAssign(bill, ($event.target as HTMLSelectElement).value)">
            <option value="">未指定发票</option>
            <option v-for="opt in options" :key="opt.id" :value="opt.id">{{ opt.label }}</option>
          </select>
          <button type="button"
                  class="w-7 h-7 rounded-lg flex items-center justify-center text-slate-500 hover:text-rose-600 hover:bg-rose-50 transition-all shrink-0"
                  :aria-label="`移除水单 ${bill.name}`" :title="`移除 ${bill.name}`" @click="handleRemove(bill)">
            <Trash2 :size="13" />
          </button>
        </div>
      </li>
    </ul>

    <WaterBillLightbox :visible="viewerOpen" :pages="viewerPages" :title="viewerTitle" @close="viewerOpen = false" />
  </section>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { Landmark, Loader2, Trash2, FileWarning, FileUp, FolderOpen, Link2 } from 'lucide-vue-next'
import type { Invoice, WaterBill } from '../types'
import { DATE_SOURCE_LABELS, invoiceOptions, isAutoBindable, stayRangeText } from '../types/water-bill'
import { useWaterBillStore, type WaterBillProgress } from '../stores/waterBill'
import { renderWaterBillPreviews, type WaterBillPreview } from '../composables/useWaterBill'
import WaterBillLightbox from './WaterBillLightbox.vue'
import AppBadge from './ui/AppBadge.vue'
import AppButton from './ui/AppButton.vue'
import { toast } from '../composables/toast'
import { isAndroid } from '../composables/platform'

const props = defineProps<{ invoices: Invoice[] }>()
const emit = defineEmits<{ (e: 'apply', bindings: Record<string, string[]>): void }>()

const store = useWaterBillStore()

/// 只列住宿发票，标签里带上入离区间与金额，便于肉眼核对后再确认
const options = computed(() => invoiceOptions(props.invoices))

/// 已经落到发票上的水单份数：用来判断「一键绑定」是否还有事可做
const appliedCount = computed(() => {
  let n = 0
  for (const b of store.bills) {
    if (!isAutoBindable(b.match_level) || !b.matched_invoice_id) continue
    const inv = props.invoices.find(i => i.id === b.matched_invoice_id)
    if (inv?.water_bills?.includes(b.path)) n++
  }
  return n
})

// ── 缩略图 ────────────────────────────────────────────────────────
const previews = ref<Record<string, string>>({})
let previewToken = 0

async function loadPreviews() {
  const token = ++previewToken
  const files = await renderWaterBillPreviews(store.bills.map(b => b.path))
  if (token !== previewToken) return
  const map: Record<string, string> = {}
  for (const f of files as WaterBillPreview[]) {
    if (f.pages.length) map[f.path] = f.pages[0]
  }
  previews.value = map
}
function previewOf(path: string): string | undefined {
  return previews.value[path]
}

const viewerOpen = ref(false)
const viewerPages = ref<string[]>([])
const viewerTitle = ref('')
async function openPreview(bill: WaterBill) {
  const files = await renderWaterBillPreviews([bill.path])
  if (!files[0]?.pages.length) {
    toast('无法预览该水单', 'error')
    return
  }
  viewerPages.value = files[0].pages
  viewerTitle.value = bill.name
  viewerOpen.value = true
}

// ── 交互 ──────────────────────────────────────────────────────────
async function handlePick(folder: boolean) {
  try {
    const paths = await store.pickFiles(folder)
    if (!paths.length) return
    const parsed = await store.recognize(paths)
    await store.rematch(props.invoices)
    const failed = parsed.filter(p => p.error).length
    if (failed) {
      toast(`识别完成，${parsed.length - failed} 份成功，${failed} 份失败`, 'error')
    } else {
      toast(`已识别 ${parsed.length} 份水单`, 'success')
    }
  } catch (e) {
    toast(`选择水单失败：${e instanceof Error ? e.message : e}`, 'error')
  }
}

async function handleAssign(bill: WaterBill, invoiceId: string) {
  try {
    await store.assign(bill.id, invoiceId || null, props.invoices)
  } catch (e) {
    toast(`指定发票失败：${e instanceof Error ? e.message : e}`, 'error')
  }
}

function handleRemove(bill: WaterBill) {
  store.remove(bill.id)
  toast(`已移除 ${bill.name}`, 'info')
}

function handleBindAll() {
  const bindings = store.bindingsToApply(true)
  if (!Object.keys(bindings).length) return
  emit('apply', bindings)
}

// ── 状态展示 ──────────────────────────────────────────────────────
function toneOf(bill: WaterBill) {
  if (bill.error) return 'danger' as const
  if (!bill.matched_invoice_id) return 'neutral' as const
  return isAutoBindable(bill.match_level) ? 'success' as const : 'warning' as const
}

function badgeText(bill: WaterBill): string {
  if (bill.error) return '识别失败'
  if (!bill.matched_invoice_id) return '未匹配'
  return isAutoBindable(bill.match_level) ? '可自动绑定' : '需确认'
}

// ── 生命周期：进度事件 + 缩略图 ──────────────────────────────────
// 缩略图跟着水单池走：识别出新水单后要补渲染，移除后要丢掉缓存
watch(() => store.bills.map(b => b.path).join('|'), loadPreviews)

let unlisten: UnlistenFn | null = null
onMounted(async () => {
  unlisten = await listen<WaterBillProgress>('water-bill-progress', e => store.setProgress(e.payload))
  await loadPreviews()
})
onBeforeUnmount(() => unlisten?.())
</script>
