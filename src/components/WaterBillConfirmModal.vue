<template>
  <Teleport to="body">
    <div v-if="visible" class="fixed inset-0 bg-slate-900/40 z-[60] flex items-center justify-center p-4"
         @click.self="$emit('cancel')">
      <div class="bg-white/95 rounded-2xl shadow-card-lg animate-scale-in w-[660px] max-w-full max-h-[85vh] flex flex-col">
        <div class="flex items-center justify-between px-5 py-4 border-b border-slate-100 shrink-0">
          <div class="flex items-center gap-2">
            <h2 class="text-base font-semibold text-slate-800">确认水单文件</h2>
            <span v-if="readyCount" class="chip bg-primary-50 text-primary-700 border border-primary-200/70">{{ readyCount }} 份</span>
          </div>
          <button class="text-slate-400 hover:text-slate-600" aria-label="关闭" @click="$emit('cancel')">
            <X :size="16" />
          </button>
        </div>

        <p class="px-5 pt-4 text-sm text-slate-500">
          请核对下面的预览。确认后水单会保存到该发票，并在对照单里插到这张发票之后。
        </p>

        <div class="flex-1 overflow-auto px-5 py-4">
          <div v-if="!files.length" class="text-center py-10 text-slate-400">没有待确认的文件</div>

          <div v-for="f in files" :key="f.path" class="mb-5 last:mb-0">
            <div class="flex items-center justify-between gap-2 mb-2">
              <span class="text-sm font-medium text-slate-700 truncate" :title="f.name">{{ f.name }}</span>
              <span v-if="f.status === 'loading'" class="text-xs text-slate-400 shrink-0">渲染中…</span>
              <span v-else-if="f.status === 'ready'" class="text-xs text-slate-400 shrink-0">{{ f.pages.length }} 页</span>
            </div>

            <div v-if="f.status === 'loading'" class="rounded-xl border border-slate-200 bg-slate-50 h-28 flex items-center justify-center gap-2 text-sm text-slate-400">
              <Loader2 class="animate-spin" :size="15" />
              正在生成预览…
            </div>

            <div v-else-if="f.status === 'error'" class="rounded-xl border border-rose-200 bg-rose-50 px-3 py-2.5 text-sm text-rose-600">
              无法预览该文件：{{ f.error }}
              <span class="block text-xs text-rose-500 mt-0.5">确认添加时会跳过它，可「重新选择」换一个文件。</span>
            </div>

            <div v-else class="grid grid-cols-3 gap-2">
              <figure v-for="(page, i) in f.pages" :key="i" class="relative border rounded-lg overflow-hidden bg-slate-100">
                <img :src="page" :alt="`${f.name} 第 ${i + 1} 页`" class="w-full h-28 object-contain" />
                <figcaption v-if="f.pages.length > 1"
                            class="absolute bottom-0 inset-x-0 text-[11px] text-center text-slate-600 bg-white/85 py-0.5">
                  第 {{ i + 1 }} / {{ f.pages.length }} 页
                </figcaption>
              </figure>
            </div>
          </div>
        </div>

        <div class="px-5 py-3 border-t border-slate-100 flex items-center justify-between gap-2 shrink-0">
          <p class="text-xs text-amber-600" role="status">
            <span v-if="errorCount">{{ errorCount }} 份文件预览失败，将不会添加</span>
          </p>
          <div class="flex gap-2 ml-auto">
            <AppButton @click="$emit('reselect')">重新选择</AppButton>
            <AppButton @click="$emit('cancel')">取消</AppButton>
            <AppButton variant="primary" :disabled="readyCount === 0" @click="$emit('confirm', readyPaths(files))">
              确认添加 {{ readyCount }} 份
            </AppButton>
          </div>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { X, Loader2 } from 'lucide-vue-next'
import AppButton from './ui/AppButton.vue'
import { readyPaths, type WaterBillPreview } from '../composables/useWaterBill'

const props = defineProps<{ visible: boolean; files: WaterBillPreview[] }>()
defineEmits<{
  (e: 'confirm', paths: string[]): void
  (e: 'cancel'): void
  (e: 'reselect'): void
}>()

const readyCount = computed(() => props.files.filter(f => f.status === 'ready').length)
const errorCount = computed(() => props.files.filter(f => f.status === 'error').length)
</script>
