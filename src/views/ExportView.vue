<template>
  <div class="max-w-4xl mx-auto px-5 py-6 pb-10">
    <div class="flex flex-wrap items-center justify-between gap-3 mb-6 animate-fade-in-up">
      <div>
        <h2 class="font-display text-2xl font-extrabold text-slate-900">打包导出</h2>
        <p class="text-sm text-slate-500 mt-1">按出差分趟归档，一键生成报销材料</p>
      </div>
    </div>

    <AppEmpty v-if="matchStore.matches.length === 0" icon="download" message="请先在核对匹配页完成发票与账单的匹配" class="animate-fade-in-up">
      <AppButton variant="primary" @click="$router.push('/match')">去核对匹配</AppButton>
    </AppEmpty>

    <template v-else>
      <!-- 匹配摘要（小芯片行） -->
      <div class="flex flex-wrap items-center gap-2 mb-6 animate-fade-in-up">
        <span class="chip bg-white text-slate-600 border border-slate-200 shadow-card"><CheckCircle2 :size="13" class="text-emerald-500" /> 已匹配 {{ matchStore.matches.length }}</span>
        <span v-if="matchStore.unmatchedInvoices.length" class="chip bg-amber-50 text-amber-700 border border-amber-200/70"><AlertTriangle :size="13" /> 未匹配发票 {{ matchStore.unmatchedInvoices.length }}</span>
        <span v-if="matchStore.unmatchedPayments.length" class="chip bg-slate-50 text-slate-600 border border-slate-200/70">未匹配支付 {{ matchStore.unmatchedPayments.length }}</span>
        <span class="chip bg-white text-slate-600 border border-slate-200 shadow-card"><Package :size="13" class="text-primary-600" /> 出差 {{ matchStore.trips.length }} 趟</span>
        <span v-if="stayMismatchCount" class="chip bg-amber-50 text-amber-700 border border-amber-200/70"><AlertTriangle :size="13" /> 住宿天数不符 {{ stayMismatchCount }} 趟</span>
      </div>

      <!-- 分趟工具栏：存在待调整票据时提供出发城市重匹配 -->
      <div v-if="hasUnassignedTickets"
           class="card p-5 mb-6 flex flex-wrap items-center gap-3 animate-fade-in-up">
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
           class="card card-hover p-5 mb-6 flex flex-wrap items-center justify-between gap-4 animate-fade-in-up"
           style="animation-delay: 60ms">
        <div class="flex items-center gap-3 min-w-0">
          <span class="w-11 h-11 rounded-2xl bg-gradient-to-br from-emerald-500 to-teal-500 text-white shadow-glow-sm flex items-center justify-center shrink-0">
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
           class="card p-5 mb-6 animate-fade-in-up"
           style="animation-delay: 120ms">
        <div class="flex items-center gap-2 mb-1">
          <ClipboardList :size="16" class="text-primary-600" />
          <h3 class="font-display text-sm font-bold text-slate-800">报销人信息</h3>
        </div>
        <p class="text-xs text-slate-400 mb-4">姓名、部门与同行人数将自动填入导出的报销材料</p>
        <div class="grid grid-cols-2 gap-4">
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

      <!-- 分趟封面档案卡列表 -->
      <div class="space-y-6 mb-6">
        <TripCard
          v-for="(trip, idx) in matchStore.trips"
          :key="trip.id"
          :trip="trip"
          :index="idx + 1"
          :other-trips="otherTrips(trip)"
          :style="{ animationDelay: `${idx * 90}ms` }"
          class="animate-fade-in-up"
          @move="handleMove"
          @form-update="handleTripFormUpdate"
        />
      </div>

      <!-- 待调整区 -->
      <div v-if="matchStore.unassigned.length"
           class="card border-amber-200/80 bg-gradient-to-br from-amber-50/80 to-orange-50/40 p-5 mb-6 animate-fade-in-up">
        <div class="flex items-center gap-2 mb-1">
          <AlertTriangle :size="16" class="text-amber-500" />
          <h3 class="font-display text-base font-bold text-amber-800">待调整（{{ matchStore.unassigned.length }}）</h3>
        </div>
        <p class="text-xs text-amber-700 mb-4 leading-relaxed">
          以下发票已匹配支付记录，但尚未归入任何一趟出差，每行注明了未归入的原因。可移入某趟；票据可「新建出差」；确认不需要的发票可直接删除。
        </p>
        <div class="space-y-2">
          <div v-for="m in matchStore.unassigned" :key="m.invoice_id"
               class="group bg-white/80 rounded-xl border border-amber-100 cursor-pointer hover:bg-white hover:shadow-card transition-all"
               @click="openDetail(m.invoice)">
            <div class="flex flex-wrap items-center gap-2 px-4 pt-2.5 pb-1.5 text-sm">
              <span class="w-20 shrink-0 text-xs font-medium chip border" :class="getCategoryBadgeClass(m.invoice.category)">
                {{ CATEGORY_LABELS[m.invoice.category] }}
              </span>
              <span class="text-slate-500 truncate flex-1 min-w-24">{{ m.invoice.seller_name || m.invoice.invoice_number || m.invoice.id }}</span>
              <span class="text-slate-500 shrink-0">{{ m.invoice.travel_date || m.invoice.date }}</span>
              <span class="font-semibold text-slate-800 shrink-0 tabular-nums">¥{{ m.invoice.amount.toFixed(2) }}</span>
              <span class="text-primary-600 text-xs shrink-0">详情</span>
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
            <!-- 原因行长度固定，删除按钮锚在这一行的右侧，不会被上方内容换行挤走 -->
            <p class="flex items-start gap-1.5 px-4 pb-2.5 text-xs leading-relaxed text-amber-800">
              <HelpCircle :size="13" class="mt-0.5 shrink-0" aria-hidden="true" />
              <span class="min-w-0 flex-1">未归入原因：{{ reasonText(m.invoice_id) }}</span>
              <button @click.stop="requestDeleteInvoice(m.invoice_id)"
                      class="mt-1 w-7 h-7 shrink-0 rounded-lg flex items-center justify-center text-amber-300 hover:text-rose-500 hover:bg-rose-50 transition-all opacity-0 group-hover:opacity-100 focus:opacity-100"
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

      <!-- 删除待调整发票确认：支付记录是账单事实，只退回未匹配列表，不跟着删 -->
      <ConfirmDialog
        :visible="deleteTarget !== null"
        title="删除发票"
        :message="deleteMessage"
        confirm-text="删除"
        @confirm="confirmDeleteInvoice"
        @cancel="deleteTarget = null"
      />

      <!-- 进入导出页的完整性提示：存在未匹配发票或发票中有未配对行程 -->
      <ConfirmDialog
        :visible="showExportWarning"
        title="导出内容可能不完整"
        :message="exportWarningMessage"
        confirm-text="仍要导出"
        cancel-text="返回处理"
        @confirm="showExportWarning = false"
        @cancel="handleExportWarningBack"
      />
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import { CheckCircle2, AlertTriangle, Package, FileDown, Plus, ClipboardList, HelpCircle, X } from 'lucide-vue-next'
import { useMatchStore } from '../stores/match'
import { useInvoiceStore } from '../stores/invoice'
import TripCard from '../components/TripCard.vue'
import ExportButton from '../components/ExportButton.vue'
import InvoiceDetailModal from '../components/InvoiceDetailModal.vue'
import WaterBillManager from '../components/WaterBillManager.vue'
import ConfirmDialog from '../components/ui/ConfirmDialog.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppEmpty from '../components/ui/AppEmpty.vue'
import { toast } from '../composables/toast'
import { useProfile } from '../composables/profile'
import type { Invoice, MatchResult, Trip } from '../types'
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

// ── 进入导出页的完整性检查 ──
// 存在未匹配发票，或已匹配发票中有未配上支付的行程（部分配对）时提醒，
// 避免导出后才发现报销材料缺项；用户可选择返回处理或仍要导出。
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
  return `${parts.join('；')}。导出的报销材料可能不完整，建议先回匹配页核对处理。`
})

onMounted(async () => {
  // 分趟是本页的独立步骤，不在匹配时自动跑：匹配改动过结果就重算一次。
  // 已有趟次且未被作废时不重算，保留用户在导出页的人工调整。
  if (matchStore.needsSegmentation()) {
    try {
      await matchStore.resegment(matchStore.matches, matchStore.segmentOrigin)
    } catch (e) {
      console.error('分趟失败:', e)
      toast('分趟失败: ' + e, 'error')
    }
  }
  // 匹配页已确认过「带着未处理项也要导出」：本次进入不重复弹同一个提示
  if (matchStore.consumeExportAcknowledge()) return
  if (hasExportGaps(matchStore.unmatchedInvoices.length, matchStore.matches)) {
    showExportWarning.value = true
  }
})

function handleExportWarningBack() {
  showExportWarning.value = false
  toast('可在匹配页处理未匹配项后再次进入导出', 'info')
  void router.push('/match')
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

// ── 删除待调整发票 ──
// 语义与匹配页一致：发票彻底删掉，它占用的支付记录还回未匹配列表（支付是账单里的事实）。
// keepTrips：这张发票本就不在任何一趟里，删它不改变分组，作废趟次只会让用户白重排一遍。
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

// 住宿天数与行程对不上的趟数（摘要芯片提示，详情见对应出差卡片）
const stayMismatchCount = computed(() =>
  matchStore.trips.filter(t => analyzeStayDays(t)?.status === 'mismatch').length
)

function otherTrips(trip: Trip): Trip[] {
  return matchStore.trips.filter(t => t.id !== trip.id)
}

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

function handleTripFormUpdate(tripId: string, form: { destination: string; travelStart: string; travelEnd: string; hotelLevel: string }) {
  const trip = matchStore.trips.find(t => t.id === tripId)
  if (!trip) return
  trip.destination = form.destination
  trip.travelStart = form.travelStart
  trip.travelEnd = form.travelEnd
  trip.hotelLevel = form.hotelLevel
}

function handleCreateTrip(match: MatchResult) {
  matchStore.createTripFromTicket(match)
}
</script>
