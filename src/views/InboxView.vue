<template>
  <div class="max-w-4xl mx-auto px-4 sm:px-5 py-6 pb-8">
    <LoadingOverlay :visible="isLoading" :message="loadingMessage" :progress="recognizeProgressPercent" />
    <LoadingOverlay :visible="matchStore.loading && !isLoading" :message="matchProgressText" :progress="matchProgressPercent" />

    <!-- 页头 -->
    <div class="flex flex-wrap items-center justify-between gap-3 mb-6 animate-fade-in-up">
      <div>
        <h2 class="font-display text-2xl font-bold text-slate-900">收集箱</h2>
        <p class="text-sm text-slate-500 mt-1">所有票据和账单先到这里，自动识别、自动匹配，需要人工的会留在待处理</p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <AppButton variant="soft" size="sm" @click="blankVisible = true">
          <Plus :size="14" />
          手动添加空发票
        </AppButton>
        <AppButton variant="soft" size="sm" @click="blankPaymentVisible = true">
          <Plus :size="14" />
          手动添加支付记录
        </AppButton>
        <AppButton variant="secondary" size="sm" :disabled="globalLoading" @click="handleGlobalImport">
          <FolderOpen :size="14" />
          全局导入
        </AppButton>
        <AppButton v-if="invoiceStore.invoices.length || paymentStore.payments.length" variant="ghost" size="sm"
                   class="text-primary-700 hover:bg-primary-50" @click="handleClearAll">
          <Trash2 :size="14" />
          清空全部
        </AppButton>
      </div>
    </div>

    <!-- 统一导入区 -->
    <div class="animate-fade-in-up" style="animation-delay: 60ms">
      <InvoiceDropZone :loading="invoiceStore.loading" @files-selected="handleInvoiceFiles" @bills-import="handleBillImport" />
    </div>

    <!-- 自动匹配条 -->
    <section v-if="canMatch || hasMatched" class="card mt-6 px-4 sm:px-5 py-4 flex flex-wrap items-center justify-between gap-4 animate-fade-in-up" style="animation-delay: 100ms">
      <div class="flex items-center gap-4 sm:gap-6 min-w-0">
        <span class="w-10 h-10 rounded-lg bg-primary-50 border border-primary-200/70 text-primary-700 flex items-center justify-center shrink-0">
          <ScanSearch :size="18" />
        </span>
        <div class="flex items-center gap-4 sm:gap-6">
          <span class="text-sm text-slate-600">已匹配 <b class="num text-xl font-bold text-slate-900">{{ matchCount }}</b></span>
          <span class="w-px h-7 bg-slate-200" />
          <span class="text-sm text-slate-600">未匹配 <b class="num text-xl font-bold" :class="pendingCount > 0 ? 'text-amber-700' : 'text-slate-900'">{{ pendingCount }}</b></span>
        </div>
      </div>
      <button class="btn-seal px-6 py-2.5 text-sm shrink-0"
              :disabled="!canMatch || matchStore.loading" @click="runAutoMatch">
        <Loader2 v-if="matchStore.loading" :size="16" class="animate-spin" />
        <Sparkles v-else :size="16" />
        {{ matchProgress ? `正在匹配 ${matchProgress.index + 1}/${matchProgress.total}` : (matchStore.loading ? '正在匹配...' : (hasMatched ? '重新自动匹配' : '开始自动匹配')) }}
      </button>
    </section>

    <!-- 解析失败错误区 -->
    <div v-if="invoiceStore.parseErrors.length" class="mt-8 animate-fade-in-up">
      <div class="flex items-center gap-2 mb-3">
        <AlertTriangle :size="16" class="text-amber-600" />
        <h3 class="font-display text-base font-bold text-amber-800">有 {{ invoiceStore.parseErrors.length }} 张票据未能识别</h3>
        <p class="text-xs text-amber-600/80">可重试或手动补录</p>
      </div>
      <div class="space-y-2">
        <div v-for="err in invoiceStore.parseErrors" :key="err.id"
             class="group flex flex-wrap items-center justify-between gap-3 bg-amber-50/70 border border-amber-200/80 rounded-lg px-4 py-3 shadow-card animate-scale-in">
          <div class="flex-1 min-w-0">
            <p class="text-sm font-medium text-amber-900 truncate">{{ err.fileName }}</p>
            <p class="text-xs text-amber-700/90 truncate mt-0.5">{{ err.message }}</p>
          </div>
          <div class="flex gap-2 shrink-0 ml-2">
            <AppButton variant="primary" size="sm" @click="openManualEntry(err)">手动填写</AppButton>
            <AppButton variant="secondary" size="sm" @click="retryParseError(err)" :disabled="retryingIds.includes(err.id)" :loading="retryingIds.includes(err.id)">
              {{ retryingIds.includes(err.id) ? '' : '重试' }}
            </AppButton>
            <button @click="invoiceStore.removeParseError(err.id)" class="w-7 h-7 rounded-md flex items-center justify-center text-amber-400 hover:text-primary-700 hover:bg-primary-50 transition-colors" title="删除" aria-label="删除">
              <X :size="14" />
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- 待处理队列：未匹配发票，处理完再去行程档案 -->
    <section v-if="matchStore.unmatchedInvoices.length" ref="pendingSection" class="mt-8">
      <div class="rounded-lg border border-amber-300 bg-amber-50/60 p-3 md:p-4 animate-fade-in-up">
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 mb-3 px-1">
          <div class="flex items-center gap-2.5 min-w-0">
            <span class="w-8 h-8 rounded-lg bg-amber-100 text-amber-800 flex items-center justify-center shrink-0">
              <AlertTriangle :size="16" />
            </span>
            <h3 class="font-display text-base font-bold text-amber-900 truncate">
              待处理 · 未匹配发票（{{ filteredUnmatchedInvoices.length }}<template v-if="activeCategory">/{{ matchStore.unmatchedInvoices.length }}</template>）
            </h3>
          </div>
          <p class="text-xs text-amber-800">处理完再归档导出，避免报销材料缺项</p>
        </div>

        <div class="space-y-2">
          <div v-for="(inv, i) in filteredUnmatchedInvoices" :key="inv.id"
               class="card card-hover group flex flex-wrap items-center justify-between gap-3 px-4 py-3 cursor-pointer animate-fade-in-up"
               :style="{ animationDelay: `${i * 50}ms` }"
               @click="handleViewInvoice(inv)">
            <div class="flex items-center gap-3 min-w-0">
              <span class="w-9 h-9 rounded-lg flex items-center justify-center shrink-0"
                    :class="getCategoryIconWrap(inv.category)">
                <AppIcon :name="getCategoryIcon(inv.category)" :size="16" />
              </span>
              <div class="min-w-0">
                <p class="font-medium text-slate-800 truncate num">{{ inv.invoice_number || '无编号' }}</p>
                <p class="text-xs text-slate-400 truncate">{{ inv.seller_name || '未知销售方' }}</p>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-2 sm:gap-3 shrink-0">
              <span class="font-bold text-slate-800 num">¥{{ inv.amount.toFixed(2) }}</span>
              <select :value="inv.category" @change="handleUpdateCategory(inv.id, ($event.target as HTMLSelectElement).value as InvoiceCategory)" @click.stop
                      class="input-sm !w-auto !py-1 text-xs cursor-pointer"
                      :class="getCategoryBadgeClass(inv.category)">
                <option v-for="(label, key) in CATEGORY_LABELS" :key="key" :value="key">{{ label }}</option>
              </select>
              <WaterBillManager compact :invoice="inv" @save="(bills) => handleWaterBillSave({ ...inv, water_bills: bills })" />
              <AppButton variant="primary" size="sm" @click.stop="startManualMatch(inv)">
                <Wand2 :size="13" /> 手动匹配
              </AppButton>
              <button @click.stop="requestDeleteInvoice(inv.id)"
                      class="w-7 h-7 rounded-md flex items-center justify-center text-slate-300 hover:text-primary-700 hover:bg-primary-50 transition-all opacity-0 group-hover:opacity-100 focus:opacity-100 max-sm:opacity-100"
                      :aria-label="'删除发票'" title="删除发票">
                <X :size="14" />
              </button>
            </div>
          </div>
        </div>

        <p v-if="matchStore.unmatchedPayments.length" class="mt-3 px-1 pt-3 border-t border-amber-200 text-xs text-amber-800">
          另有 {{ matchStore.unmatchedPayments.length }} 笔支付记录未配票——支付多于发票属正常，不计入待处理
        </p>
      </div>
    </section>

    <!-- 水单自动绑定：住宿发票超过 1 晚需补水单，处理发票时顺手归位 -->
    <section v-if="hasHotelInvoices" class="mt-6">
      <WaterBillAutoBindPanel :invoices="pageInvoices" @apply="handleWaterBillApply" />
    </section>

    <!-- 发票列表 -->
    <div v-if="invoiceStore.invoices.length" class="mt-10 animate-fade-in-up">
      <div class="flex items-center justify-between mb-3">
        <h3 class="font-display text-base font-bold text-slate-800 flex items-center gap-2">
          <Receipt :size="17" class="text-primary-700" />
          已识别发票（{{ invoiceCountText }}）
        </h3>
        <span class="text-xs text-slate-400">点击卡片可展开行程明细</span>
      </div>
      <CategoryFilterChips v-model="activeCategory" :counts="categoryCounts"
                           :total="pageInvoices.length" class="mb-3" />
      <TransitionGroup name="card-flow" tag="div" class="grid gap-3">
        <InvoiceCard v-for="(inv, i) in filteredInvoices" :key="inv.id" :invoice="inv"
                     :style="{ transitionDelay: `${Math.min(i * 40, 320)}ms` }"
                     @remove="requestDeleteInvoice" @view-detail="openInvoiceDetail"
                     @water-bill-save="(bills) => handleWaterBillSave({ ...inv, water_bills: bills })" />
      </TransitionGroup>
    </div>

    <!-- 未匹配支付 -->
    <section v-if="matchStore.unmatchedPayments.length" class="mt-8">
      <button @click="showUnmatchedPayments = !showUnmatchedPayments" class="cursor-pointer select-none text-left w-full animate-fade-in-up"
              :aria-expanded="showUnmatchedPayments">
        <div class="flex items-center gap-2">
          <ChevronRight :size="15" class="text-slate-400 transition-transform duration-200" :class="{ 'rotate-90': showUnmatchedPayments }" />
          <h3 class="font-display text-base font-bold text-slate-700">未匹配支付（{{ matchStore.unmatchedPayments.length }}）</h3>
          <span class="hidden sm:inline text-xs text-slate-400">支付记录常多于发票，属正常情况</span>
        </div>
      </button>
      <div v-show="showUnmatchedPayments" class="ml-5 mt-3 space-y-2">
        <div v-for="p in matchStore.unmatchedPayments" :key="p.id"
             class="card card-hover px-4 py-3 flex items-center justify-between gap-3 cursor-pointer animate-fade-in-up"
             @click="handleViewSinglePayment(p)">
          <div class="flex items-center gap-3 min-w-0">
            <span class="w-8 h-8 rounded-lg flex items-center justify-center shrink-0"
                  :class="getPaymentSourceTileClass(p.source)">
              <AppIcon name="table" :size="14" />
            </span>
            <div class="min-w-0">
              <p class="text-sm font-medium text-slate-700 truncate">{{ p.merchant_name }}</p>
              <span class="text-xs text-slate-400 num">{{ p.transaction_time }} · {{ getPaymentSourceLabel(p.source) }}</span>
            </div>
          </div>
          <span class="text-sm font-semibold text-slate-800 num shrink-0">¥{{ p.amount.toFixed(2) }}</span>
        </div>
      </div>
    </section>

    <!-- 账单导入 -->
    <div class="mt-10 border-t border-dashed border-slate-300 pt-8 animate-fade-in-up">
      <div class="flex items-center justify-between mb-3">
        <h3 class="font-display text-base font-bold text-slate-800 flex items-center gap-2">
          <Wallet :size="17" class="text-emerald-700" />
          支付账单（{{ paymentStore.payments.length }} 条）
        </h3>
        <details class="group">
          <summary class="text-xs text-slate-400 cursor-pointer hover:text-primary-700 transition-colors select-none list-none flex items-center gap-1.5">
            <ChevronRight :size="13" class="transition-transform duration-200 group-open:rotate-90" />
            账单下载指引
          </summary>
          <div class="mt-2 space-y-1.5 pl-1">
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="chip bg-emerald-50 text-emerald-800 border border-emerald-200/70">微信</span>
              <span>支付 → 账单 → 账单明细 → ··· → 下载账单 → 用于个人对账</span>
            </div>
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="chip bg-primary-50 text-primary-700 border border-primary-200/70">支付宝</span>
              <span>我的 → 账单 → ··· → 开具交易流水证明 → 用于个人对账</span>
            </div>
          </div>
        </details>
      </div>
      <BillImporter @import="handleBillImport" />
      <PaymentTable v-if="paymentStore.payments.length" :payments="paymentStore.payments" @remove="paymentStore.removePayment" class="mt-4 card overflow-hidden" />
    </div>

    <!-- 底部 sticky：去行程档案 -->
    <div class="sticky bottom-4 mt-10 z-30">
      <div class="glass rounded-lg shadow-card-lg px-4 sm:px-5 py-4 flex items-center justify-between gap-4 transition-colors duration-300"
           :class="hasPending ? '!border-amber-300' : ''">
        <div class="hidden sm:flex items-center gap-5 text-sm min-w-0">
          <span class="text-slate-600"><b class="num text-lg text-slate-900">{{ invoiceStore.invoices.length }}</b> 张发票</span>
          <span class="text-slate-600"><b class="num text-lg text-emerald-700">{{ paymentStore.payments.length }}</b> 条账单</span>
          <span v-if="hasPending" class="inline-flex items-center gap-1.5 font-semibold text-amber-800">
            <AlertTriangle :size="15" class="shrink-0" /><b class="num text-lg">{{ pendingCount }}</b> 张未匹配
          </span>
          <span v-else-if="hasMatched" class="text-emerald-700"><CheckCircle2 :size="15" class="inline-block -mt-0.5 mr-1" />全部处理完毕</span>
        </div>
        <button v-if="hasPending" class="btn-caution px-6 py-2.5 text-sm shrink-0" @click="showTripsConfirm = true">
          <AlertTriangle :size="16" />
          仍要去行程档案
          <ArrowRight :size="16" />
        </button>
        <button v-else class="btn-seal px-6 py-2.5 text-sm shrink-0" :disabled="!hasMatched" @click="goTrips">
          去行程档案
          <ArrowRight :size="16" />
        </button>
      </div>
    </div>

    <!-- 弹窗 -->
    <InvoiceDetailModal :visible="detailVisible" :invoice="selectedInvoice" @close="detailVisible = false" @save="handleDetailSave" @water-bill-save="handleWaterBillSave" />
    <ManualInvoiceEntryModal :visible="manualVisible" :file-path="manualEntryFile" :error-id="manualEntryErrorId"
                             @close="manualVisible = false" @save="handleManualSave" />
    <BlankInvoiceEntryModal :visible="blankVisible" @close="blankVisible = false" @save="handleBlankSave" />
    <BlankPaymentEntryModal :visible="blankPaymentVisible" @close="blankPaymentVisible = false" @save="handleBlankPaymentSave" />
    <ConfirmDialog :visible="clearConfirmVisible" title="清空全部数据"
                   message="确定清空全部发票、账单与匹配数据？此操作不可撤销。"
                   confirm-text="清空" @confirm="doClearAll" @cancel="clearConfirmVisible = false" />
    <ConfirmDialog :visible="deleteTarget !== null" title="删除发票" :message="deleteMessage"
                   confirm-text="删除" @confirm="confirmDeleteInvoice" @cancel="deleteTarget = null" />
    <!-- 带未处理发票前往行程档案前的确认 -->
    <ConfirmDialog
      :visible="showTripsConfirm"
      :title="`还有 ${pendingCount} 张发票未匹配`"
      message="未匹配的发票不会进入任何行程档案，导出的报销材料可能缺项。建议先在上方待处理队列处理。"
      confirm-text="仍要前往"
      cancel-text="返回处理"
      @confirm="confirmGoTrips"
      @cancel="cancelGoTrips"
    />

    <!-- 手动匹配对话框 -->
    <MatchAdjustDialog
      :visible="showAdjustDialog"
      :invoice="adjustingInvoice"
      :current-payments="adjustingMatch?.payments || []"
      :current-pairs="adjustingMatch?.itinerary_payment_pairs || []"
      :available-payments="matchStore.unmatchedPayments"
      :used-payments="otherUsedPayments"
      :used-owners="usedOwners"
      @close="handleAdjustClose"
      @confirm="handleManualMatch"
      @create-payment="handleCreatePayment"
    />

    <!-- 支付详情弹窗 -->
    <PaymentDetailModal
      :visible="showPaymentDetail"
      :payments="viewingPayments"
      :initial-index="viewingPaymentIndex"
      @close="showPaymentDetail = false"
    />
  </div>
</template>

<script setup lang="ts">
import { computed, ref, onMounted, onUnmounted } from 'vue'
import { useRouter } from 'vue-router'
import {
  Plus, FolderOpen, Trash2, Receipt, Wallet, AlertTriangle, X, ArrowRight, ChevronRight,
  ScanSearch, Sparkles, CheckCircle2, Wand2, Loader2,
} from 'lucide-vue-next'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import InvoiceDropZone from '../components/InvoiceDropZone.vue'
import InvoiceCard from '../components/InvoiceCard.vue'
import BillImporter from '../components/BillImporter.vue'
import PaymentTable from '../components/PaymentTable.vue'
import LoadingOverlay from '../components/LoadingOverlay.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppIcon from '../components/ui/AppIcon.vue'
import CategoryFilterChips from '../components/ui/CategoryFilterChips.vue'
import { toast } from '../composables/toast'
import InvoiceDetailModal from '../components/InvoiceDetailModal.vue'
import ManualInvoiceEntryModal from '../components/ManualInvoiceEntryModal.vue'
import BlankInvoiceEntryModal from '../components/BlankInvoiceEntryModal.vue'
import BlankPaymentEntryModal from '../components/BlankPaymentEntryModal.vue'
import ConfirmDialog from '../components/ui/ConfirmDialog.vue'
import MatchAdjustDialog from '../components/MatchAdjustDialog.vue'
import PaymentDetailModal from '../components/PaymentDetailModal.vue'
import WaterBillManager from '../components/WaterBillManager.vue'
import WaterBillAutoBindPanel from '../components/WaterBillAutoBindPanel.vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { consumePendingDrop } from '../composables/pendingDrop'
import { useCountUp } from '../composables/useCountUp'
import type { Invoice, InvoiceCategory, ParseError, PaymentRecord, MatchResult, ItineraryPaymentPair } from '../types'
import { CATEGORY_LABELS } from '../types/invoice'
import { getCategoryBadgeClass, getCategoryIcon } from '../utils/category'
import { getPaymentSourceLabel, getPaymentSourceTileClass } from '../utils/payment'

const invoiceStore = useInvoiceStore()
const paymentStore = usePaymentStore()
const matchStore = useMatchStore()
const router = useRouter()

// ── 发票类别筛选（同时作用于待处理队列与发票列表） ──────────
const activeCategory = ref<InvoiceCategory | null>(null)
const pageInvoices = computed<Invoice[]>(() => [
  ...matchStore.matches.map(m => m.invoice),
  ...matchStore.unmatchedInvoices,
])
const categoryCounts = computed(() => {
  const counts: Partial<Record<InvoiceCategory, number>> = {}
  for (const inv of invoiceStore.invoices) counts[inv.category] = (counts[inv.category] || 0) + 1
  return counts
})
const filteredInvoices = computed(() =>
  activeCategory.value ? invoiceStore.invoices.filter(i => i.category === activeCategory.value) : invoiceStore.invoices
)
const filteredUnmatchedInvoices = computed(() =>
  activeCategory.value ? matchStore.unmatchedInvoices.filter(i => i.category === activeCategory.value) : matchStore.unmatchedInvoices
)
const invoiceCountText = computed(() =>
  activeCategory.value ? `${filteredInvoices.value.length}/${invoiceStore.invoices.length}` : String(invoiceStore.invoices.length)
)
// 没有住宿发票就没有可绑定的目标，面板整块隐藏
const hasHotelInvoices = computed(() => pageInvoices.value.some(i => i.category === 'Hotel'))

const ICON_WRAPS: Record<InvoiceCategory, string> = {
  Train: 'bg-emerald-100 text-emerald-700',
  Flight: 'bg-primary-100 text-primary-700',
  Insurance: 'bg-cyan-100 text-cyan-700',
  TicketChange: 'bg-amber-100 text-amber-700',
  CityTransport: 'bg-slate-200 text-slate-700',
  Hotel: 'bg-yellow-100 text-yellow-700',
  Meal: 'bg-rose-100 text-rose-700',
  Toll: 'bg-orange-100 text-orange-700',
  Other: 'bg-slate-100 text-slate-600',
}
function getCategoryIconWrap(category: InvoiceCategory) {
  return ICON_WRAPS[category] || ICON_WRAPS.Other
}

// ── 弹窗状态 ──
const detailVisible = ref(false)
const selectedInvoice = ref<Invoice | null>(null)
const manualVisible = ref(false)
const manualEntryFile = ref('')
const manualEntryErrorId = ref('')
const blankVisible = ref(false)
const blankPaymentVisible = ref(false)
const clearConfirmVisible = ref(false)
const deleteTarget = ref<Invoice | null>(null)
const deleteMessage = computed(() => {
  if (!deleteTarget.value) return ''
  const inv = deleteTarget.value
  const name = inv.seller_name || inv.invoice_number || '未命名'
  const payments = matchStore.matches.find(m => m.invoice_id === inv.id)?.payments.length ?? 0
  const tail = payments > 0 ? `其匹配的 ${payments} 笔支付将回到未匹配列表。` : ''
  return `确定删除发票「${name}」？${tail}此操作不可撤销。`
})
const retryingIds = ref<string[]>([])

// 删除发票：收集箱与行程侧都可能命中，两边都要清（只清一边会留下"幽灵发票"）
function requestDeleteInvoice(id: string) {
  deleteTarget.value = matchStore.matches.find(m => m.invoice_id === id)?.invoice
    ?? matchStore.unmatchedInvoices.find(i => i.id === id)
    ?? invoiceStore.invoices.find(i => i.id === id)
    ?? null
}

function confirmDeleteInvoice() {
  if (deleteTarget.value) {
    matchStore.deleteInvoice(deleteTarget.value.id)
    invoiceStore.removeInvoice(deleteTarget.value.id)
    toast('已删除发票，其支付记录已回到未匹配列表', 'info')
  }
  deleteTarget.value = null
}

// ── 导入与识别 ──
// 首页/拖入的文件：消费暂存并直接执行识别（文件夹由 Rust collect_files 递归展开）
onMounted(() => {
  const drop = consumePendingDrop()
  if (!drop) return
  if (drop.invoices.length) handleInvoiceFiles(drop.invoices)
  if (drop.bills.length) handleBillImport(drop.bills)
})

let unlistenRecognize: (() => void) | undefined
let unlistenMatch: (() => void) | undefined
onMounted(async () => {
  unlistenRecognize = await listen<{ index: number; total: number; fileName: string }>('recognize-progress', (e) => {
    recognizeProgress.value = e.payload
  })
  unlistenMatch = await listen<{ index: number; total: number }>('match-progress', (e) => {
    matchProgress.value = e.payload
  })
})
onUnmounted(() => {
  unlistenRecognize?.()
  unlistenMatch?.()
})

const globalLoading = ref(false)
const billLoading = ref(false)

const recognizeProgress = ref<{ index: number; total: number; fileName: string } | null>(null)
const recognizeProgressPercent = computed(() =>
  recognizeProgress.value ? Math.round((recognizeProgress.value.index + 1) / recognizeProgress.value.total * 100) : undefined
)

const isLoading = computed(() => globalLoading.value || invoiceStore.loading || billLoading.value)

const loadingMessage = computed(() => {
  if (recognizeProgress.value && (invoiceStore.loading || globalLoading.value)) {
    const { index, total, fileName } = recognizeProgress.value
    const name = fileName.length > 30 ? fileName.slice(0, 30) + '…' : fileName
    return `正在识别发票 ${index + 1}/${total} · ${name}`
  }
  if (globalLoading.value) return '正在批量导入发票与账单...'
  if (invoiceStore.loading) return '正在识别发票...'
  if (billLoading.value) return '正在解析账单...'
  return '处理中...'
})

async function handleInvoiceFiles(paths: string[]) {
  // 通过 Rust 展开所有路径（目录递归收集、文件直接保留），同时收集发票与账单文件
  const resolved: string[] = await invoke('collect_files', {
    paths,
    extensions: ['pdf', 'jpg', 'jpeg', 'png', 'xlsx', 'xls', 'csv'],
  })
  if (resolved.length === 0) return

  const bills = resolved.filter(p => /\.(xlsx|xls|csv)$/i.test(p))
  const invoiceFiles = resolved.filter(p => !/\.(xlsx|xls|csv)$/i.test(p))
  if (bills.length > 0) await handleBillImport(bills)

  const pdfs = invoiceFiles.filter(p => p.toLowerCase().endsWith('.pdf'))
  const images = invoiceFiles.filter(p => !p.toLowerCase().endsWith('.pdf'))

  recognizeProgress.value = null
  invoiceStore.loading = true
  const skipped: string[] = []
  try {
    for (const path of images) {
      try {
        const added = await invoiceStore.addInvoice(path, 'image')
        if (!added) skipped.push('(图片发票)')
      }
      catch (e) { console.error('添加发票失败:', e) }
    }
    if (pdfs.length > 0) {
      const result: { invoices: any[], errors: [string, string][], duplicates: string[] } = await invoke('batch_recognize', { filePaths: pdfs })
      const crossSkipped = invoiceStore.addInvoicesSkipDuplicates(result.invoices)
      skipped.push(...result.duplicates, ...crossSkipped)
      const errs: ParseError[] = result.errors.map(([name, msg], i) => ({
        id: `pdf-${Date.now()}-${i}`,
        filePath: name,
        fileName: name.replace(/\\/g, '/').split('/').pop() || name,
        message: msg,
      }))
      invoiceStore.addParseErrors(errs)
    }
  } catch (e) {
    console.error('批量识别失败:', e)
  } finally {
    invoiceStore.loading = false
  }
  notifyDuplicates(skipped)
}

async function handleBillImport(paths: string[]) {
  const resolved: string[] = await invoke('collect_files', { paths, extensions: ['xlsx', 'xls', 'csv'] })
  if (resolved.length === 0) return

  billLoading.value = true
  try {
    for (const filePath of resolved) {
      await paymentStore.importBill(filePath)
    }
  } catch (e) {
    console.error('导入账单失败:', e)
  } finally {
    billLoading.value = false
  }
}

async function handleGlobalImport() {
  const { open } = await import('@tauri-apps/plugin-dialog')
  const selected = await open({ directory: true, multiple: true, title: '选择数据文件夹（可多选）' })
  if (!selected) return

  const dirs = Array.isArray(selected) ? selected : [selected]

  recognizeProgress.value = null
  globalLoading.value = true
  let totalInvoices = 0
  let totalPayments = 0
  let allErrors: [string, string][] = []
  const allSkipped: string[] = []

  try {
    const result = await invoke<{
      invoices: any[]
      payments: any[]
      errors: [string, string][]
      duplicates: string[]
    }>('batch_global_import', { dirPaths: dirs })

    const crossSkipped = invoiceStore.addInvoicesSkipDuplicates(result.invoices)
    allSkipped.push(...result.duplicates, ...crossSkipped)
    for (const p of result.payments) {
      paymentStore.payments.push(p)
    }

    totalInvoices += result.invoices.length - crossSkipped.length
    totalPayments += result.payments.length
    allErrors.push(...result.errors)
    const errs: ParseError[] = result.errors.map(([name, msg], i) => ({
      id: `global-${Date.now()}-${i}`,
      filePath: name,
      fileName: name.replace(/\\/g, '/').split('/').pop() || name,
      message: msg,
    }))
    invoiceStore.addParseErrors(errs)

    const errCount = allErrors.length
    const dupCount = allSkipped.length
    const dupLine = dupCount > 0 ? `\n跳过重复发票 ${dupCount} 张：${formatDupDetail(allSkipped)}` : ''
    if (errCount > 0) {
      toast(`全局导入完成。成功：发票 ${totalInvoices} 张，账单 ${totalPayments} 条；失败 ${errCount} 个文件，详见下方错误区。${dupLine}`, 'error')
    } else {
      toast(`全局导入完成！\n共导入发票 ${totalInvoices} 张，账单 ${totalPayments} 条${dupLine}`, 'success')
    }
  } catch (e) {
    console.error('全局导入失败:', e)
    toast('全局导入失败: ' + e, 'error')
  } finally {
    globalLoading.value = false
  }
}

function notifyDuplicates(skipped: string[]) {
  if (skipped.length === 0) return
  toast(`已跳过 ${skipped.length} 张重复发票：\n${formatDupDetail(skipped)}`, 'info')
}

function formatDupDetail(skipped: string[]): string {
  const shown = skipped.slice(0, 5).join('、')
  const more = skipped.length > 5 ? `\n...及其他 ${skipped.length - 5} 张` : ''
  return shown + more
}

function handleClearAll() {
  clearConfirmVisible.value = true
}

function doClearAll() {
  clearConfirmVisible.value = false
  invoiceStore.clearInvoices()
  paymentStore.clearPayments()
  matchStore.clearMatches()
  toast('已清空全部数据', 'info')
}

function openInvoiceDetail(invoice: Invoice) {
  selectedInvoice.value = invoice
  detailVisible.value = true
}

function handleViewInvoice(invoice: Invoice) {
  selectedInvoice.value = invoice
  detailVisible.value = true
}

async function handleDetailSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
  detailVisible.value = false
  // 发票关键字段可能变化，自动重新匹配
  await matchStore.autoMatch(invoiceStore.invoices, paymentStore.payments)
}

/// 水单增删：只落数据，不动详情弹窗（用户还要接着看）
function handleWaterBillSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
  // 发票可能已匹配，match 里的独立副本也要同步，否则导出时水单丢失
  matchStore.updateMatchInvoice(updated)
}

/// 水单面板「一键绑定」：把达到自动绑定强度的水单写进对应发票。
/// 同一张发票已有该文件则跳过，不重复写入也不动用户手动加过的其它水单。
function handleWaterBillApply(bindings: Record<string, string[]>) {
  let invoices = 0
  let files = 0
  for (const [invoiceId, paths] of Object.entries(bindings)) {
    const inv = invoiceStore.invoices.find(i => i.id === invoiceId)
    if (!inv) continue
    const next = [...(inv.water_bills ?? [])]
    let added = 0
    for (const p of paths) {
      if (!next.includes(p)) {
        next.push(p)
        added++
      }
    }
    if (!added) continue
    handleWaterBillSave({ ...inv, water_bills: next })
    invoices++
    files += added
  }
  if (files) toast(`已把 ${files} 份水单绑定到 ${invoices} 张住宿发票`, 'success')
}

function openManualEntry(err: ParseError) {
  manualEntryFile.value = err.filePath
  manualEntryErrorId.value = err.id
  manualVisible.value = true
}

function handleManualSave(invoice: Invoice, errorId: string) {
  invoiceStore.addManualInvoice(invoice)
  invoiceStore.removeParseError(errorId)
  manualVisible.value = false
}

function handleBlankSave(invoice: Invoice) {
  invoiceStore.addManualInvoice(invoice)
  blankVisible.value = false
}

function handleBlankPaymentSave(payment: PaymentRecord) {
  paymentStore.addManualPayment(payment)
  blankPaymentVisible.value = false
  toast('已添加手动支付记录', 'success')
}

async function retryParseError(err: ParseError) {
  if (retryingIds.value.includes(err.id)) return
  retryingIds.value.push(err.id)
  const isImage = /\.(jpg|jpeg|png)$/i.test(err.filePath)
  try {
    if (isImage) {
      const added = await invoiceStore.addInvoice(err.filePath, 'image')
      if (added) {
        invoiceStore.removeParseError(err.id)
      } else {
        toast('该发票已存在，无需重复导入', 'info')
        invoiceStore.removeParseError(err.id)
      }
    } else {
      const result: { invoices: any[], errors: [string, string][], duplicates: string[] } =
        await invoke('batch_recognize', { filePaths: [err.filePath] })
      if (result.invoices.length > 0) {
        invoiceStore.addInvoicesSkipDuplicates(result.invoices)
        invoiceStore.removeParseError(err.id)
      } else if (result.errors.length === 0 && result.duplicates.length > 0) {
        invoiceStore.removeParseError(err.id)
      }
    }
  } catch (e) {
    console.error('重试解析失败:', e)
    toast('重试失败: ' + e, 'error')
  } finally {
    retryingIds.value = retryingIds.value.filter(id => id !== err.id)
  }
}

// ── 自动匹配 ──
const canMatch = computed(() => invoiceStore.invoices.length > 0 && paymentStore.payments.length > 0)
const hasMatched = computed(() => matchStore.matches.length > 0)
const matchProgress = ref<{ index: number; total: number } | null>(null)
const matchProgressPercent = computed(() =>
  matchProgress.value ? Math.round((matchProgress.value.index + 1) / matchProgress.value.total * 100) : undefined
)
const matchProgressText = computed(() =>
  matchProgress.value ? `正在匹配发票与账单 ${matchProgress.value.index + 1}/${matchProgress.value.total}...` : '正在匹配发票与账单...'
)

const matchCount = useCountUp(() => matchStore.matches.length)
const pendingCount = useCountUp(() => matchStore.unmatchedInvoices.length)

async function runAutoMatch() {
  matchProgress.value = null
  try {
    await matchStore.autoMatch(invoiceStore.invoices, paymentStore.payments)
  } catch (e) {
    toast('自动匹配失败: ' + e, 'error')
  } finally {
    // 匹配结束（成功或失败）都必须清掉进度，否则按钮会一直卡在"正在匹配 x/y"
    matchProgress.value = null
  }
}

// ── 手动匹配 ──
const showAdjustDialog = ref(false)
const adjustingInvoice = ref<Invoice | null>(null)
const adjustingMatch = ref<MatchResult | null>(null)

function startManualMatch(invoice: Invoice) {
  adjustingMatch.value = null
  adjustingInvoice.value = invoice
  showAdjustDialog.value = true
}

function handleAdjustClose() {
  showAdjustDialog.value = false
  adjustingMatch.value = null
}

async function handleManualMatch(invoice: Invoice, paymentIds: string[], itineraryPaymentPairs: ItineraryPaymentPair[] = []) {
  // 候选池 = 未匹配 + 已被其他发票占用（可抢占） + 当前匹配，按 id 去重
  const pool = new Map<string, PaymentRecord>()
  for (const p of [
    ...matchStore.unmatchedPayments,
    ...otherUsedPayments.value,
    ...(adjustingMatch.value?.payments || []),
  ]) {
    pool.set(p.id, p)
  }
  const payments = paymentIds
    .map(id => pool.get(id))
    .filter((p): p is PaymentRecord => !!p)
  await matchStore.manualMatch(invoice, payments, itineraryPaymentPairs)
  showAdjustDialog.value = false
  adjustingMatch.value = null
}

// 弹窗内补录的支付记录：落进支付总表与未匹配列表
function handleCreatePayment(payment: PaymentRecord) {
  paymentStore.addManualPayment(payment)
  matchStore.registerManualPayment(payment)
  toast(`已补录「${payment.merchant_name}」¥${payment.amount.toFixed(2)} 并选中`, 'success')
}

// 已被其他发票匹配占用的支付：弹窗中显示「已匹配」标志，仍可选择
const otherUsedPayments = computed<PaymentRecord[]>(() => {
  const currentId = adjustingInvoice.value?.id
  return matchStore.matches
    .filter(m => m.invoice_id !== currentId)
    .flatMap(m => m.payments)
})

const usedOwners = computed<Record<string, string>>(() => {
  const map: Record<string, string> = {}
  const currentId = adjustingInvoice.value?.id
  for (const m of matchStore.matches) {
    if (m.invoice_id === currentId) continue
    const label = m.invoice.invoice_number || m.invoice.seller_name || '无编号发票'
    for (const p of m.payments) map[p.id] = label
  }
  return map
})

function handleUpdateCategory(invoiceId: string, category: InvoiceCategory) {
  invoiceStore.updateCategory(invoiceId, category)
  matchStore.updateInvoiceCategory(invoiceId, category)
}

// ── 支付详情 ──
const showUnmatchedPayments = ref(false)
const showPaymentDetail = ref(false)
const viewingPayments = ref<PaymentRecord[]>([])
const viewingPaymentIndex = ref(0)

function handleViewSinglePayment(payment: PaymentRecord) {
  viewingPayments.value = [payment]
  viewingPaymentIndex.value = 0
  showPaymentDetail.value = true
}

// ── 前往行程档案（带未处理项时先确认） ──
// 待处理只看未匹配发票：支付记录多于发票是常态，不构成缺项
const hasPending = computed(() => matchStore.unmatchedInvoices.length > 0)
const pendingSection = ref<HTMLElement | null>(null)
const showTripsConfirm = ref(false)

function goTrips() {
  void router.push('/')
}

function confirmGoTrips() {
  showTripsConfirm.value = false
  // 已在收集箱确认过，档案架不再重复弹同一个提示
  matchStore.acknowledgeExportGaps()
  goTrips()
}

function cancelGoTrips() {
  showTripsConfirm.value = false
  pendingSection.value?.scrollIntoView({ behavior: 'smooth', block: 'start' })
}
</script>

<style scoped>
.card-flow-enter-active {
  transition: all 0.4s cubic-bezier(0.22, 1, 0.36, 1);
}
.card-flow-leave-active {
  transition: all 0.2s ease;
  position: absolute;
  width: calc(100% - 2.5rem);
}
.card-flow-enter-from {
  opacity: 0;
  transform: translateY(18px) scale(0.97);
}
.card-flow-leave-to {
  opacity: 0;
  transform: scale(0.95);
}
.card-flow-move {
  transition: transform 0.35s ease;
}
</style>
