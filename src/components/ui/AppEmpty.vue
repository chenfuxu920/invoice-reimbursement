<template>
  <div class="flex flex-col items-center justify-center py-14 text-center">
    <!-- 虚线圆 + 图标：空状态也要有教育意义，不做花哨装饰 -->
    <div class="w-16 h-16 rounded-full border-2 border-dashed border-slate-300 flex items-center justify-center text-slate-400 mb-4">
      <component :is="iconComponent" :size="26" />
    </div>
    <p class="font-display text-base font-bold text-slate-700 mb-1">{{ title }}</p>
    <p class="text-sm text-slate-500 max-w-xs mb-4 leading-relaxed">{{ message }}</p>
    <div>
      <slot />
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Inbox, Link2, Download, Bug, Search, AlertTriangle, Archive } from 'lucide-vue-next'
import type { IconName } from './AppIcon.vue'

const props = withDefaults(defineProps<{ icon?: IconName; title?: string; message: string }>(), { icon: 'alert', title: '' })

const MAP: Record<IconName, unknown> = {
  home: Archive, upload: Inbox, link: Link2, download: Download, debug: Bug,
  eye: Search, doc: Inbox, image: Inbox, table: Inbox, x: Inbox,
  'chevron-down': Search, plus: Search, spinner: Search, check: Inbox, alert: AlertTriangle,
  train: Search, plane: Search, shield: Search, swap: Search, car: Search,
  hotel: Search, meal: Search, toll: Search, clipboard: Inbox,
  trash: Search, refresh: Search, folder: Inbox, package: Inbox,
}

const iconComponent = computed(() => MAP[props.icon] ?? Inbox)
</script>
