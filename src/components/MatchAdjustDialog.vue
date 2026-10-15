<template>
  <!-- 点击遮罩不关闭弹窗：避免误触丢失用户已调整的匹配状态 -->
  <div v-if="visible" class="fixed inset-0 bg-slate-900/40 flex items-end sm:items-center justify-center z-50 sm:p-4">
    <div class="bg-[#fffdf7] rounded-t-2xl sm:rounded-[10px] border border-slate-200 shadow-card-lg animate-sheet-up sm:animate-scale-in w-full sm:w-[560px] max-h-[88vh] flex flex-col">
      <div class="sm:hidden flex justify-center pt-2.5 shrink-0"><span class="w-10 h-1 rounded-full bg-slate-300" /></div>
      <!-- 标题 -->
      <div class="flex items-center justify-between px-5 py-4 border-b border-dashed border-slate-200 shrink-0">
        <h2 class="text-base font-semibold text-slate-800">{{ hasItineraries ? '行程级配对' : '调整匹配' }}</h2>
        <button class="text-slate-400 hover:text-slate-600" aria-label="关闭" @click="$emit('close')">
          <AppIcon name="x" :size="16" />
        </button>
      </div>
      <!-- 内容区（可滚动） -->
      <div class="flex-1 overflow-auto px-5 py-4">
        <p class="text-sm text-slate-500 mb-3">
          {{ hasItineraries ? '为每条行程选择对应的支付记录：' : '为发票选择对应的支付记录：' }}
        </p>
        <div class="bg-primary-50 rounded p-3 mb-3">
          <p class="font-medium">{{ invoice?.invoice_number || '无编号' }}</p>
          <p class="text-sm">¥{{ invoice?.amount.toFixed(2) }} - {{ invoice?.seller_name }}</p>
        </div>

        <!-- 搜索（整行） -->
        <div class="mb-2">
          <input v-model="searchText" type="text" placeholder="搜索商户名、交易号..."
                 class="w-full input" />
        </div>
        <!-- 就地补录：搜不到、或这笔支出账单里根本没有时，在此补一条后直接进入匹配，
             不必退回收集页重新走一遍流程。虚线样式刻意区别于上方筛选控件，避免被当成过滤器 -->
        <button ref="createBtnRef" type="button" @click="openCreatePayment"
                class="w-full mb-2 flex items-center gap-1.5 rounded-xl border border-dashed border-slate-300
                       px-3 py-2 text-xs text-slate-500 transition-all duration-200
                       hover:border-primary-400 hover:bg-primary-50 hover:text-primary-700
                       focus-visible:outline-none focus-visible:border-primary-400 focus-visible:ring-4 focus-visible:ring-primary-500/15">
          <AppIcon name="plus" :size="14" class="shrink-0" />
          <span class="shrink-0 font-medium text-slate-700">补录支付</span>
          <span class="truncate">{{ createHint }}</span>
        </button>
        <!-- 来源 + 排序 -->
        <div class="flex gap-2 mb-2">
          <select v-model="sourceFilter"
                  class="flex-1 min-w-0 input">
            <option value="all">全部来源</option>
            <option value="Wechat">微信</option>
            <option value="Alipay">支付宝</option>
            <option value="Manual">手动补录</option>
          </select>
          <select v-model="sortKey"
                  class="flex-1 min-w-0 input">
            <option value="diff-asc">金额差异最小</option>
            <option value="time-diff-asc">时间差异最小</option>
            <option value="time-desc">时间↓</option>
            <option value="time-asc">时间↑</option>
            <option value="amount-desc">金额↓</option>
            <option value="amount-asc">金额↑</option>
          </select>
        </div>

        <!-- 时间范围 + 时间接近 -->
        <div class="flex items-center gap-2 mb-2 text-sm">
          <span class="text-slate-500 shrink-0 w-10">时间</span>
          <input v-model="timeStart" type="date"
                 class="flex-1 min-w-0 input" />
          <span class="text-slate-400">~</span>
          <input v-model="timeEnd" type="date"
                 class="flex-1 min-w-0 input" />
          <label class="flex items-center gap-1 shrink-0 text-xs text-slate-600 cursor-pointer select-none"
                 :class="{ 'text-primary-600 font-medium': onlyCloseTime }">
            <input type="checkbox" v-model="onlyCloseTime" class="cursor-pointer" />
            时间接近
          </label>
        </div>

        <!-- 金额范围 + 金额接近 -->
        <div class="flex items-center gap-2 mb-2 text-sm">
          <span class="text-slate-500 shrink-0 w-10">金额</span>
          <input v-model="amountMin" type="number" min="0" placeholder="最小"
                 class="flex-1 min-w-0 input" />
          <span class="text-slate-400">~</span>
          <input v-model="amountMax" type="number" min="0" placeholder="最大"
                 class="flex-1 min-w-0 input" />
          <label class="flex items-center gap-1 shrink-0 text-xs text-slate-600 cursor-pointer select-none"
                 :class="{ 'text-primary-600 font-medium': onlyCloseAmount }">
            <input type="checkbox" v-model="onlyCloseAmount" class="cursor-pointer" />
            金额接近
          </label>
        </div>

        <!-- 交易类型 + 支付方式 + 退款/优惠 -->
        <div class="flex gap-2 mb-2">
          <select v-model="categoryFilter"
                  class="flex-1 min-w-0 input">
            <option value="all">全部类型</option>
            <option v-for="c in availableCategories" :key="c" :value="c">{{ c }}</option>
          </select>
          <select v-model="paymentMethodFilter"
                  class="flex-1 min-w-0 input">
            <option value="all">全部方式</option>
            <option v-for="m in availablePaymentMethods" :key="m" :value="m">{{ m }}</option>
          </select>
          <select v-model="refundFilter"
                  class="flex-1 min-w-0 input">
            <option value="all">退款/优惠</option>
            <option value="refund">有退款</option>
            <option value="discount">有优惠</option>
            <option value="none">无退款优惠</option>
          </select>
        </div>

        <!-- 清除所有过滤 + 计数 -->
        <div class="mb-2 flex items-center justify-between">
          <button v-if="hasActiveFilter" @click="clearFilters" class="text-xs text-primary-500 hover:text-primary-700">清除所有过滤</button>
          <span v-else></span>
          <span class="text-xs text-slate-400">
            {{ hasItineraries
              ? `已配对 ${pairedCount}/${invoice?.itineraries.length} 条行程`
              : `共 ${filteredPayments.length} 条 · 已选 ${selectedIds.size} 条` }}
          </span>
        </div>

        <!-- 抢占提示：选中已被其他发票占用的支付时 -->
        <p v-if="selectedUsedCount > 0"
           class="mb-2 text-xs text-amber-700 bg-amber-50 border border-amber-200/70 rounded-lg px-2.5 py-1.5 leading-relaxed">
          已选 {{ selectedUsedCount }} 条已被其他发票匹配的支付，确认后将自动从原发票的匹配中移除
        </p>

        <!-- 行程级配对区（有行程单时） -->
        <div v-if="hasItineraries" class="space-y-2">
          <div v-for="(itin, idx) in invoice?.itineraries" :key="idx"
               class="p-2 rounded border"
               :class="itineraryPairs[idx] ? 'border-primary-300 bg-primary-50/40' : 'border-gray-200'">
            <div class="flex items-center justify-between gap-2">
              <div class="flex-1 min-w-0 text-sm">
                <p class="font-medium truncate">
                  <span class="text-slate-400 mr-1">#{{ idx + 1 }}</span>
                  {{ itin.provider || '未知' }} · {{ itin.pickup }} → {{ itin.dropoff }}
                </p>
                <p class="text-xs text-slate-400 mt-0.5">
                  {{ itin.date_time }} · 行程 ¥{{ itin.amount.toFixed(2) }}
                </p>
              </div>
              <select :value="itineraryPairs[idx] || ''"
                      @change="setItineraryPair(idx, ($event.target as HTMLSelectElement).value)"
                      class="shrink-0 max-w-[200px] input">
                <option value="">未选择</option>
                <option v-for="p in candidatesForItinerary(idx)" :key="p.id" :value="p.id">
                  {{ isUsedByOther(p) ? '【已匹配】' : '' }}¥{{ p.amount.toFixed(2) }} · {{ p.merchant_name }} · {{ formatTime(p.transaction_time) }}
                </option>
              </select>
            </div>
            <!-- 选中后的差异展示 -->
            <div v-if="getSelectedPayment(idx)" class="text-xs mt-1 flex items-center gap-3 flex-wrap">
              <span class="text-slate-500 break-all">{{ getSelectedPayment(idx)!.merchant_name }}</span>
              <span class="text-gray-300">|</span>
              <span :class="amountDiffClass(itineraryAmountDiff(idx))">
                金额差异 ¥{{ itineraryAmountDiff(idx).toFixed(2) }}
              </span>
              <span class="text-gray-300">|</span>
              <span :class="itineraryTimeDiffHours(idx) <= 12 ? 'text-green-500' : 'text-orange-500'">
                时间差异 {{ itineraryTimeDiffLabel(idx) }}
              </span>
            </div>
          </div>
          <div v-if="filteredPayments.length === 0" class="text-center py-4 text-sm text-slate-400">
            无可用支付记录，可在上方「补录支付」
          </div>
        </div>

        <!-- 普通勾选列表（无行程单时） -->
        <div v-else class="space-y-2">
          <label v-for="p in filteredPayments" :key="p.id"
                 class="flex items-center gap-2 p-2 rounded border cursor-pointer hover:bg-slate-50"
                 :class="selectedIds.has(p.id) ? 'border-primary-500 bg-primary-50' : 'border-gray-200'">
            <input type="checkbox" :checked="selectedIds.has(p.id)" @change="togglePayment(p.id)" />
            <div class="flex-1 min-w-0">
              <div class="flex items-center gap-1.5">
                <p class="text-sm font-medium truncate min-w-0">{{ p.merchant_name }}</p>
                <span class="shrink-0 text-xs chip border !py-0 !px-1.5"
                      :class="getPaymentSourceBadgeClass(p.source)">
                  {{ getPaymentSourceLabel(p.source) }}
                </span>
                <span v-if="p.category" class="min-w-0 truncate max-w-[60%] text-xs text-slate-400">{{ p.category }}</span>
              </div>
              <div class="flex items-center gap-2 text-xs mt-0.5 flex-wrap">
                <span class="text-slate-700 font-medium">¥{{ p.amount.toFixed(2) }}</span>
                <template v-if="p.refund_amount > 0 || p.discount > 0">
                  <span class="text-gray-300">|</span>
                  <span v-if="p.refund_amount > 0" class="text-red-400">退款 ¥{{ p.refund_amount.toFixed(2) }}</span>
                  <span v-if="p.refund_amount > 0 && p.discount > 0" class="text-gray-300"> </span>
                  <span v-if="p.discount > 0" class="text-green-400">优惠 ¥{{ p.discount.toFixed(2) }}</span>
                </template>
                <span class="text-gray-300">|</span>
                <span class="text-slate-400">{{ formatTime(p.transaction_time) }}</span>
                <span v-if="invoice" class="text-gray-300">|</span>
                <span v-if="invoice" :class="amountDiffClass(amountDiff(p))" :title="'与发票金额的差异'">
                  差异 ¥{{ amountDiff(p).toFixed(2) }}
                </span>
              </div>
            </div>
            <span v-if="isUsedByOther(p)"
                  class="shrink-0 text-xs px-1.5 py-0.5 rounded bg-amber-100 text-amber-700"
                  :title="`已被发票「${props.usedOwners?.[p.id] || ''}」匹配，选择后将从原发票移除`">
              已匹配
            </span>
            <span v-else-if="currentPaymentIds.has(p.id)" class="shrink-0 text-xs text-primary-500">当前匹配</span>
          </label>
          <div v-if="filteredPayments.length === 0" class="text-center py-4 text-sm text-slate-400">
            无匹配结果，可清除过滤或在上方「补录支付」
          </div>
        </div>
      </div>
      <!-- 按钮区（固定底部，始终可见） -->
      <div class="px-5 py-3 border-t border-slate-100 flex justify-end gap-2 shrink-0">
        <AppButton @click="$emit('close')">取消</AppButton>
        <AppButton variant="primary" :disabled="!canConfirm" @click="confirmMatch">确认匹配</AppButton>
      </div>
    </div>

    <!-- 补录表单（嵌套）：保存后新记录立即进入候选并被选中，无需退回收集页 -->
    <BlankPaymentEntryModal
      :visible="showCreatePayment"
      nested
      title="补录支付记录"
      :context="createContext"
      :defaults="createDefaults"
      @close="showCreatePayment = false"
      @save="handleCreatedPayment"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick, onUnmounted } from 'vue'
import type { Invoice, PaymentRecord, PaymentDraft, PaymentSource, ItineraryPaymentPair } from '../types'
import AppButton from './ui/AppButton.vue'
import AppIcon from './ui/AppIcon.vue'
import BlankPaymentEntryModal from './BlankPaymentEntryModal.vue'
import { amountDiffClass } from '../utils/amountDiff'
import { getPaymentSourceBadgeClass, getPaymentSourceLabel } from '../utils/payment'

type SortKey = 'time-desc' | 'time-asc' | 'amount-desc' | 'amount-asc' | 'diff-asc' | 'time-diff-asc'
type RefundFilter = 'all' | 'refund' | 'discount' | 'none'

const props = defineProps<{
  visible: boolean
  invoice: Invoice | null
  currentPayments: PaymentRecord[]
  currentPairs: ItineraryPaymentPair[]
  availablePayments: PaymentRecord[]
  /// 已被其他发票匹配占用的支付（可选，选中后将从原发票匹配中移除）
  usedPayments?: PaymentRecord[]
  /// paymentId → 占用它的发票标识（用于标志提示）
  usedOwners?: Record<string, string>
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'confirm', invoice: Invoice, paymentIds: string[], itineraryPaymentPairs: ItineraryPaymentPair[]): void
  /// 弹窗内补录的支付记录，交给外层落库（支付记录是账单事实，不能只活在弹窗里）
  (e: 'create-payment', payment: PaymentRecord): void
}>()

const selectedIds = ref<Set<string>>(new Set())
// 行程级配对：itinerary_index → payment_id
const itineraryPairs = ref<Record<number, string>>({})
const searchText = ref('')
const sourceFilter = ref<'all' | PaymentSource>('all')
const timeStart = ref('')
const timeEnd = ref('')
const sortKey = ref<SortKey>('diff-asc')
const amountMin = ref('')
const amountMax = ref('')
const onlyCloseAmount = ref(false)
const onlyCloseTime = ref(false)
const categoryFilter = ref('all')
const paymentMethodFilter = ref('all')
const refundFilter = ref<RefundFilter>('all')

// ── 弹窗内补录支付记录 ──
// 记录同时留给外层落库（emit）与本地候选池，本地那份保证"保存后立刻可见并选中"，
// 不依赖外层 store 回流刷新 props 的时序
const showCreatePayment = ref(false)
const createdPayments = ref<PaymentRecord[]>([])
const createBtnRef = ref<HTMLButtonElement | null>(null)

const currentPaymentIds = computed(() => new Set(props.currentPayments.map(p => p.id)))

const hasItineraries = computed(() => (props.invoice?.itineraries.length ?? 0) > 0)

const allPayments = computed(() => {
  // 按支付 id 去重：候选池 = 当前匹配 + 未匹配 + 已被其他发票占用（可选抢占） + 本次弹窗内补录
  const seen = new Set<string>()
  const merged: PaymentRecord[] = []
  for (const p of [...props.currentPayments, ...props.availablePayments, ...(props.usedPayments || []), ...createdPayments.value]) {
    if (seen.has(p.id)) continue
    seen.add(p.id)
    merged.push(p)
  }
  return merged
})

/// 支付是否已被其他发票匹配占用
function isUsedByOther(p: PaymentRecord): boolean {
  return !!props.usedOwners?.[p.id]
}

// ── 就地补录：预填与落点 ──

/// 补录的落点行程：取第一条尚未配对的行程（按行程单顺序），连续补录时自然逐条推进；
/// 全部配对后返回 null，此时新记录只进候选列表，由用户自己挑行程
const createTargetItinerary = computed<number | null>(() => {
  if (!hasItineraries.value) return null
  const total = props.invoice?.itineraries.length ?? 0
  for (let i = 0; i < total; i++) {
    if (!itineraryPairs.value[i]) return i
  }
  return null
})

/// 预填：商户名 / 金额 / 时间都从当前上下文抄，用户只改对不上的部分
const createDefaults = computed<PaymentDraft>(() => {
  const inv = props.invoice
  const idx = createTargetItinerary.value
  const itin = idx != null ? inv?.itineraries[idx] : undefined
  const year = inv?.date?.slice(0, 4) || inv?.travel_date?.slice(0, 4) || String(new Date().getFullYear())
  if (itin) {
    return {
      merchant_name: itin.provider || inv?.seller_name || '',
      amount: itin.amount,
      time: toDateTimeLocal(itin.date_time, year),
    }
  }
  return {
    merchant_name: inv?.seller_name || '',
    amount: inv?.amount ?? 0,
    time: toDateTimeLocal(inv?.travel_date || inv?.date || '', year),
  }
})

/// 表单里的落点说明：让用户在保存前就知道这条记录会配到哪里
const createContext = computed(() => {
  const inv = props.invoice
  const idx = createTargetItinerary.value
  if (idx != null) {
    const it = inv?.itineraries[idx]
    return `保存后自动配对到 ${it?.provider || '未知'} · ${it?.pickup || '?'} → ${it?.dropoff || '?'} · ¥${(it?.amount ?? 0).toFixed(2)}`
  }
  if (hasItineraries.value) return '保存后加入候选列表，需在下拉框里手动配对到某条行程'
  return `保存后自动匹配到本张发票「${inv?.invoice_number || inv?.seller_name || '当前发票'}」`
})

/// 补录入口行内的落点预览（比表单里的一句话更短，用于常驻可见）
const createHint = computed(() => {
  const idx = createTargetItinerary.value
  if (idx != null) {
    const it = props.invoice?.itineraries[idx]
    return `账单里没有这笔？保存后自动配对到 行程#${idx + 1} · ${it?.provider || '未知'}`
  }
  return hasItineraries.value
    ? '账单里没有这笔？保存后在列表里手动配对'
    : '账单里没有这笔？保存后直接匹配本张发票'
})

/** 把发票/行程的时间文本转成 datetime-local 的初值；行程单常缺年份，用发票日期的年份补齐 */
function toDateTimeLocal(raw: string, fallbackYear: string): string {
  const s = (raw || '').trim()
  if (!s) return ''
  const hasYear = /^\d{4}-/.test(s)
  const year = hasYear ? s.slice(0, 4) : fallbackYear
  const rest = hasYear ? s.slice(5) : s
  const m = /^(\d{1,2})-(\d{1,2})(?:[ T](\d{1,2}):(\d{1,2}))?/.exec(rest)
  if (!m || !/^\d{4}$/.test(year)) return ''
  const [, mm, dd, hh = '00', mi = '00'] = m
  return `${year}-${mm.padStart(2, '0')}-${dd.padStart(2, '0')}T${hh.padStart(2, '0')}:${mi.padStart(2, '0')}`
}

function openCreatePayment() {
  showCreatePayment.value = true
}

function handleCreatedPayment(payment: PaymentRecord) {
  showCreatePayment.value = false
  createdPayments.value = [...createdPayments.value, payment]
  emit('create-payment', payment)
  const idx = createTargetItinerary.value
  // 补录的记录可能落在当前过滤条件之外（金额差得多、时间不在区间内），
  // 留着过滤会得到"保存了却看不见也没选中"的错觉，所以先复位过滤再自动选中
  clearFilters()
  if (idx != null) {
    setItineraryPair(idx, payment.id)
  } else {
    selectedIds.value = new Set([...selectedIds.value, payment.id])
  }
  // 焦点回到入口，连续补录多条行程时可直接再点一次
  void nextTick(() => createBtnRef.value?.focus())
}

const availableCategories = computed(() => {
  const set = new Set<string>()
  allPayments.value.forEach(p => { if (p.category) set.add(p.category) })
  return Array.from(set).sort()
})

const availablePaymentMethods = computed(() => {
  const set = new Set<string>()
  allPayments.value.forEach(p => { if (p.payment_method) set.add(p.payment_method) })
  return Array.from(set).sort()
})

const hasActiveFilter = computed(() => {
  return !!searchText.value
    || sourceFilter.value !== 'all'
    || !!timeStart.value
    || !!timeEnd.value
    || !!amountMin.value
    || !!amountMax.value
    || onlyCloseAmount.value
    || onlyCloseTime.value
    || categoryFilter.value !== 'all'
    || paymentMethodFilter.value !== 'all'
    || refundFilter.value !== 'all'
})

const pairedCount = computed(() => {
  return Object.values(itineraryPairs.value).filter(v => v).length
})

/// 已选（或已配对）的支付中被其他发票占用的条数，用于提示确认后的抢占行为
const selectedUsedCount = computed(() => {
  const usedSet = new Set((props.usedPayments || []).map(p => p.id))
  if (usedSet.size === 0) return 0
  if (hasItineraries.value) {
    return new Set(
      Object.values(itineraryPairs.value).filter((v): v is string => !!v && usedSet.has(v)),
    ).size
  }
  let n = 0
  for (const id of selectedIds.value) {
    if (usedSet.has(id)) n++
  }
  return n
})

const canConfirm = computed(() => {
  if (hasItineraries.value) return pairedCount.value > 0
  return selectedIds.value.size > 0
})

// ── 全局硬过滤（搜索/来源/时间范围/金额范围/交易类型/支付方式/退款优惠）──
// 对所有候选生效，行程与非行程模式共享。
function passesGlobalFilter(p: PaymentRecord): boolean {
  if (sourceFilter.value !== 'all' && p.source !== sourceFilter.value) return false
  if (timeStart.value || timeEnd.value) {
    const d = p.transaction_time.slice(0, 10)
    if (timeStart.value && d < timeStart.value) return false
    if (timeEnd.value && d > timeEnd.value) return false
  }
  if (searchText.value) {
    const q = searchText.value.toLowerCase()
    if (!p.merchant_name.toLowerCase().includes(q)
      && !p.transaction_id.toLowerCase().includes(q)) return false
  }
  const min = amountMin.value ? parseFloat(amountMin.value) : null
  const max = amountMax.value ? parseFloat(amountMax.value) : null
  if (min !== null && p.amount < min) return false
  if (max !== null && p.amount > max) return false
  if (categoryFilter.value !== 'all' && p.category !== categoryFilter.value) return false
  if (paymentMethodFilter.value !== 'all' && p.payment_method !== paymentMethodFilter.value) return false
  if (refundFilter.value === 'refund' && p.refund_amount <= 0) return false
  if (refundFilter.value === 'discount' && p.discount <= 0) return false
  if (refundFilter.value === 'none' && (p.refund_amount > 0 || p.discount > 0)) return false
  return true
}

const globalFilteredPayments = computed(() => allPayments.value.filter(passesGlobalFilter))

// 非行程模式：差异/接近针对发票
function amountDiff(p: PaymentRecord): number {
  if (!props.invoice) return 0
  return Math.abs(p.amount - props.invoice.amount)
}

/// 应用"接近"过滤 + 排序。amountTarget/timeTargetMs 为基准（行程模式传行程值，非行程传发票值）。
function applyCloseAndSort(
  list: PaymentRecord[],
  amountTarget: number,
  timeTargetMs: number | null,
): PaymentRecord[] {
  const closeAmountThreshold = Math.max(amountTarget * 0.1, 10)
  const closeTimeThresholdDays = 7
  let r = list
  if (onlyCloseAmount.value) {
    r = r.filter(p => Math.abs(p.amount - amountTarget) <= closeAmountThreshold)
  }
  if (onlyCloseTime.value && timeTargetMs != null) {
    r = r.filter(p => {
      const pt = parseTimeToMs(p.transaction_time)
      if (pt == null) return false
      return Math.abs(pt - timeTargetMs) / (1000 * 60 * 60 * 24) <= closeTimeThresholdDays
    })
  }
  const sorted = [...r]
  switch (sortKey.value) {
    case 'time-desc':
      sorted.sort((a, b) => b.transaction_time.localeCompare(a.transaction_time)); break
    case 'time-asc':
      sorted.sort((a, b) => a.transaction_time.localeCompare(b.transaction_time)); break
    case 'amount-desc':
      sorted.sort((a, b) => b.amount - a.amount); break
    case 'amount-asc':
      sorted.sort((a, b) => a.amount - b.amount); break
    case 'diff-asc':
      sorted.sort((a, b) => Math.abs(a.amount - amountTarget) - Math.abs(b.amount - amountTarget)); break
    case 'time-diff-asc':
      if (timeTargetMs != null) {
        sorted.sort((a, b) => {
          const ta = parseTimeToMs(a.transaction_time)
          const tb = parseTimeToMs(b.transaction_time)
          if (ta == null || tb == null) return 0
          return Math.abs(ta - timeTargetMs) - Math.abs(tb - timeTargetMs)
        })
      }
      break
  }
  return sorted
}

// 非行程模式列表
const filteredPayments = computed(() => {
  if (hasItineraries.value) return globalFilteredPayments.value
  const amountTarget = props.invoice?.amount ?? 0
  const timeTargetMs = props.invoice?.date ? parseTimeToMs(props.invoice.date) : null
  return applyCloseAndSort(globalFilteredPayments.value, amountTarget, timeTargetMs)
})

// ── 行程级配对辅助 ──

function getSelectedPayment(idx: number): PaymentRecord | undefined {
  const id = itineraryPairs.value[idx]
  return id ? allPayments.value.find(p => p.id === id) : undefined
}

/// 某条行程的可选支付：全局过滤 + 针对该行程的接近过滤/排序 + 排除已被其他行程选中。
/// 金额接近/时间接近/差异排序均以该行程的 amount 和 date_time 为基准。
function candidatesForItinerary(idx: number): PaymentRecord[] {
  const itin = props.invoice?.itineraries[idx]
  if (!itin) return []
  const amountTarget = itin.amount
  const timeTargetMs = parseTimeToMs(itin.date_time)
  const list = applyCloseAndSort(globalFilteredPayments.value, amountTarget, timeTargetMs)
  const usedByOthers = new Set<string>()
  for (const [k, v] of Object.entries(itineraryPairs.value)) {
    if (Number(k) !== idx && v) usedByOthers.add(v)
  }
  return list.filter(p => !usedByOthers.has(p.id))
}

function setItineraryPair(idx: number, paymentId: string) {
  itineraryPairs.value = { ...itineraryPairs.value, [idx]: paymentId }
}

function itineraryAmountDiff(idx: number): number {
  const itin = props.invoice?.itineraries[idx]
  const pay = getSelectedPayment(idx)
  if (!itin || !pay) return 0
  return Math.abs(pay.amount - itin.amount)
}

function itineraryTimeDiffHours(idx: number): number {
  const itin = props.invoice?.itineraries[idx]
  const pay = getSelectedPayment(idx)
  if (!itin || !pay) return Infinity
  const it = parseTimeToMs(itin.date_time)
  const pt = parseTimeToMs(pay.transaction_time)
  if (it == null || pt == null) return Infinity
  return Math.abs(pt - it) / (1000 * 60 * 60)
}

function itineraryTimeDiffLabel(idx: number): string {
  const itin = props.invoice?.itineraries[idx]
  const pay = getSelectedPayment(idx)
  if (!itin || !pay) return '未知'
  const it = parseTimeToMs(itin.date_time)
  const pt = parseTimeToMs(pay.transaction_time)
  if (it == null || pt == null) return '未知'
  return formatDuration(Math.abs(pt - it))
}

/// 将毫秒差格式化为具体时长：如 "35分钟"、"2小时15分钟"、"1天3小时"
function formatDuration(ms: number): string {
  const totalMin = Math.round(ms / (1000 * 60))
  if (totalMin < 1) return '0分钟'
  const days = Math.floor(totalMin / (60 * 24))
  const hours = Math.floor((totalMin % (60 * 24)) / 60)
  const mins = totalMin % 60
  const parts: string[] = []
  if (days > 0) parts.push(`${days}天`)
  if (hours > 0) parts.push(`${hours}小时`)
  if (mins > 0) parts.push(`${mins}分钟`)
  return parts.join('') || '0分钟'
}

function parseTimeToMs(t: string): number | null {
  // 支持 "YYYY-MM-DD HH:MM[:SS]" / "YYYY-MM-DD" / "MM-DD HH:MM[:SS]" / "MM-DD"
  // （行程单 OCR 常产出无年份格式如 "04-25 08:48"）
  const s = t.trim().replace(/:+$/, '').trim() // 容错尾部 ":" 如 "04-22 21:"
  // 带年份 "YYYY-MM-DD ..."
  if (s.length >= 10 && s[4] === '-') {
    const d = new Date(s.slice(0, 16).replace(' ', 'T'))
    if (!isNaN(d.getTime())) return d.getTime()
    const d2 = new Date(s.slice(0, 10))
    return isNaN(d2.getTime()) ? null : d2.getTime()
  }
  // 无年份 "MM-DD ..." → 优先用发票开票日期的年份（通常与行程同年），
  // 其次当前年/去年兜底
  if (s.length >= 5 && s[2] === '-' && /^\d{2}-\d{2}/.test(s)) {
    const invoiceYear = props.invoice?.date ? props.invoice.date.slice(0, 4) : ''
    const candidates = invoiceYear
      ? [invoiceYear, String(new Date().getFullYear()), String(new Date().getFullYear() - 1)]
      : [String(new Date().getFullYear()), String(new Date().getFullYear() - 1)]
    for (const y of candidates) {
      const withYear = `${y}-${s}`
      const d = new Date(withYear.slice(0, 16).replace(' ', 'T'))
      if (!isNaN(d.getTime())) return d.getTime()
      const d2 = new Date(withYear.slice(0, 10))
      if (!isNaN(d2.getTime())) return d2.getTime()
    }
  }
  return null
}

function onKeydown(e: KeyboardEvent) {
  // 补录表单开着时，Esc 归它（关表单），否则一次按键会把两层弹窗一起关掉
  if (showCreatePayment.value) return
  if (e.key === 'Escape' && props.visible) emit('close')
}

watch(() => props.visible, (v) => {
  if (v) window.addEventListener('keydown', onKeydown)
  else window.removeEventListener('keydown', onKeydown)
}, { immediate: true })

onUnmounted(() => window.removeEventListener('keydown', onKeydown))

watch(() => props.visible, (v) => {
  if (v) {
    selectedIds.value = new Set(props.currentPayments.map(p => p.id))
    // 初始化行程配对：优先用现有 pairs，回退按 currentPayments 顺序
    const initPairs: Record<number, string> = {}
    if (props.invoice?.itineraries.length) {
      if (props.currentPairs?.length) {
        props.currentPairs.forEach(p => { initPairs[p.itinerary_index] = p.payment_id })
      } else {
        props.currentPayments.forEach((p, i) => {
          if (i < props.invoice!.itineraries.length) initPairs[i] = p.id
        })
      }
    }
    itineraryPairs.value = initPairs
    searchText.value = ''
    sourceFilter.value = 'all'
    timeStart.value = ''
    timeEnd.value = ''
    sortKey.value = 'diff-asc'
    amountMin.value = ''
    amountMax.value = ''
    onlyCloseAmount.value = false
    onlyCloseTime.value = false
    categoryFilter.value = 'all'
    paymentMethodFilter.value = 'all'
    refundFilter.value = 'all'
  } else {
    // 记录已交给外层落库，本地副本不再需要；下次打开时它们从候选池走
    showCreatePayment.value = false
    createdPayments.value = []
  }
})

function formatTime(t: string) {
  if (t.length >= 16) return t.slice(5, 16)
  if (t.length >= 10) return t.slice(5, 10)
  return t
}

function togglePayment(id: string) {
  const next = new Set(selectedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selectedIds.value = next
}

function clearFilters() {
  searchText.value = ''
  sourceFilter.value = 'all'
  timeStart.value = ''
  timeEnd.value = ''
  amountMin.value = ''
  amountMax.value = ''
  onlyCloseAmount.value = false
  onlyCloseTime.value = false
  categoryFilter.value = 'all'
  paymentMethodFilter.value = 'all'
  refundFilter.value = 'all'
}

function confirmMatch() {
  if (!props.invoice || !canConfirm.value) return
  if (hasItineraries.value) {
    const pairs: ItineraryPaymentPair[] = []
    const ids: string[] = []
    for (const [k, v] of Object.entries(itineraryPairs.value)) {
      if (v) {
        const idx = Number(k)
        pairs.push({ itinerary_index: idx, payment_id: v })
        if (!ids.includes(v)) ids.push(v)
      }
    }
    if (ids.length === 0) return
    emit('confirm', props.invoice, ids, pairs)
  } else {
    emit('confirm', props.invoice, Array.from(selectedIds.value), [])
  }
}
</script>
