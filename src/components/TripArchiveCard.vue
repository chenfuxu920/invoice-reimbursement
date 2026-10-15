<template>
  <article class="card card-hover relative overflow-hidden cursor-pointer group"
           @click="emit('open', trip.id)">
    <!-- 左侧状态条：绿=可导出 / 琥珀=待完善 -->
    <span class="absolute inset-y-0 left-0 w-1" :class="ready ? 'bg-emerald-500' : 'bg-amber-500'" />
    <!-- 牛皮纸标签条：档案编号 + 日期区间 -->
    <div class="flex items-center justify-between gap-3 px-5 py-2 bg-[#efe7d7] border-b border-dashed border-slate-300">
      <span class="text-[11px] font-semibold tracking-widest text-slate-600 num">No.{{ String(index).padStart(2, '0') }}</span>
      <span class="text-[11px] text-slate-500 num truncate">
        {{ trip.travelStart || '—' }} 至 {{ trip.travelEnd || '—' }}
      </span>
    </div>

    <div class="px-5 py-4">
      <div class="flex items-start justify-between gap-3">
        <div class="min-w-0">
          <h3 class="font-display text-xl font-bold text-slate-900 truncate group-hover:text-primary-700 transition-colors">
            {{ trip.destination || '未设置目的地' }}
          </h3>
          <p class="text-xs text-slate-400 mt-1">
            城市间交通 <span class="num">{{ trip.ticketIds.length }}</span> · 发票 <span class="num">{{ trip.matches.length }}</span> 张
          </p>
        </div>
        <!-- 印章状态 -->
        <AppStamp v-if="ready">可导出</AppStamp>
        <span v-else class="stamp !border-amber-600 !text-amber-700 !bg-amber-50/60">待完善</span>
      </div>

      <div class="mt-3 pt-3 border-t border-dashed border-slate-200 flex items-end justify-between gap-3">
        <div>
          <p class="text-[11px] text-slate-400 mb-0.5">发票金额合计</p>
          <p class="num text-2xl font-bold text-slate-900">¥{{ total.toFixed(2) }}</p>
        </div>
        <span class="inline-flex items-center gap-1 text-xs font-medium text-slate-400 group-hover:text-primary-700 transition-colors shrink-0">
          打开档案 <ArrowRight :size="13" />
        </span>
      </div>

      <!-- 警示行 -->
      <div v-if="warnings.length" class="mt-3 flex flex-wrap gap-1.5">
        <span v-for="w in warnings" :key="w" class="chip bg-amber-50 text-amber-800 border border-amber-200/70">
          <AlertTriangle :size="11" /> {{ w }}
        </span>
      </div>
    </div>
  </article>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { ArrowRight, AlertTriangle } from 'lucide-vue-next'
import AppStamp from './ui/AppStamp.vue'
import { analyzeStayDays } from '../utils/stay'
import type { Trip } from '../types'

const props = defineProps<{
  trip: Trip
  index: number
}>()

const emit = defineEmits<{
  (e: 'open', tripId: string): void
}>()

const total = computed(() => props.trip.matches.reduce((s, m) => s + m.invoice.amount, 0))
const stayMismatch = computed(() => analyzeStayDays(props.trip)?.status === 'mismatch')

const ready = computed(() => !!props.trip.destination && !stayMismatch.value)

const warnings = computed(() => {
  const list: string[] = []
  if (!props.trip.destination) list.push('缺目的地')
  if (!props.trip.travelStart || !props.trip.travelEnd) list.push('行程日期待补')
  if (stayMismatch.value) list.push('住宿天数与行程不符')
  return list
})
</script>
