<template>
  <!-- 嵌套在匹配弹窗内时：遮罩更深一档，面板改为不透明——否则下层弹窗的文字会透过表单，
       两层字叠在一起既难读也显得没做完 -->
  <div v-if="visible" class="fixed inset-0 flex items-end sm:items-center justify-center sm:p-4"
       :class="[nested ? 'bg-slate-900/55 z-[60]' : 'bg-slate-900/40 z-50']"
       @click.self="$emit('close')">
    <div class="bg-[#fffdf7] rounded-t-2xl sm:rounded-[10px] border border-slate-200 shadow-card-lg animate-sheet-up sm:animate-scale-in w-full sm:w-[480px] max-h-[88vh] flex flex-col">
      <div class="sm:hidden flex justify-center pt-2.5 shrink-0"><span class="w-10 h-1 rounded-full bg-slate-300" /></div>
      <div class="flex items-center justify-between px-5 py-4 border-b border-dashed border-slate-200 shrink-0">
        <h2 class="text-base font-semibold text-slate-800">{{ title }}</h2>
        <button class="text-slate-400 hover:text-slate-600" aria-label="关闭" @click="$emit('close')">
          <AppIcon name="x" :size="16" />
        </button>
      </div>

      <div class="flex-1 overflow-auto px-5 py-4">
        <p class="text-xs text-slate-500 mb-3">{{ description }}</p>

        <!-- 调用方上下文：补录后将落到哪张发票 / 哪条行程（嵌套在匹配弹窗里时给出） -->
        <p v-if="context" class="flex items-start gap-1.5 mb-3 text-xs leading-relaxed text-primary-700
                  bg-primary-50 border border-primary-100 rounded-lg px-2.5 py-1.5">
          <AppIcon name="link" :size="13" class="mt-0.5 shrink-0" />
          <span>{{ context }}</span>
        </p>

        <div class="grid grid-cols-2 gap-3">
          <div>
            <label class="block text-xs text-slate-500 mb-1">交易时间 *</label>
            <input v-model="form.time" type="datetime-local" class="w-full input" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">实付金额 *</label>
            <input v-model.number="form.amount" type="number" step="0.01" class="w-full input" placeholder="0.00" />
          </div>
          <div class="col-span-2">
            <label class="block text-xs text-slate-500 mb-1">商户名称 *</label>
            <input v-model="form.merchant_name" class="w-full input" placeholder="如：滴滴出行 / XX酒店" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">交易类型</label>
            <input v-model="form.category" class="w-full input" placeholder="选填，如 商户消费" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">支付方式</label>
            <input v-model="form.payment_method" class="w-full input" placeholder="选填，如 现金" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">交易单号</label>
            <input v-model="form.transaction_id" class="w-full input" placeholder="选填，留空自动生成" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">优惠金额</label>
            <input v-model.number="form.discount" type="number" step="0.01" min="0" class="w-full input" placeholder="0.00" />
          </div>
          <div>
            <label class="block text-xs text-slate-500 mb-1">退款金额</label>
            <input v-model.number="form.refund_amount" type="number" step="0.01" min="0" class="w-full input" placeholder="0.00" />
          </div>
          <div class="col-span-2">
            <label class="block text-xs text-slate-500 mb-1">原始金额</label>
            <input v-model.number="form.original_amount" type="number" step="0.01" min="0" class="w-full input" placeholder="留空默认同实付金额" />
            <p class="mt-1 text-[11px] text-slate-400">实付金额已是退款后净额，原始金额仅用于留档展示。</p>
          </div>
        </div>
      </div>

      <div class="px-5 py-3 border-t border-slate-100 flex justify-end gap-2 items-center shrink-0">
        <p v-if="saveError" class="flex-1 text-sm text-red-500 self-center">{{ saveError }}</p>
        <AppButton @click="$emit('close')">取消</AppButton>
        <AppButton variant="primary" :disabled="!isFormValid" @click="handleSave">保存</AppButton>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, watch, computed, onUnmounted } from 'vue'
import type { PaymentRecord, PaymentDraft } from '../types'
import AppButton from './ui/AppButton.vue'
import AppIcon from './ui/AppIcon.vue'

const props = withDefaults(defineProps<{
  visible: boolean
  /// 标题（匹配弹窗内嵌时说清是"为这张发票补录"，避免用户以为在新建别的）
  title?: string
  description?: string
  /// 补录结果的落点提示，如「保存后将自动匹配到 行程#2 滴滴出行」
  context?: string
  /// 嵌套在另一个弹窗内时抬高遮罩层级（父弹窗同为 z-50，需靠 DOM 顺序之外的显式层级）
  nested?: boolean
  /// 按上下文预填的字段，省去用户从发票里抄一遍
  defaults?: PaymentDraft
}>(), {
  title: '手动添加支付记录',
  description: '账单里查不到的支出（现金支付、纸质收据、公司垫付等）在此补录，填写后与发票一同参与自动匹配与报销导出。',
})

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'save', payment: PaymentRecord): void
}>()

const saveError = ref('')

/// datetime-local 输出 "YYYY-MM-DDTHH:MM"，账单统一用 "YYYY-MM-DD HH:MM:SS"（与解析器输出一致）
function nowLocalInput(): string {
  const d = new Date()
  d.setMinutes(d.getMinutes() - d.getTimezoneOffset())
  return d.toISOString().slice(0, 16)
}

const isFormValid = computed(() => {
  return form.amount > 0 && !isNaN(form.amount) && form.time.trim() !== '' && form.merchant_name.trim() !== ''
})

/// datetime-local 输出 "YYYY-MM-DDTHH:MM"（step 变化时可能带秒），
/// 账单统一用 "YYYY-MM-DD HH:MM:SS"，与解析器输出一致
function toTransactionTime(raw: string): string {
  const [datePart = '', timePart = ''] = raw.trim().split('T')
  const [h = '00', m = '00'] = timePart.split(':')
  return `${datePart} ${h}:${m}:00`
}

const form = reactive({
  transaction_id: '',
  time: nowLocalInput(),
  amount: 0,
  original_amount: 0,
  refund_amount: 0,
  discount: 0,
  merchant_name: '',
  category: '',
  payment_method: '',
})

function handleSave() {
  if (!isFormValid.value) {
    saveError.value = '请填写交易时间、商户名称与有效金额'
    return
  }
  saveError.value = ''
  const amount = form.amount
  // 实付金额已是退款后净额，原始金额缺省时取实付金额（含优惠时为原价）
  const original = form.original_amount > 0 ? form.original_amount : amount + form.discount
  emit('save', {
    id: 'manual-blank-' + Date.now() + '-' + Math.random().toString(36).slice(2, 8),
    transaction_id: form.transaction_id.trim() || 'M' + Date.now(),
    transaction_time: toTransactionTime(form.time),
    amount,
    original_amount: original,
    refund_amount: form.refund_amount > 0 ? form.refund_amount : 0,
    discount: form.discount > 0 ? form.discount : 0,
    merchant_name: form.merchant_name.trim(),
    source: 'Manual',
    category: form.category.trim(),
    payment_method: form.payment_method.trim(),
  })
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && props.visible) emit('close')
}

watch(() => props.visible, (v) => {
  if (v) window.addEventListener('keydown', onKeydown)
  else window.removeEventListener('keydown', onKeydown)
}, { immediate: true })

onUnmounted(() => window.removeEventListener('keydown', onKeydown))

watch(() => props.visible, (v) => {
  if (!v) return
  saveError.value = ''
  const d = props.defaults
  form.transaction_id = d?.transaction_id ?? ''
  form.time = d?.time || nowLocalInput()
  form.amount = d?.amount ?? 0
  form.original_amount = 0
  form.refund_amount = 0
  form.discount = 0
  form.merchant_name = d?.merchant_name ?? ''
  form.category = d?.category ?? ''
  form.payment_method = d?.payment_method ?? ''
})
</script>
