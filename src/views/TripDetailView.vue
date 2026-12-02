<template>
  <div class="max-w-4xl mx-auto px-4 sm:px-5 py-6 pb-10">
    <!-- 返回 + 面包屑 + 打包原始素材 -->
    <div class="flex flex-wrap items-center justify-between gap-2 mb-5 animate-fade-in-up">
      <div class="flex items-center gap-2 min-w-0">
        <button @click="$router.push('/')"
                class="inline-flex items-center gap-1.5 text-sm text-slate-500 hover:text-primary-700 transition-colors">
          <ArrowLeft :size="15" /> 行程档案
        </button>
        <span class="text-slate-300">/</span>
        <span class="text-sm text-slate-700 font-medium truncate">{{ trip?.destination || '未设置目的地' }}</span>
      </div>
      <!-- 手机上这本档案的票据是一条条分享进来的，这里把原件重新归拢成一个 zip -->
      <AppButton v-if="trip"
                 size="sm"
                 class="shrink-0"
                 :loading="exportingMaterials"
                 :disabled="!canExportMaterials"
                 :title="canExportMaterials
                   ? '把本趟的发票原件、行程单、水单和账单打包成 zip'
                   : '这趟行程还没有可打包的原始素材'"
                 @click="handleExportMaterials">
        <AppIcon v-if="!exportingMaterials" name="package" :size="14" />
        {{ exportingMaterials ? '打包中…' : '打包原始素材' }}
      </AppButton>
    </div>

    <!-- 行程不存在（可能尚未分趟或已被清空） -->
    <AppEmpty v-if="!trip" icon="home"
              title="没有找到这趟行程"
              message="行程可能还没生成（先去收集箱完成匹配），或数据已被清空。">
      <AppButton variant="primary" @click="$router.push('/')">返回行程档案</AppButton>
    </AppEmpty>

    <template v-else>
      <!-- 档案本体：表单 / 超标分析 / 发票明细 / 预览导出 -->
      <TripCard
        :trip="trip"
        :index="tripIndex"
        :other-trips="otherTrips"
        @move="handleMove"
        @form-update="handleTripFormUpdate"
      />

      <!-- 票据核对：本趟的发票 ↔ 支付配对，可调整 -->
      <section class="mt-8">
        <div class="flex items-center justify-between mb-3">
          <h3 class="font-display text-base font-bold text-slate-800 flex items-center gap-2">
            <Link2 :size="17" class="text-primary-700" />
            票据核对（{{ trip.matches.length }}）
          </h3>
          <span class="text-xs text-slate-400">点击卡片可调整 / 查看详情</span>
        </div>
        <div class="grid gap-3">
          <MatchCard
            v-for="(m, i) in trip.matches"
            :key="m.invoice_id"
            :match="m"
            :style="{ animationDelay: `${i * 60}ms` }"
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
        <p class="mt-3 text-xs text-slate-400 leading-relaxed">
          调整配对会影响所有行程的分趟结果——保存后回到档案架会自动重新分趟。
        </p>
      </section>
    </template>

    <!-- 手动匹配/调整对话框 -->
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

    <!-- 删除发票确认 -->
    <ConfirmDialog
      :visible="deleteTarget !== null"
      title="删除发票"
      :message="deleteMessage"
      confirm-text="删除"
      @confirm="confirmDeleteInvoice"
      @cancel="deleteTarget = null"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed } from 'vue'
import { useRoute } from 'vue-router'
import { ArrowLeft, Link2 } from 'lucide-vue-next'
import { invoke } from '@tauri-apps/api/core'
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import { useLibraryStore } from '../stores/library'
import TripCard from '../components/TripCard.vue'
import MatchCard from '../components/MatchCard.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppIcon from '../components/ui/AppIcon.vue'
import AppEmpty from '../components/ui/AppEmpty.vue'
import ConfirmDialog from '../components/ui/ConfirmDialog.vue'
import MatchAdjustDialog from '../components/MatchAdjustDialog.vue'
import InvoiceDetailModal from '../components/InvoiceDetailModal.vue'
import PaymentDetailModal from '../components/PaymentDetailModal.vue'
import { toast } from '../composables/toast'
import {
  baseName,
  collectTripMaterials,
  exportTripMaterials,
} from '../composables/tripMaterials'
import type { Invoice, MatchResult, PaymentRecord, InvoiceCategory, ItineraryPaymentPair } from '../types'

const route = useRoute()
const invoiceStore = useInvoiceStore()
const paymentStore = usePaymentStore()
const matchStore = useMatchStore()
const library = useLibraryStore()

const trip = computed(() => matchStore.trips.find(t => t.id === route.params.id) ?? null)
const tripIndex = computed(() => matchStore.trips.findIndex(t => t.id === route.params.id) + 1)
const otherTrips = computed(() => matchStore.trips.filter(t => t.id !== route.params.id))

// ── 打包原始素材 ──
// 手机上票据是一条条分享进来的，落进文件库后就没了「属于哪趟」的视角。
// 这里把本趟的发票原件 / 行程单 / 水单 + 文件库里的账单归拢成一个 zip：
// 桌面先另存为，Android 落到导出目录后弹系统分享面板。
const exportingMaterials = ref(false)

/// 有可打包的东西才让点（没有票据也没有账单时禁用，避免点了弹空提示）
const canExportMaterials = computed(() =>
  trip.value ? collectTripMaterials(trip.value, library.files).length > 0 : false,
)

async function handleExportMaterials() {
  const current = trip.value
  if (!current || exportingMaterials.value) return
  exportingMaterials.value = true
  try {
    const outcome = await exportTripMaterials(current, library.files)
    if (outcome.cancelled) return
    if (outcome.empty || !outcome.result) {
      toast('这趟行程还没有可打包的原始素材', 'info')
      return
    }
    const { count, missing, path, shared } = outcome.result
    if (shared) {
      toast(`已打包 ${count} 个原始素材，请在系统面板里选择保存位置`, 'success')
    } else {
      toast(`已打包 ${count} 个原始素材：${baseName(path)}`, 'success', {
        label: '打开文件夹',
        onClick: () => {
          const dir = path.replace(/[\\/][^\\/]+$/, '')
          invoke('open_file_with_system', { filePath: dir }).catch(e => {
            console.error('打开文件夹失败:', e)
            toast('打开文件夹失败: ' + e, 'error')
          })
        },
      })
    }
    if (missing.length > 0) {
      toast(
        `${missing.length} 个原件已不在文件库，未打包：${missing.slice(0, 3).join('、')}${missing.length > 3 ? ' 等' : ''}`,
        'error',
      )
    }
  } catch (e) {
    console.error('[trip] 打包原始素材失败:', e)
    toast('打包失败: ' + e, 'error')
  } finally {
    exportingMaterials.value = false
  }
}

// ── 归趟与表单 ──
function handleMove(invoiceId: string, targetTripId: string | null) {
  matchStore.moveToTrip(invoiceId, targetTripId)
}

function handleTripFormUpdate(tripId: string, form: { destination: string; travelStart: string; travelEnd: string; hotelLevel: string }) {
  const t = matchStore.trips.find(x => x.id === tripId)
  if (!t) return
  t.destination = form.destination
  t.travelStart = form.travelStart
  t.travelEnd = form.travelEnd
  t.hotelLevel = form.hotelLevel
}

// ── 匹配调整 ──
const showAdjustDialog = ref(false)
const adjustingInvoice = ref<Invoice | null>(null)
const adjustingMatch = ref<MatchResult | null>(null)

function handleAdjust(match: MatchResult) {
  adjustingMatch.value = match
  adjustingInvoice.value = match.invoice
  showAdjustDialog.value = true
}

function handleAdjustClose() {
  showAdjustDialog.value = false
  adjustingMatch.value = null
}

async function handleManualMatch(invoice: Invoice, paymentIds: string[], itineraryPaymentPairs: ItineraryPaymentPair[] = []) {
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

function handleCreatePayment(payment: PaymentRecord) {
  paymentStore.addManualPayment(payment)
  matchStore.registerManualPayment(payment)
  toast(`已补录「${payment.merchant_name}」¥${payment.amount.toFixed(2)} 并选中`, 'success')
}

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

// ── 详情弹窗 ──
const showInvoiceDetail = ref(false)
const viewingInvoice = ref<Invoice | null>(null)
const showPaymentDetail = ref(false)
const viewingPayments = ref<PaymentRecord[]>([])
const viewingPaymentIndex = ref(0)

function handleViewInvoice(invoice: Invoice) {
  viewingInvoice.value = invoice
  showInvoiceDetail.value = true
}

async function handleDetailSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
  matchStore.updateMatchInvoice(updated)
  showInvoiceDetail.value = false
  // 关键字段可能变化，重新匹配（趟次作废，回档案架自动重算）
  await matchStore.autoMatch(invoiceStore.invoices, paymentStore.payments)
}

/// 水单增删：不改变匹配关系，同步 match 里的发票副本
function handleWaterBillSave(updated: Invoice) {
  invoiceStore.updateInvoice(updated)
  matchStore.updateMatchInvoice(updated)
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

// ── 删除发票 ──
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
</script>
