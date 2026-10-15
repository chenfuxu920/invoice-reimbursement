<template>
  <Teleport to="body">
    <Transition name="fade">
      <div
        v-if="visible"
        class="fixed inset-0 z-50 flex items-center justify-center bg-slate-900/40"
      >
        <div class="relative overflow-hidden rounded-[10px] bg-[#fffdf7] border border-slate-200 shadow-card-lg px-10 py-9 flex flex-col items-center gap-5 min-w-[240px] animate-scale-in">
          <span class="w-14 h-14 rounded-lg bg-primary-700 shadow-glow-sm flex items-center justify-center -rotate-3">
            <Loader2 class="animate-spin text-[#fdf9f3]" :size="26" />
          </span>
          <p class="text-slate-600 text-sm animate-pulse-soft">{{ message }}</p>
          <div v-if="progress !== undefined" class="w-56 h-1.5 rounded-full bg-slate-100 overflow-hidden">
            <div class="h-full rounded-full bg-primary-600 transition-all duration-300" :style="{ width: progress + '%' }" />
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import { Loader2 } from 'lucide-vue-next'

withDefaults(defineProps<{
  visible: boolean
  message?: string
  progress?: number
}>(), {
  message: '处理中...'
})
</script>

<style scoped>
.fade-enter-active, .fade-leave-active {
  transition: opacity 0.3s ease;
}
.fade-enter-from, .fade-leave-to {
  opacity: 0;
}
</style>
