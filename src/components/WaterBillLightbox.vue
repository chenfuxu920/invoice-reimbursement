<template>
  <Teleport to="body">
    <Transition name="lightbox">
      <div v-if="visible && pages.length" ref="overlayRef" tabindex="-1"
           class="fixed inset-0 z-[70] bg-slate-950/95 select-none touch-none focus:outline-none"
           role="dialog" aria-modal="true" :aria-label="`${title} 放大查看`"
           @pointerdown="handlePointerDown" @pointermove="handlePointerMove"
           @pointerup="handlePointerUp" @pointercancel="handlePointerUp"
           @wheel.prevent="handleWheel">
        <!-- 工具栏：标题 + 缩放控制 + 关闭 -->
        <div class="absolute top-0 inset-x-0 z-10 flex items-center justify-between gap-3 px-4 py-3 bg-gradient-to-b from-slate-950/90 to-transparent"
             @pointerdown.stop>
          <div class="flex items-center gap-3 min-w-0">
            <span class="text-sm text-slate-200 truncate max-w-[38vw]" :title="title">{{ title }}</span>
            <span v-if="pages.length > 1" class="text-xs text-slate-400 tabular-nums shrink-0">
              第 {{ page + 1 }} / {{ pages.length }} 页
            </span>
          </div>
          <div class="flex items-center gap-1 shrink-0">
            <button type="button" class="lb-btn" title="缩小（-）" aria-label="缩小" @click="zoomAt(zoom / ZOOM_STEP)">
              <ZoomOut :size="17" />
            </button>
            <button type="button" class="lb-btn w-14 text-xs tabular-nums" title="重置为适应窗口（0）"
                    aria-label="重置缩放" @click="resetZoom">
              {{ Math.round(zoom * 100) }}%
            </button>
            <button type="button" class="lb-btn" title="放大（+）" aria-label="放大" @click="zoomAt(zoom * ZOOM_STEP)">
              <ZoomIn :size="17" />
            </button>
            <button type="button" class="lb-btn" title="适应窗口（0）" aria-label="适应窗口" @click="resetZoom">
              <Scan :size="17" />
            </button>
            <span class="w-px h-5 bg-white/15 mx-1" aria-hidden="true"></span>
            <button type="button" class="lb-btn" title="关闭（Esc）" aria-label="关闭" @click="emit('close')">
              <X :size="18" />
            </button>
          </div>
        </div>

        <!-- 图片舞台 -->
        <div class="absolute inset-0 p-4 pt-16 pb-11">
          <div ref="frameRef" class="w-full h-full flex items-center justify-center overflow-hidden">
            <img v-if="!imgError" :key="page" :src="pages[page]" :alt="`${title} 第 ${page + 1} 页`"
                 class="lb-img max-w-full max-h-full" :class="{ 'lb-dragging': dragging }"
                 :style="imgStyle" draggable="false"
                 @load="handleLoad" @error="imgError = true" @dblclick="handleDoubleClick" />
            <div v-else class="text-sm text-slate-400">该页无法显示</div>
            <div v-if="!loaded && !imgError"
                 class="absolute inset-0 flex items-center justify-center pointer-events-none">
              <Loader2 class="animate-spin text-slate-400" :size="22" />
            </div>
          </div>
        </div>

        <!-- 多页翻页 -->
        <template v-if="pages.length > 1">
          <button type="button"
                  class="absolute left-3 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/20 text-slate-200 flex items-center justify-center transition-colors"
                  aria-label="上一页" title="上一页（←）" @pointerdown.stop @click="goPage(-1)">
            <ChevronLeft :size="22" />
          </button>
          <button type="button"
                  class="absolute right-3 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/20 text-slate-200 flex items-center justify-center transition-colors"
                  aria-label="下一页" title="下一页（→）" @pointerdown.stop @click="goPage(1)">
            <ChevronRight :size="22" />
          </button>
        </template>

        <!-- 底部操作提示 -->
        <div class="absolute bottom-0 inset-x-0 flex items-center justify-center pb-3 pointer-events-none">
          <span class="text-[11px] text-slate-400">
            滚轮缩放 · 拖拽平移 · 双击放大<template v-if="pages.length > 1"> · ← → 翻页</template> · Esc 关闭
          </span>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick, onBeforeUnmount } from 'vue'
import { X, ZoomIn, ZoomOut, Scan, ChevronLeft, ChevronRight, Loader2 } from 'lucide-vue-next'

const props = defineProps<{
  visible: boolean
  pages: string[]
  title: string
  /// 打开时定位到的页码
  initialPage?: number
}>()
const emit = defineEmits<{ (e: 'close'): void }>()

const ZOOM_STEP = 1.5
const MAX_ZOOM = 8

const overlayRef = ref<HTMLElement | null>(null)
const frameRef = ref<HTMLElement | null>(null)

const zoom = ref(1)
const tx = ref(0)
const ty = ref(0)
const page = ref(0)
const dragging = ref(false)
const loaded = ref(false)
const imgError = ref(false)
/// 图片在 100%（适应窗口）时的布局尺寸，用于约束平移范围
const fitW = ref(0)
const fitH = ref(0)

let startClientX = 0
let startClientY = 0
let startTx = 0
let startTy = 0
let moved = false
let downOnOverlay = false

const imgStyle = computed(() => ({
  transform: `translate(${tx.value}px, ${ty.value}px) scale(${zoom.value})`,
}))

/// 平移约束：放大后图片边缘不越过可视区中心，适应窗口时不许平移
function constrain() {
  const frame = frameRef.value
  if (!frame || !fitW.value) return
  const maxX = Math.max(0, (fitW.value * zoom.value - frame.clientWidth) / 2)
  const maxY = Math.max(0, (fitH.value * zoom.value - frame.clientHeight) / 2)
  tx.value = Math.min(maxX, Math.max(-maxX, tx.value))
  ty.value = Math.min(maxY, Math.max(-maxY, ty.value))
}

/// 缩放到指定倍率；给定光标坐标时以光标为不动点，否则以画面中心为不动点
function zoomAt(next: number, cx?: number, cy?: number) {
  const overlay = overlayRef.value
  if (!overlay) return
  const target = Math.min(MAX_ZOOM, Math.max(1, next))
  if (target === zoom.value) {
    constrain()
    return
  }
  const k = target / zoom.value
  if (cx !== undefined && cy !== undefined) {
    const rect = overlay.getBoundingClientRect()
    const dx = cx - (rect.left + rect.width / 2)
    const dy = cy - (rect.top + rect.height / 2)
    tx.value = dx * (1 - k) + tx.value * k
    ty.value = dy * (1 - k) + ty.value * k
  } else {
    tx.value *= k
    ty.value *= k
  }
  zoom.value = target
  constrain()
}

function resetZoom() {
  zoom.value = 1
  tx.value = 0
  ty.value = 0
}

function goPage(delta: number) {
  const total = props.pages.length
  if (total < 2) return
  page.value = (page.value + delta + total) % total
  loaded.value = false
  imgError.value = false
}

function handleLoad(e: Event) {
  const img = e.target as HTMLImageElement
  fitW.value = img.offsetWidth
  fitH.value = img.offsetHeight
  loaded.value = true
  constrain()
}

function handleDoubleClick(e: MouseEvent) {
  if (zoom.value > 1) resetZoom()
  else zoomAt(2, e.clientX, e.clientY)
}

function handleWheel(e: WheelEvent) {
  zoomAt(Math.pow(1.0015, -e.deltaY) * zoom.value, e.clientX, e.clientY)
}

function handlePointerDown(e: PointerEvent) {
  if (e.button !== 0) return
  dragging.value = true
  moved = false
  // 按下处是否为暗背景（pointer capture 会让 pointerup 的 target 失真，这里先记下来）
  downOnOverlay = e.target === overlayRef.value
  startClientX = e.clientX
  startClientY = e.clientY
  startTx = tx.value
  startTy = ty.value
  ;(e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId)
}

function handlePointerMove(e: PointerEvent) {
  if (!dragging.value) return
  const dx = e.clientX - startClientX
  const dy = e.clientY - startClientY
  if (Math.abs(dx) > 4 || Math.abs(dy) > 4) moved = true
  tx.value = startTx + dx
  ty.value = startTy + dy
  constrain()
}

function handlePointerUp(e: PointerEvent) {
  if (!dragging.value) return
  dragging.value = false
  ;(e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId)
  // 未拖动且起点在暗背景上 = 关闭；点在图片/工具栏上不动
  if (!moved && downOnOverlay) emit('close')
}

function handleKeydown(e: KeyboardEvent) {
  if (!props.visible) return
  if (e.key === 'Escape') {
    e.preventDefault()
    emit('close')
  } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
    e.preventDefault()
    goPage(-1)
  } else if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
    e.preventDefault()
    goPage(1)
  } else if (e.key === '+' || e.key === '=') {
    e.preventDefault()
    zoomAt(zoom.value * ZOOM_STEP)
  } else if (e.key === '-') {
    e.preventDefault()
    zoomAt(zoom.value / ZOOM_STEP)
  } else if (e.key === '0') {
    e.preventDefault()
    resetZoom()
  }
}

function handleResize() {
  if (props.visible) constrain()
}

watch(() => props.visible, async v => {
  if (v) {
    zoom.value = 1
    tx.value = 0
    ty.value = 0
    page.value = Math.min(Math.max(props.initialPage ?? 0, 0), Math.max(props.pages.length - 1, 0))
    dragging.value = false
    loaded.value = false
    imgError.value = false
    fitW.value = 0
    fitH.value = 0
    window.addEventListener('keydown', handleKeydown)
    window.addEventListener('resize', handleResize)
    await nextTick()
    overlayRef.value?.focus()
  } else {
    window.removeEventListener('keydown', handleKeydown)
    window.removeEventListener('resize', handleResize)
  }
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeydown)
  window.removeEventListener('resize', handleResize)
})
</script>

<style scoped>
.lb-btn {
  height: 2.25rem;
  min-width: 2.25rem;
  padding-inline: 0.375rem;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 0.5rem;
  color: rgb(203 213 225);
  transition: background-color 0.15s ease, color 0.15s ease;
}
.lb-btn:hover {
  background: rgb(255 255 255 / 0.1);
  color: #fff;
}
.lb-btn:focus-visible {
  outline: 2px solid rgb(129 140 248);
  outline-offset: 1px;
}

.lb-img {
  transform-origin: center center;
  transition: transform 0.15s cubic-bezier(0.22, 1, 0.36, 1);
  cursor: grab;
  user-select: none;
  -webkit-user-drag: none;
}
.lb-dragging {
  transition: none;
  cursor: grabbing;
}

.lightbox-enter-active,
.lightbox-leave-active {
  transition: opacity 0.18s ease-out;
}
.lightbox-enter-from,
.lightbox-leave-to {
  opacity: 0;
}
</style>
