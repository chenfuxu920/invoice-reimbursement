<template>
  <section v-if="library.files.length" class="mt-6 card px-4 sm:px-5 py-4 animate-fade-in-up">
    <!-- 头部：标题 + 总量 + 展开/收起 -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-2 min-w-0">
        <span class="w-8 h-8 rounded-lg bg-primary-50 border border-primary-200/70 text-primary-700 flex items-center justify-center shrink-0">
          <AppIcon name="folder" :size="16" />
        </span>
        <div class="min-w-0">
          <h2 class="font-display text-sm font-bold text-slate-800">已收文件</h2>
          <p class="text-xs text-slate-400">
            共 {{ library.files.length }} 个 · {{ formatFileSize(library.totalBytes) }}
            <template v-if="filtered.length !== library.files.length">· 筛出 {{ filtered.length }} 个</template>
          </p>
        </div>
      </div>
      <AppButton variant="ghost" size="sm" @click="expanded = !expanded">
        {{ expanded ? '收起' : '展开' }}
        <AppIcon name="chevron-down" :size="14" :class="['transition-transform', expanded ? 'rotate-180' : '']" />
      </AppButton>
    </div>

    <!-- 筛选：类型 + 解析状态 -->
    <div class="mt-3 flex flex-wrap items-center gap-1.5">
      <button type="button" :class="chipClass(kindFilter === null)" :aria-pressed="kindFilter === null"
              @click="kindFilter = null">
        全部类型<span class="chip-count">{{ library.files.length }}</span>
      </button>
      <button v-for="opt in KIND_OPTIONS" :key="opt.value" type="button"
              :class="chipClass(kindFilter === opt.value)" :aria-pressed="kindFilter === opt.value"
              @click="kindFilter = kindFilter === opt.value ? null : opt.value">
        <AppIcon :name="opt.icon" :size="13" />
        {{ opt.label }}<span class="chip-count">{{ kindCounts[opt.value] ?? 0 }}</span>
      </button>

      <span class="mx-1 h-4 w-px bg-slate-200" aria-hidden="true" />

      <button v-for="opt in STATUS_OPTIONS" :key="opt.value" type="button"
              :class="[chipClass(statusFilter === opt.value), (statusCounts[opt.value] ?? 0) === 0 ? 'opacity-40' : '']"
              :aria-pressed="statusFilter === opt.value"
              :disabled="(statusCounts[opt.value] ?? 0) === 0"
              @click="statusFilter = statusFilter === opt.value ? null : opt.value">
        {{ opt.label }}<span class="chip-count">{{ statusCounts[opt.value] ?? 0 }}</span>
      </button>

      <button v-if="kindFilter || statusFilter" type="button" :class="chipClass(false)"
              @click="kindFilter = null; statusFilter = null">
        <AppIcon name="x" :size="12" />清除筛选
      </button>
    </div>

    <!-- 列表 -->
    <div v-if="expanded" class="mt-3">
      <div v-if="filtered.length === 0" class="py-6 text-center text-xs text-slate-400">
        当前筛选条件下没有文件
      </div>
      <template v-else>
        <!-- 全选栏 -->
        <div class="flex items-center justify-between gap-2 border-b border-slate-100 pb-2">
          <label class="flex items-center gap-2 text-xs text-slate-500 cursor-pointer select-none">
            <input type="checkbox" class="w-4 h-4 accent-primary-600 cursor-pointer"
                   :checked="allSelected" :indeterminate.prop="someSelected && !allSelected"
                   @change="toggleSelectAll" />
            全选
          </label>
          <span v-if="selectedIds.size > 0" class="text-xs text-slate-500">已选 {{ selectedIds.size }} 个</span>
        </div>

        <ul class="divide-y divide-slate-100">
          <li v-for="file in filtered" :key="file.id" class="flex items-center gap-2.5 py-2.5">
            <input type="checkbox" class="w-4 h-4 accent-primary-600 cursor-pointer shrink-0"
                   :checked="selectedIds.has(file.id)" @change="toggleSelect(file.id)" />

            <span class="w-7 h-7 rounded-md flex items-center justify-center shrink-0"
                  :class="file.kind === 'bill' ? 'bg-emerald-50 text-emerald-700' : 'bg-primary-50 text-primary-700'">
              <AppIcon :name="file.kind === 'bill' ? 'table' : 'doc'" :size="14" />
            </span>

            <div class="min-w-0 flex-1">
              <p class="truncate text-sm text-slate-700" :title="file.name">{{ file.name }}</p>
              <p class="text-[11px] text-slate-400">
                {{ formatFileSize(file.size) }} · {{ SOURCE_LABELS[file.source] ?? '其他' }} · {{ formatTime(file.addedAt) }}
                <span v-if="fileState(file.id).error" class="text-rose-500"> · {{ fileState(file.id).error }}</span>
              </p>
            </div>

            <AppBadge :tone="statusTone(fileState(file.id).status)" :dot="fileState(file.id).status !== 'parsed'">
              {{ STATUS_LABELS[fileState(file.id).status] }}
            </AppBadge>

            <AppButton v-if="fileState(file.id).status === 'failed' || fileState(file.id).status === 'pending'"
                       variant="ghost" size="icon" title="重新识别"
                       :disabled="retryingIds.includes(file.id)"
                       @click="retryFile(file)">
              <AppIcon :name="retryingIds.includes(file.id) ? 'spinner' : 'refresh'" :size="14"
                       :class="retryingIds.includes(file.id) ? 'animate-spin' : ''" />
            </AppButton>

            <AppButton variant="ghost" size="icon" title="从文件库删除" @click="askRemove([file.id])">
              <AppIcon name="trash" :size="14" />
            </AppButton>
          </li>
        </ul>

        <!-- 批量操作 -->
        <div v-if="selectedIds.size > 0"
             class="mt-3 flex flex-wrap items-center gap-2 border-t border-dashed border-slate-200 pt-3">
          <AppButton size="sm" variant="primary" :disabled="exporting" @click="exportSelected">
            <AppIcon :name="exporting ? 'spinner' : 'package'" :size="14" :class="exporting ? 'animate-spin' : ''" />
            {{ exporting ? '打包中…' : `导出原始文件（${selectedIds.size}）` }}
          </AppButton>
          <AppButton size="sm" variant="danger" @click="askRemove([...selectedIds])">
            <AppIcon name="trash" :size="14" />删除
          </AppButton>
          <span class="text-[11px] text-slate-400">导出为 zip，Android 走系统分享面板</span>
        </div>
      </template>
    </div>
  </section>

  <ConfirmDialog :visible="removeTarget !== null" title="从文件库删除"
                 :message="removeMessage" confirm-text="删除" @cancel="removeTarget = null" @confirm="doRemove" />
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import AppButton from './ui/AppButton.vue'
import AppIcon from './ui/AppIcon.vue'
import AppBadge from './ui/AppBadge.vue'
import ConfirmDialog from './ui/ConfirmDialog.vue'
import { useLibraryStore } from '../stores/library'
import { parseFiles } from '../composables/parsePipeline'
import { toast } from '../composables/toast'
import {
  SOURCE_LABELS,
  STATUS_LABELS,
  formatFileSize,
  type LibraryFile,
  type LibraryFileKind,
  type LibraryParseStatus,
} from '../types/library'

const library = useLibraryStore()

const expanded = ref(true)
const kindFilter = ref<LibraryFileKind | null>(null)
const statusFilter = ref<LibraryParseStatus | null>(null)
const selectedIds = ref<Set<string>>(new Set())
const exporting = ref(false)
const retryingIds = ref<string[]>([])
const removeTarget = ref<string[] | null>(null)

const KIND_OPTIONS: { value: LibraryFileKind; label: string; icon: 'doc' | 'table' }[] = [
  { value: 'invoice', label: '发票', icon: 'doc' },
  { value: 'bill', label: '账单', icon: 'table' },
]

const STATUS_OPTIONS: { value: LibraryParseStatus; label: string }[] = [
  { value: 'pending', label: '待识别' },
  { value: 'parsed', label: '已识别' },
  { value: 'failed', label: '失败' },
]

const CHIP_BASE =
  'inline-flex items-center gap-1.5 rounded-full px-2.5 py-1.5 text-xs border transition-all duration-200 cursor-pointer select-none active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-400/50 disabled:cursor-not-allowed'
const CHIP_IDLE = 'bg-white text-slate-500 border-slate-200 hover:border-primary-300 hover:text-primary-700'

function chipClass(active: boolean) {
  return [CHIP_BASE, active ? 'bg-primary-600 text-white border-primary-600 font-semibold shadow-glow-sm' : CHIP_IDLE]
}

function fileState(id: string) {
  return library.stateOf(id)
}

function statusTone(status: LibraryParseStatus) {
  switch (status) {
    case 'parsed': return 'success' as const
    case 'failed': return 'danger' as const
    case 'parsing': return 'info' as const
    default: return 'neutral' as const
  }
}

const kindCounts = computed(() => {
  const out: Record<string, number> = {}
  for (const f of library.files) out[f.kind] = (out[f.kind] ?? 0) + 1
  return out
})

const statusCounts = computed(() => {
  const out: Record<string, number> = {}
  for (const f of library.files) {
    const s = library.stateOf(f.id).status
    out[s] = (out[s] ?? 0) + 1
  }
  return out
})

const filtered = computed(() =>
  library.files.filter(f => {
    if (kindFilter.value && f.kind !== kindFilter.value) return false
    if (statusFilter.value && library.stateOf(f.id).status !== statusFilter.value) return false
    return true
  }),
)

const allSelected = computed(
  () => filtered.value.length > 0 && filtered.value.every(f => selectedIds.value.has(f.id)),
)
const someSelected = computed(() => selectedIds.value.size > 0 && !allSelected.value)

function toggleSelect(id: string) {
  const next = new Set(selectedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selectedIds.value = next
}

function toggleSelectAll() {
  if (allSelected.value) {
    selectedIds.value = new Set()
    return
  }
  selectedIds.value = new Set(filtered.value.map(f => f.id))
}

function formatTime(ts: number): string {
  if (!ts) return ''
  const d = new Date(ts)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
}

function stamp(): string {
  const d = new Date()
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}`
}

async function exportSelected() {
  const ids = [...selectedIds.value]
  if (ids.length === 0 || exporting.value) return
  exporting.value = true
  try {
    const result = await library.exportZip(ids, `原始发票文件_${stamp()}.zip`)
    if (result.shared) {
      toast(`已打包 ${result.count} 个文件，请在分享面板里选择保存位置`, 'success')
    } else {
      toast(`已导出 ${result.count} 个文件到 ${result.path}`, 'success')
    }
    selectedIds.value = new Set()
  } catch (e) {
    console.error('[library] 导出失败:', e)
    toast('导出失败: ' + e, 'error')
  } finally {
    exporting.value = false
  }
}

const removeMessage = computed(() => {
  const n = removeTarget.value?.length ?? 0
  return `将从文件库删除 ${n} 个原始文件（磁盘上的副本会一起删掉）。\n已解析出的发票和账单记录不受影响，可以单独删除。`
})

function askRemove(ids: string[]) {
  if (ids.length === 0) return
  removeTarget.value = ids
}

async function doRemove() {
  const ids = removeTarget.value
  removeTarget.value = null
  if (!ids || ids.length === 0) return
  try {
    const n = await library.remove(ids)
    const next = new Set(selectedIds.value)
    for (const id of ids) next.delete(id)
    selectedIds.value = next
    toast(`已删除 ${n} 个文件`, 'success')
  } catch (e) {
    console.error('[library] 删除失败:', e)
    toast('删除失败: ' + e, 'error')
  }
}

async function retryFile(file: LibraryFile) {
  if (retryingIds.value.includes(file.id)) return
  retryingIds.value = [...retryingIds.value, file.id]
  library.setState(file.id, { status: 'parsing', error: undefined })
  try {
    const outcome = await parseFiles([file.path])
    const got = outcome.perFile[file.path]
    const attempts = (library.stateOf(file.id).attempts ?? 0) + 1
    library.setState(file.id, {
      status: got?.status ?? 'failed',
      error: got?.error ?? (got ? undefined : '没有被解析流程覆盖'),
      attempts,
    })
    if (got?.status === 'parsed') {
      toast(`已重新识别：${file.name}`, 'success')
    } else {
      toast(`重新识别失败：${file.name}${got?.error ? `（${got.error}）` : ''}`, 'error')
    }
  } catch (e) {
    library.setState(file.id, { status: 'failed', error: String(e) })
    toast('重新识别失败: ' + e, 'error')
  } finally {
    retryingIds.value = retryingIds.value.filter(id => id !== file.id)
  }
}
</script>

<style scoped>
/* 计数胶囊：跟 CategoryFilterChips 里的视觉保持一致 */
.chip-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0 0.375rem;
  min-width: 1.25rem;
  height: 1rem;
  border-radius: 9999px;
  background: rgb(241 245 249);
  color: rgb(100 116 139);
  font-size: 10px;
  line-height: 1;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
</style>
