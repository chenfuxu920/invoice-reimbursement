<template>
  <div class="max-w-5xl mx-auto px-4 sm:px-5 py-6 pb-10">
    <!-- 页头 -->
    <div class="flex flex-wrap items-end justify-between gap-3 mb-6 animate-fade-in-up">
      <div>
        <h2 class="font-display text-2xl font-bold text-slate-900">行程档案</h2>
        <p class="text-sm text-slate-500 mt-1">每一趟出差一份档案：票据、报销单、导出材料都在里面</p>
      </div>
      <AppButton variant="primary" @click="$router.push('/inbox')">
        <Inbox :size="15" />
        去收集箱
      </AppButton>
    </div>

    <!-- 空状态：无匹配数据时引导去收集箱 -->
    <AppEmpty v-if="matchStore.matches.length === 0" icon="home"
              title="档案架还是空的"
              message="先把发票和支付账单收进收集箱，自动匹配后行程档案会自动出现在这里。">
      <AppButton variant="primary" @click="$router.push('/inbox')">
        <Inbox :size="15" /> 去收集票据
      </AppButton>
    </AppEmpty>

    <template v-else>
      <!-- 统计卡行：已匹配 / 待处理 / 出差趟数 / 报销合计（藏青渐变） -->
      <div class="grid grid-cols-2 lg:grid-cols-4 gap-3 sm:gap-4 mb-6 animate-fade-in-up">
        <div class="card p-4 sm:p-5">
          <p class="text-xs text-slate-500">已匹配票据</p>
          <p class="num text-xl font-bold text-slate-900 mt-1.5">{{ matchStore.matches.length }}</p>
        </div>
        <div class="card p-4 sm:p-5">
          <p class="text-xs text-slate-500">待处理</p>
          <p class="num text-xl font-bold mt-1.5" :class="pendingCount ? 'text-amber-700' : 'text-slate-900'">{{ pendingCount }}</p>
          <p v-if="stayMismatchCount" class="text-[11px] text-amber-600 mt-1">含住宿天数不符 {{ stayMismatchCount }} 趟</p>
        </div>
        <div class="card p-4 sm:p-5">
          <p class="text-xs text-slate-500">出差趟数</p>
          <p class="num text-xl font-bold text-slate-900 mt-1.5">{{ matchStore.trips.length }}</p>
        </div>
        <div class="rounded-[10px] p-4 sm:p-5 text-white shadow-card"
               style="background: linear-gradient(135deg, #a53f2b 0%, #5d281d 100%)">
          <p class="text-xs text-white/70">报销合计</p>
          <p class="num text-xl font-bold mt-1.5">¥{{ totalAmount.toFixed(2) }}</p>
        </div>
      </div>

      <!-- 分趟工具栏：存在待调整票据时提供出发城市重匹配 -->
      <div v-if="hasUnassignedTickets"
           class="card p-4 sm:p-5 mb-6 flex flex-wrap items-center gap-3 animate-fade-in-up">
        <div class="flex items-center gap-2">
          <label class="text-sm text-slate-600">出发城市</label>
          <input v-model="originInput" class="input !w-36 !py-1.5" placeholder="如：长沙" />
        </div>
        <AppButton variant="primary" @click="handleResegment">重新匹配行程</AppButton>
        <AppButton @click="handleResetAuto">恢复自动分趟</AppButton>
        <span v-if="matchStore.segmentOrigin" class="text-xs text-slate-400">
          当前按出发城市「{{ matchStore.segmentOrigin }}」分组
        </span>
      </div>

      <!-- 一键导出所有出差 -->
      <div v-if="matchStore.trips.length"
           class="card card-hover p-4 sm:p-5 mb-6 flex flex-wrap items-center justify-between gap-4 animate-fade-in-up"
           style="animation-delay: 60ms">
        <div class="flex items-center gap-3 min-w-0">
          <span class="w-11 h-11 rounded-lg bg-primary-700 text-[#fdf9f3] shadow-glow-sm flex items-center justify-center shrink-0 -rotate-3">
            <FileDown :size="20" />
          </span>
          <div class="min-w-0">
            <p class="font-display text-sm font-bold text-slate-800">一键导出所有出差</p>
            <p class="text-xs text-slate-400 mt-0.5">选择目录后，每一趟出差将导出为单独的文件（共 {{ matchStore.trips.length }} 趟）</p>
          </div>
        </div>
        <ExportButton
          :match-results="[]"
          :unmatched-invoice-ids="[]"
          :unmatched-payment-ids="[]"
          :form-info="batchFormInfo"
          :trips="matchStore.trips"
          show-labels
        />
      </div>

      <!-- 报销人信息（自动持久化，导出时填入报销材料） -->
      <div v-if="matchStore.trips.length"
           class="card p-4 sm:p-5 mb-6 animate-fade-in-up"
           style="animation-delay: 120ms">
        <div class="flex items-center gap-2 mb-1">
          <ClipboardList :size="16" class="text-primary-700" />
          <h3 class="font-display text-sm font-bold text-slate-800">报销人信息</h3>
        </div>
        <p class="text-xs text-slate-400 mb-4">姓名、部门与同行人数将自动填入导出的报销材料</p>
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
          <div>
            <label class="block text-sm font-medium text-slate-600 mb-1.5">姓名</label>
            <input v-model="profile.name" class="input" placeholder="请输入姓名" />
          </div>
          <div>
            <label class="block text-sm font-medium text-slate-600 mb-1.5">部门</label>
            <input v-model="profile.department" class="input" placeholder="请输入部门" />
          </div>
          <div>
            <label class="block text-sm font-medium text-slate-600 mb-1.5">同行人数</label>
            <input v-model.number="profile.companions" type="number" min="0" class="input" />
          </div>
        </div>
      </div>

      <!-- 行程档案卡列表 -->
      <div v-if="matchStore.trips.length" class="grid grid-cols-1 md:grid-cols-2 gap-4 mb-6">
        <TripArchiveCard
          v-for="(trip, idx) in matchStore.trips"
          :key="trip.id"
          :trip="trip"
          :index="idx + 1"
          :style="{ animationDelay: `${idx * 80}ms` }"
          class="animate-fade-in-up"
          @open="(id) => $router.push(`/trip/${id}`)"
        />
      </div>

      <!-- 未归档区：已匹配但未归入任何一趟 -->
      <div v-if="matchStore.unassigned.length"
           class="card border-amber-200/80 bg-amber-50/50 p-4 sm:p-5 mb-6 animate-fade-in-up">
        <div class="flex items-center gap-2 mb-1">
          <AlertTriangle :size="16" class="text-amber-600" />
          <h3 class="font-display text-base font-bold text-amber-900">未归档（{{ matchStore.unassigned.length }}）</h3>
        </div>
        <p class="text-xs text-amber-800 mb-4 leading-relaxed">
          以下发票已匹配支付记录，但尚未归入任何一趟出差，每行注明了未归入的原因。可移入某趟；票据可「新建出差」；确认不需要的发票可直接删除。
        </p>
        <div class="space-y-2">
          <div v-for="m in matchStore.unassigned" :key="m.invoice_id"
               class="group bg-[#fffdf7] rounded-lg border border-amber-100 cursor-pointer hover:border-amber-300 hover:shadow-card transition-all"
               @click="openDetail(m.invoice)">
            <div class="flex flex-wrap items-center gap-2 px-4 pt-2.5 pb-1.5 text-sm">
              <span class="w-20 shrink-0 text-xs font-medium chip border" :class="getCategoryBadgeClass(m.invoice.category)">
                {{ CATEGORY_LABELS[m.invoice.category] }}
              </span>
              <span class="text-slate-500 truncate flex-1 min-w-24">{{ m.invoice.seller_name || m.invoice.invoice_number || m.invoice.id }}</span>
              <span class="text-slate-500 shrink-0 num">{{ m.invoice.travel_date || m.invoice.date }}</span>
              <span class="font-semibold text-slate-800 shrink-0 num">¥{{ m.invoice.amount.toFixed(2) }}</span>
              <WaterBillManager compact :invoice="m.invoice" @save="(bills) => handleWaterBillSave({ ...m.invoice, water_bills: bills })" />
              <AppButton v-if="isTicket(m.invoice)" variant="primary" size="sm" @click.stop="handleCreateTrip(m)">
                <Plus :size="12" class="inline-block -mt-0.5" />新建出差
              </AppButton>
              <select @click.stop @change="handleMove(m.invoice_id, ($event.target as HTMLSelectElement).value)"
                      class="input-sm !w-auto shrink-0 cursor-pointer">
                <option value="" disabled selected>移到出差...</option>
                <option v-for="t in matchStore.trips" :key="t.id" :value="t.id">出差 {{ t.destination || '未设置' }} {{ t.travelStart }}~{{ t.travelEnd }}</option>
              </select>
            </div>
            <p class="flex items-start gap-1.5 px-4 pb-2.5 text-xs leading-relaxed text-amber-800">
              <HelpCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
              <span class="min-w-0 flex-1">未归入原因：{{ reasonText(m.invoice_id) }}</span>
              <button @click.stop="requestDeleteInvoice(m.invoice_id)"
                      class="mt-1 w-7 h-7 shrink-0 rounded-md flex items-center justify-center text-amber-300 hover:text-primary-700 hover:bg-primary-50 transition-all opacity-0 group-hover:opacity-100 focus:opacity-100 max-sm:opacity-100"
                      aria-label="删除发票" title="删除发票">
                <X :size="14" />
              </button>
            </p>
          </div>
        </div>
      </div>

      <InvoiceDetailModal
        :visible="detailVisible"
        :invoice="detailInvoice"
        @close="detailVisible = false"
        @save="handleDetailSave"
        @water-bill-save="handleWaterBillSave"
      />

      <!-- 删除未归档发票确认 -->
      <ConfirmDialog
        :visible="deleteTarget !== null"
        title="删除发票"
        :message="deleteMessage"
        confirm-text="删除"
        @confirm="confirmDeleteInvoice"
        @cancel="deleteTarget = null"
      />

      <!-- 完整性提示：存在未匹配发票或发票中有未配对行程 -->
      <ConfirmDialog
        :visible="showExportWarning"
        title="报销材料可能不完整"
        :message="exportWarningMessage"
        confirm-text="知道了"
        cancel-text="去收集箱处理"
        @confirm="showExportWarning = false"
        @cancel="handleExportWarningBack"
      />
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import {
  Inbox, AlertTriangle, FileDown, Plus, ClipboardList, HelpCircle, X,
} from 'lucide-vue-next'
import { useMatchStore } from '../stores/match'
import { useInvoiceStore } from '../stores/invoice'
import TripArchiveCard from '../components/TripArchiveCard.vue'
import ExportButton from '../components/ExportButton.vue'
import InvoiceDetailModal from '../components/InvoiceDetailModal.vue'
import WaterBillManager from '../components/WaterBillManager.vue'
import ConfirmDialog from '../components/ui/ConfirmDialog.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppEmpty from '../components/ui/AppEmpty.vue'
import { toast } from '../composables/toast'
import { useProfile } from '../composables/profile'
import type { Invoice, MatchResult } from '../types'
import { CATEGORY_LABELS } from '../types/invoice'
import { getCategoryBadgeClass } from '../utils/category'
import { analyzeStayDays } from '../utils/stay'
import { countUnmatchedItineraries, hasExportGaps } from '../utils/match'

const matchStore = useMatchStore()
const invoiceStore = useInvoiceStore()
const router = useRouter()

const { profile } = useProfile()

const originInput = ref('')
const detailVisible = ref(false)
const detailInvoice = ref<Invoice | null>(null)

// ── 进入档案架的完整性检查 ──
const showExportWarning = ref(false)

const exportIssues = computed(() => {
  const unmatchedInvoiceCount = matchStore.unmatchedInvoices.length
  const partialMatches = matchStore.matches.filter(m => countUnmatchedItineraries(m) > 0)
  const unmatchedItineraryCount = partialMatches.reduce((s, m) => s + countUnmatchedItineraries(m), 0)
  return { unmatchedInvoiceCount, partialMatchCount: partialMatches.length, unmatchedItineraryCount }
})

const exportWarningMessage = computed(() => {
  const { unmatchedInvoiceCount, partialMatchCount, unmatchedItineraryCount } = exportIssues.value
  const parts: string[] = []
  if (unmatchedInvoiceCount > 0) parts.push(`还有 ${unmatchedInvoiceCount} 张发票未匹配支付记录`)
  if (partialMatchCount > 0) parts.push(`${partialMatchCount} 张发票中有 ${unmatchedItineraryCount} 条行程未配上支付`)
  return `${parts.join('；')}。可以先在这里查看行程，建议回收集箱处理后再导出。`
})

onMounted(async () => {
  // 分趟是档案架的独立步骤，不在匹配时自动跑：匹配改动过结果就重算一次。
  // 已有趟次且未被作废时不重算，保留用户的人工调整。
  if (matchStore.needsSegmentation()) {
    try {
      await matchStore.resegment(matchStore.matches, matchStore.segmentOrigin)
    } catch (e) {
      console.error('分趟失败:', e)
      toast('分趟失败: ' + e, 'error')
    }
  }
  // 收集箱已确认过「带着未处理项继续」：本次进入不重复弹同一个提示
  if (matchStore.consumeExportAcknowledge()) return
  if (hasExportGaps(matchStore.unmatchedInvoices.length, matchStore.matches)) {
    showExportWarning.value = true
  }
})

function handleExportWarningBack() {
  showExportWarning.value = false
  void router.push('/inbox')
}

function openDetail(invoice: Invoice) {
  detailInvoice.value = invoice
  detailVisible.value = true
}

function handleDetailSave(updated: Invoice) {
  matchStore.updateMatchInvoice(updated)
  invoiceStore.updateInvoice(updated)
  detailVisible.value = false
}

/// 水单增删：只落数据并同步匹配结果里的发票副本，不关闭详情弹窗
function handleWaterBillSave(updated: Invoice) {
  matchStore.updateMatchInvoice(updated)
  invoiceStore.updateInvoice(updated)
}

function isTicket(invoice: Invoice) {
  return invoice.category === 'Train' || invoice.category === 'Flight'
}

// 未归入原因取自分趟时的判定；缺失时（后端未返回原因）如实说明未知，不编造
function reasonText(invoiceId: string): string {
  return matchStore.reasonFor(invoiceId)?.detail || '未记录原因（分趟结果中无此发票的说明）'
}

// ── 删除未归档发票 ──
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
  const inv = matchStore.matches.find(m => m.invoice_id === invoiceId)?.invoice ?? null
  if (!inv) return
  deleteTarget.value = inv
}

function confirmDeleteInvoice() {
  if (!deleteTarget.value) return
  const id = deleteTarget.value.id
  const payments = matchStore.matches.find(m => m.invoice_id === id)?.payments.length ?? 0
  matchStore.deleteInvoice(id, true)
  invoiceStore.removeInvoice(id)
  toast(
    payments > 0 ? `已删除发票，其 ${payments} 笔支付记录已回到未匹配列表` : '已删除发票',
    'info'
  )
  deleteTarget.value = null
}

const batchFormInfo = computed(() => {
  const trips = matchStore.trips
  const starts = trips.map(t => t.travelStart).filter(Boolean).sort()
  const ends = trips.map(t => t.travelEnd).filter(Boolean).sort()
  return {
    name: profile.value.name,
    department: profile.value.department,
    destination: trips.map(t => t.destination).filter(Boolean).join('、') || '未设置',
    travelStart: starts[0] || '',
    travelEnd: ends[ends.length - 1] || '',
    companions: profile.value.companions,
    hotelLevel: '',
  }
})

const hasUnassignedTickets = computed(() =>
  matchStore.unassigned.some(m => isTicket(m.invoice))
)

// 待处理 = 未匹配发票 + 未匹配支付（统计卡行顶部聚合，明细仍在收集箱）
const pendingCount = computed(() =>
  matchStore.unmatchedInvoices.length + matchStore.unmatchedPayments.length
)

// 全部行程的发票金额合计（报销合计渐变卡）
const totalAmount = computed(() =>
  matchStore.trips.reduce((s, t) => s + t.matches.reduce((x, m) => x + m.invoice.amount, 0), 0)
)

// 住宿天数与行程对不上的趟数（待处理卡小字提示，详情见对应行程档案）
const stayMismatchCount = computed(() =>
  matchStore.trips.filter(t => analyzeStayDays(t)?.status === 'mismatch').length
)

async function handleResegment() {
  const origin = originInput.value.trim()
  if (!origin) {
    toast('请先输入出发城市', 'info')
    return
  }
  try {
    await matchStore.resegment(matchStore.matches, origin)
    matchStore.segmentOrigin = origin
  } catch (e) {
    console.error('重新匹配失败:', e)
    toast('重新匹配失败: ' + e, 'error')
  }
}

async function handleResetAuto() {
  try {
    await matchStore.resegment(matchStore.matches, '')
    matchStore.segmentOrigin = ''
    originInput.value = ''
  } catch (e) {
    console.error('恢复自动分趟失败:', e)
    toast('恢复自动分趟失败: ' + e, 'error')
  }
}

function handleMove(invoiceId: string, targetTripId: string | null) {
  matchStore.moveToTrip(invoiceId, targetTripId)
}

function handleCreateTrip(match: MatchResult) {
  matchStore.createTripFromTicket(match)
}
</script>
