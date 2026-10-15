<template>
  <Teleport to="body">
    <Transition name="modal">
      <div v-if="visible" class="fixed inset-0 z-50 flex items-end sm:items-center justify-center sm:p-4 bg-slate-900/40" @click.self="emit('cancel')">
        <!-- 窄屏（<640px）落为 bottom sheet，桌面居中弹窗 -->
        <div class="bg-[#fffdf7] w-full sm:max-w-sm overflow-hidden shadow-card-lg
                    rounded-t-2xl sm:rounded-[10px] border border-slate-200 animate-sheet-up sm:animate-scale-in">
          <!-- 移动端顶部抓手 -->
          <div class="sm:hidden flex justify-center pt-2.5">
            <span class="w-10 h-1 rounded-full bg-slate-300" />
          </div>
          <div class="px-6 pt-4 sm:pt-5 pb-4 flex items-start gap-3">
            <span class="w-10 h-10 rounded-lg bg-primary-50 border border-primary-200/70 text-primary-700 flex items-center justify-center shrink-0">
              <AlertTriangle :size="20" />
            </span>
            <div class="min-w-0">
              <h2 class="font-display text-base font-bold text-slate-800">{{ title }}</h2>
              <p class="text-sm text-slate-500 mt-1.5 whitespace-pre-line leading-relaxed">{{ message }}</p>
            </div>
          </div>
          <div class="flex justify-end gap-2.5 px-6 py-4 bg-slate-50/80 border-t border-dashed border-slate-200">
            <AppButton @click="emit('cancel')">{{ cancelText }}</AppButton>
            <AppButton variant="primary" @click="emit('confirm')">{{ confirmText }}</AppButton>
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import { watch, onUnmounted } from 'vue'
import { AlertTriangle } from 'lucide-vue-next'
import AppButton from './AppButton.vue'

const props = withDefaults(defineProps<{
  visible: boolean
  title?: string
  message: string
  confirmText?: string
  cancelText?: string
}>(), { title: '确认操作', confirmText: '确认', cancelText: '取消' })

const emit = defineEmits<{
  (e: 'confirm'): void
  (e: 'cancel'): void
}>()

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('cancel')
}

watch(() => props.visible, (v) => {
  if (v) window.addEventListener('keydown', onKeydown)
  else window.removeEventListener('keydown', onKeydown)
}, { immediate: true })

onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>
