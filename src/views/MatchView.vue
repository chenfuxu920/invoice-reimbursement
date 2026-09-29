<template>
  <div class="max-w-4xl mx-auto px-5 py-6 pb-8">
    <LoadingOverlay :visible="matchStore.loading" :message="matchProgressText" :progress="matchProgressPercent" />

    <!-- 状态横幅 + 大按钮 -->
    <section class="relative overflow-hidden rounded-3xl bg-gradient-to-br from-primary-600 via-accent-500 to-flare-500 shadow-float p-7 md:p-8 animate-fade-in-up">
      <!-- 装饰 -->
      <div class="absolute -top-16 -right-10 w-56 h-56 rounded-full bg-white/10 blur-2xl pointer-events-none" />
      <div class="absolute -bottom-20 -left-10 w-64 h-64 rounded-full bg-white/5 blur-2xl pointer-events-none" />
      <div v-if="matchStore.loading" class="scan-sweep" />

      <div class="relative flex flex-wrap items-center justify-between gap-6">
        <div class="min-w-0">
          <div class="flex items-center gap-2 mb-2">
            <span class="w-9 h-9 rounded-xl bg-white/20 backdrop-blur flex items-center justify-center text-white">
              <ScanSearch :size="18" />
            </span>
            <h2 class="font-display text-xl md:text-2xl font-extrabold text-white">核对匹配</h2>
          </div>
          <div class="flex items-center gap-6 text-white/90 mt-2">
            <span class="text-sm md:text-base">已匹配 <b class="text-2xl md:text-3xl font-extrabold tabular-nums">{{ matchCount }}</b></span>
            <span class="w-px h-8 bg-white/25" />
            <span class="text-sm md:text-base">未匹配 <b class="text-2xl md:text-3xl font-extrabold tabular-nums">{{ pendingCount }}</b></span>
            <span v-if="!canMatch" class="text-xs text-white/70">（需先收集发票与账单）</span>
          </div>
        </div>
        <div class="flex flex-wrap items-center justify-end gap-3">
          <button
            class="inline-flex items-center gap-2.5 rounded-2xl bg-white text-primary-700 font-bold px-7 py-3.5 text-base shadow-card-lg transition-all duration-300 hover:scale-[1.03] hover:shadow-[0_16px_40px_-10px_rgb(0_0_0_/_0.4)] active:scale-95 disabled:opacity-50 disabled:cursor-not-allowed disabled:hover:scale-100"
            :disabled="!canMatch || matchStore.loading" @click="runAutoMatch">
            <Loader2 v-if="matchStore.loading" :size="20" class="animate-spin" />
            <Sparkles v-else :size="20" />
            {{ matchProgress ? `正在匹配 ${matchProgress.index + 1}/${matchProgress.total}` : (matchStore.loading ? '正在扫描匹配...' : (hasMatched ? '重新自动匹配' : '开始自动匹配')) }}
          </button>
        </div>
      </div>
    </section>

    <!-- 类别筛选 -->
    <section v-if="pageInvoices.length" class="mt-5 animate-fade-in-up">
      <div class="card px-4 py-3 flex flex-wrap items-center gap-x-3 gap-y-2">
        <span class="flex items-center gap-1.5 text-xs font-medium text-slate-400 shrink-0">
          <ListFilter :size="14" />
          按类别筛选
        </span>
        <CategoryFilterChips v-model="activeCategory" :counts="categoryCounts" :total="pageInvoices.length" />
      </div>
    </section>

    <!-- 水单自动绑定：住宿发票超过 1 晚需补水单，放在待处理队列正上方，
         处理发票时顺手就能把水单归位，不必等到导出前才发现缺件 -->
    <section v-if="hasHotelInvoices" class="mt-5">
      <WaterBillAutoBindPanel :invoices="pageInvoices" @apply="handleWaterBillApply" />
    </section>

    <!-- 未匹配发票：置顶为待处理队列，先处理完再导出 -->
    <section v-if="matchStore.unmatchedInvoices.length" ref="pendingSection" class="mt-5">
      <!-- 类别筛选后本类别已无待处理项：降级为一行中性说明，不占用警示位 -->
      <p v-if="queueQuiet" class="card px-4 py-3 text-xs text-slate-500 animate-fade-in-up">
        「{{ activeCategoryLabel }}」类别下没有未匹配发票
      </p>
      <div v-else class="rounded-3xl border border-amber-200 bg-amber-50/60 p-3 md:p-4 animate-fade-in-up">
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 mb-3 px-1">
          <div class="flex items-center gap-2.5 min-w-0">
            <span class="w-8 h-8 rounded-xl bg-amber-100 text-amber-700 flex items-center justify-center shrink-0">
              <AlertTriangle :size="16" />
            </span>
            <h3 class="font-display text-base font-bold text-amber-900 truncate">
              未匹配发票（{{ countLabel(filteredUnmatchedInvoices.length, matchStore.unmatchedInvoices.length) }}）
            </h3>
          </div>
          <p class="text-xs text-amber-800">处理完再导出，避免报销材料缺项</p>
        </div>

        <div class="space-y-2">
          <div v-for="(inv, i) in filteredUnmatchedInvoices" :key="inv.id"
               class="card card-hover group flex flex-wrap items-center justify-between gap-3 px-4 py-3 cursor-pointer animate-fade-in-up"
               :style="{ animationDelay: `${i * 60}ms` }"
               @click="handleViewInvoice(inv)">
            <div class="flex items-center gap-3 min-w-0">
              <span class="w-9 h-9 rounded-xl flex items-center justify-center shrink-0"
                    :class="getCategoryIconWrap(inv.category)">
                <AppIcon :name="getCategoryIcon(inv.category)" :size="16" />
              </span>
              <div class="min-w-0">
                <p class="font-medium text-slate-800 truncate">{{ inv.invoice_number || '无编号' }}</p>
                <p class="text-xs text-slate-400 truncate">{{ inv.seller_name || '未知销售方' }}</p>
              </div>
            </div>
            <div class="flex items-center gap-3 shrink-0">
              <span class="font-bold text-slate-800 tabular-nums">¥{{ inv.amount.toFixed(2) }}</span>
              <select :value="inv.category" @change="handleUpdateCategory(inv.id, ($event.target as HTMLSelectElement).value as InvoiceCategory)" @click.stop
                      class="input-sm !w-auto !py-1 text-xs cursor-pointer"
                      :class="getCategoryBadgeClass(inv.category)">
                <option v-for="(label, key) in CATEGORY_LABELS" :key="key" :value="key">{{ label }}</option>
              </select>
              <WaterBillManager compact :invoice="inv" @save="(bills) => handleWaterBillSave({ ...inv, water_bills: bills })" />
              <AppButton variant="primary" size="sm" @click.stop="startManualMatch(inv)">
                <Wand2 :size="13" /> 手动匹配
              </AppButton>
              <span class="text-xs text-primary-600">详情</span>
              <button @click.stop="requestDeleteInvoice(inv.id)"
                      class="w-7 h-7 rounded-lg flex items-center justify-center text-slate-300 hover:text-rose-500 hover:bg-rose-50 transition-all opacity-0 group-hover:opacity-100 focus:opacity-100"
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

    <!-- 已匹配 -->
    <section v-if="matchStore.matches.length" class="mt-10">
      <div class="flex items-center justify-between mb-3 animate-fade-in-up">
        <h3 class="font-display text-base font-bold text-slate-800 flex items-center gap-2">
          <CheckCircle2 :size="17" class="text-emerald-500" />
          已匹配（{{ countLabel(filteredMatches.length, matchStore.matches.length) }}）
        </h3>
        <span class="text-xs text-slate-400">点击卡片可调整 / 查看详情</span>
      </div>
      <div v-if="filteredMatches.length" class="grid gap-3">
        <MatchCard
          v-for="(m, i) in filteredMatches"
          :key="m.invoice_id"
          :match="m"
          :style="{ animationDelay: `${i * 70}ms` }"
          class="animate-fade-in-up"
          @adjust="handleAdjust"
          @view-invoice="handleViewInvoice"
          @view-payment="handleViewPayment"
          @update-category="handleUpdateCategory"
          @remove-payment="handleRemovePayment"
          @delete-invoice="requestDeleteInvoice"
          @water-bill-save="(bills) => handleWaterBillSave({ ...m.invoice, water_bills: bills })"
        />
      </div>
      <p v-else class="card px-4 py-3 text-xs text-slate-400">「{{ activeCategoryLabel }}」类别下暂无已匹配项</p>
    </section>

    <!-- 未匹配支付 -->
    <section v-if="matchStore.unmatchedPayments.length" class="mt-8">
      <button @click="showUnmatchedPayments = !showUnmatchedPayments" class="cursor-pointer select-none text-left w-full animate-fade-in-up"
              :aria-expanded="showUnmatchedPayments">
        <div class="flex items-center gap-2">
          <ChevronRight :size="15" class="text-slate-400 transition-transform duration-200" :class="{ 'rotate-90': showUnmatchedPayments }" />
          <h3 class="font-display text-base font-bold text-slate-700">未匹配支付（{{ matchStore.unmatchedPayments.length }}）</h3>
          <span class="hidden sm:inline text-xs text-slate-400">支付记录常多于发票，属正常情况</span>
          <span class="text-xs text-slate-400">点击查看详情</span>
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
              <span class="text-xs text-slate-400">{{ p.transaction_time }} · {{ getPaymentSourceLabel(p.source) }}</span>
            </div>
          </div>
          <span class="text-sm font-semibold text-slate-800 tabular-nums shrink-0">¥{{ p.amount.toFixed(2) }}</span>
        </div>
      </div>
    </section>

    <!-- 空状态 -->
    <AppEmpty v-if="!matchStore.matches.length && !matchStore.unmatchedInvoices.length && !matchStore.unmatchedPayments.length"
              icon="link" message="请先在收集票据页添加发票和账单，然后点击自动匹配" class="mt-4 animate-fade-in-up">
      <AppButton variant="primary" @click="$router.push('/import')">去收集票据</AppButton>
    </AppEmpty>

    <!-- 底部 sticky：去打包导出（仍有未处理项时先确认，避免漏项被顺手跳过） -->
    <div v-if="matchStore.matches.length" class="sticky bottom-4 mt-10 z-30">
      <div class="rounded-2xl shadow-card-lg bg-white/90 border px-5 py-4 flex items-center justify-between gap-4 transition-colors duration-300"
           :class="hasPending ? 'border-amber-300' : 'border-white/60'">
        <div class="flex items-center gap-5 text-sm min-w-0">
          <span class="hidden sm:inline text-slate-600"><b class="text-lg text-primary-700 tabular-nums">{{ matchStore.matches.length }}</b> 个已匹配</span>
          <span v-if="hasPending" class="inline-flex items-center gap-1.5 font-semibold text-amber-700">
            <AlertTriangle :size="15" class="shrink-0" /><b class="text-lg tabular-nums">{{ pendingCount }}</b> 张发票未匹配
          </span>
          <span v-else class="hidden sm:inline text-emerald-600"><CheckCircle2 :size="15" class="inline-block -mt-0.5 mr-1" />全部处理完毕</span>
        </div>
        <button v-if="hasPending" class="btn-caution px-6 py-2.5 text-sm shrink-0" @click="showExportConfirm = true">
          <AlertTriangle :size="16" />
          仍要导出
          <ArrowRight :size="16" />
        </button>
        <button v-else class="btn-primary-glow px-6 py-2.5 text-sm shrink-0" @click="goExport">
          去打包导出
          <ArrowRight :size="16" />
        </button>
      </div>
    </div>

    <!-- 带未处理发票进入导出前的确认（匹配页拦截，避免直接跳到下一步） -->
    <ConfirmDialog
      :visible="showExportConfirm"
      :title="`还有 ${pendingCount} 张发票未匹配`"
      :message="pendingExportMessage"
      confirm-text="仍要导出"
      cancel-text="返回处理"
      @confirm="confirmExport"
      @cancel="cancelExport"
    />

    <!-- 删除未匹配发票确认（已匹配发票的删除确认在 MatchCard 内部） -->
    <ConfirmDialog
      :visible="deleteTarget !== null"
      title="删除发票"
      :message="deleteMessage"
      confirm-text="删除"
      @confirm="confirmDeleteInvoice"
      @cancel="deleteTarget = null"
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

    <!-- 发票详情弹窗 -->
    <InvoiceDetailModal
      :visible="showInvoiceDetail"
      :invoice="viewingInvoice"
      @close="showInvoiceDetail = false"
      @save="handleDetailSave"
      @water-bill-save="handleWaterBillSave"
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
import { ref, computed, onMounted, onUnmounted } from 'vue'
import { useRouter } from 'vue-router'
import {
  ScanSearch, Sparkles, CheckCircle2, AlertTriangle, ArrowRight, ChevronRight, Wand2, Loader2, ListFilter, X,
} from 'lucide-vue-next'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import { useCountUp } from '../composables/useCountUp'
import LoadingOverlay from '../components/LoadingOverlay.vue'
import MatchCard from '../components/MatchCard.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppIcon from '../components/ui/AppIcon.vue'
import AppEmpty from '../components/ui/AppEmpty.vue'
import CategoryFilterChips from '../components/ui/CategoryFilterChips.vue'
import ConfirmDialog from '../components/ui/ConfirmDialog.vue'
import { toast } from '../composables/toast'
import { listen } from '@tauri-apps/api/event'
import MatchAdjustDialog from '../components/MatchAdjustDialog.vue'
import InvoiceDetailModal from '../components/InvoiceDetailModal.vue'
import PaymentDetailModal from '../components/PaymentDetailModal.vue'
import WaterBillManager from '../components/WaterBillManager.vue'
import WaterBillAutoBindPanel from '../components/WaterBillAutoBindPanel.vue'
import type { Invoice, MatchResult, PaymentRecord, InvoiceCategory, ItineraryPaymentPair } from '../types'
import { CATEGORY_LABELS } from '../types/invoice'
import { getCategoryBadgeClass, getCategoryIcon, getCategoryLabel } from '../utils/category'
import { getPaymentSourceLabel, getPaymentSourceTileClass } from '../utils/payment'

const invoiceStore = useInvoiceStore()
const paymentStore = usePaymentStore()
const matchStore = useMatchStore()
const router = useRouter()

// 发票类别筛选：同时作用于已匹配与未匹配发票两个列表
const activeCategory = ref<InvoiceCategory | null>(null)
const pageInvoices = computed<Invoice[]>(() => [
  ...matchStore.matches.map(m => m.invoice),
  ...matchStore.unmatchedInvoices,
])
const categoryCounts = computed(() => {
  const counts: Partial<Record<InvoiceCategory, number>> = {}
  for (const inv of pageInvoices.value) counts[inv.category] = (counts[inv.category] || 0) + 1
  return counts
})
const activeCategoryLabel = computed(() => (activeCategory.value ? getCategoryLabel(activeCategory.value) : ''))
// 没有住宿发票就没有可绑定的目标，面板整块隐藏而不是摆一个空按钮
const hasHotelInvoices = computed(() => pageInvoices.value.some(i => i.category === 'Hotel'))
const filteredMatches = computed(() =>
  activeCategory.value ? matchStore.matches.filter(m => m.invoice.category === activeCategory.value) : matchStore.matches
)
const filteredUnmatchedInvoices = computed(() =>
  activeCategory.value ? matchStore.unmatchedInvoices.filter(i => i.category === activeCategory.value) : matchStore.unmatchedInvoices
)
// 类别筛选后当前视图没有未匹配项：警示色的待处理容器降级为中性，避免「假警报」
const queueQuiet = computed(() => !!activeCategory.value && filteredUnmatchedInvoices.value.length === 0)
function countLabel(filtered: number, total: number): string {
  return activeCategory.value ? `${filtered}/${total}` : String(total)
}

// 待处理只看未匹配发票：支付记录多于发票是常态（退款、合并支付、账单里本来就有其它消费），
// 未匹配的支付不构成缺项，因此不进入警示与导出拦截
const hasPending = computed(() => matchStore.unmatchedInvoices.length > 0)
const pendingSection = ref<HTMLElement | null>(null)
const showExportConfirm = ref(false)
const pendingExportMessage = computed(
  () => `${matchStore.unmatchedInvoices.length} 张发票未匹配到支付记录。导出的报销材料可能缺项，建议先回上方处理。`
)

function goExport() {
  void router.push('/export')
}

// 删除发票：匹配页与收集页都能删，两边都要清（收集页是发票的来源列表，
// 只清匹配页会留下一张"幽灵发票"——删不掉、也再匹配不上）
const deleteTarget = ref<Invoice | null>(null)
const deleteMessage = computed(() => {
  if (!deleteTarget.value) return ''
  const inv = deleteTarget.value
  const name = inv.seller_name || inv.invoice_number || '未命名'
  const payments = matchStore.matches.find(m => m.invoice_id === inv.id)?.payments.length ?? 0
  const tail = payments > 0 ? `其匹配的 ${payments} 笔支付将回到未匹配列表。` : ''
  return `确定删除发票「${name}」？${tail}此操作不可撤销。`
})

function requestDeleteInvoice(invoiceId: string) {
  const inv = matchStore.matches.find(m => m.invoice_id === invoiceId)?.invoice
    ?? matchStore.unmatchedInvoices.find(i => i.id === invoiceId)
    ?? null
  deleteTarget.value = inv
}

function confirmDeleteInvoice() {
  if (deleteTarget.value) {
    matchStore.deleteInvoice(deleteTarget.value.id)
    invoiceStore.removeInvoice(deleteTarget.value.id)
    toast('已删除发票，其支付记录已回到未匹配列表', 'info')
  }
  deleteTarget.value = null
}
function confirmExport() {
  showExportConfirm.value = false
  // 已在匹配页确认过，导出页不再重复弹同一个提示
  matchStore.acknowledgeExportGaps()
  goExport()
}
function cancelExport() {
  showExportConfirm.value = false
  pendingSection.value?.scrollIntoView({ behavior: 'smooth', block: 'start' })
}

const showUnmatchedPayments = ref(false)
const showAdjustDialog = ref(false)
const adjustingInvoice = ref<Invoice | null>(null)
const adjustingMatch = ref<MatchResult | null>(null)

const showInvoiceDetail = ref(false)
const viewingInvoice = ref<Invoice | null>(null)
const showPaymentDetail = ref(false)
const viewingPayments = ref<PaymentRecord[]>([])
const viewingPaymentIndex = ref(0)

const canMatch = computed(() => invoiceStore.invoices.length > 0 && paymentStore.payments.length > 0)
const hasMatched = computed(() => matchStore.matches.length > 0)

const matchProgress = ref<{ index: number; total: number } | null>(null)
const matchProgressPercent = computed(() =>
  matchProgress.value ? Math.round((matchProgress.value.index + 1) / matchProgress.value.total * 100) : undefined
)
const matchProgressText = computed(() =>
  matchProgress.value ? `正在匹配发票与账单 ${matchProgress.value.index + 1}/${matchProgress.value.total}...` : '正在匹配发票与账单...'
)

let unlistenMatch: (() => void) | undefined
onMounted(async () => {
  unlistenMatch = await listen<{ index: number; total: number }>('match-progress', (e) => {
    matchProgress.value = e.payload
  })
})
onUnmounted(() => {
  unlistenMatch?.()
})

const matchCount = useCountUp(() => matchStore.matches.length)
const pendingCount = useCountUp(() => matchStore.unmatchedInvoices.length)

const ICON_WRAPS: Record<InvoiceCategory, string> = {
  Train: 'bg-emerald-100 text-emerald-600',
  Flight: 'bg-primary-100 text-primary-600',
  Insurance: 'bg-cyan-100 text-cyan-600',
  TicketChange: 'bg-amber-100 text-amber-600',
  CityTransport: 'bg-violet-100 text-violet-600',
  Hotel: 'bg-yellow-100 text-yellow-600',
  Meal: 'bg-rose-100 text-rose-600',
  Toll: 'bg-indigo-100 text-indigo-600',
  Other: 'bg-slate-100 text-slate-600',
}
function getCategoryIconWrap(category: InvoiceCategory) {
  return ICON_WRAPS[category] || ICON_WRAPS.Other
}

async function runAutoMatch() {
  matchProgress.value = null
  try {
    await matchStore.autoMatch(invoiceStore.invoices, paymentStore.payments)
  } catch (e) {
    toast('自动匹配失败: ' + e, 'error')
  } finally {
    // 匹配结束（成功或失败）都必须清掉进度，否则按钮会一直卡在“正在匹配 x/y”
    matchProgress.value = null
  }
}

function handleAdjust(match: MatchResult) {
  adjustingMatch.value = match
  adjustingInvoice.value = match.invoice
  showAdjustDialog.value = true
}

function handleAdjustClose() {
  showAdjustDialog.value = false
  adjustingMatch.value = null
}

function startManualMatch(invoice: Invoice) {
  adjustingMatch.value = null
  adjustingInvoice.value = invoice
  showAdjustDialog.value = true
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

// 弹窗内补录的支付记录：落进支付总表与未匹配列表，
// 这样"重新自动匹配"后它仍在，重新打开弹窗也还能被选中
function handleCreatePayment(payment: PaymentRecord) {
  paymentStore.addManualPayment(payment)
  matchStore.registerManualPayment(payment)
  toast(`已补录「${payment.merchant_name}」¥${payment.amount.toFixed(2)} 并选中`, 'success')
}

// 已被其他发票匹配占用的支付：弹窗中显示「已匹配」标志，仍可选择，
// 确认后由 store 从原发票的匹配中移除（原发票无支付则整张回到未匹配）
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

function handleRemovePayment(invoiceId: string, paymentId: string) {
  matchStore.removePayment(invoiceId, paymentId)
}

function handleViewInvoice(invoice: Invoice) {
  viewingInvoice.value = invoice
  showInvoiceDetail.value = true
}

async function handleDetailSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
  showInvoiceDetail.value = false
  // 自动重新匹配
  await matchStore.autoMatch(invoiceStore.invoices, paymentStore.payments)
}

/// 水单增删：不改变匹配关系，故不重新 autoMatch，但要同步 MatchResult 里那份发票，
/// 否则导出对照单时拿到的还是没有水单的旧对象
function handleWaterBillSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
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

function handleViewPayment(match: MatchResult, payment?: PaymentRecord) {
  if (match.payments.length > 0) {
    viewingPayments.value = match.payments
    viewingPaymentIndex.value = payment
      ? Math.max(0, match.payments.findIndex(p => p.id === payment.id))
      : 0
    showPaymentDetail.value = true
  }
}

function handleViewSinglePayment(payment: PaymentRecord) {
  viewingPayments.value = [payment]
  viewingPaymentIndex.value = 0
  showPaymentDetail.value = true
}
</script>
