<template>
  <div class="flex items-center gap-1.5">
    <LoadingOverlay :visible="loading" :message="loadingMessage" />
    <AppButton v-if="showLabels" variant="secondary" size="sm" :disabled="disabled || loading" @click="exportFormHtml">
      <AppIcon name="doc" :size="14" />
      报销单 HTML
    </AppButton>
    <AppButton v-else size="icon" title="生成报销单 HTML" aria-label="生成报销单 HTML" :disabled="disabled || loading" @click="exportFormHtml">
      <AppIcon name="doc" :size="16" />
    </AppButton>
    <AppButton v-if="showLabels" variant="secondary" size="sm" :disabled="disabled || loading" @click="exportComparisonImagePdf">
      <AppIcon name="image" :size="14" />
      对照 PDF
    </AppButton>
    <AppButton v-else size="icon" title="生成对照 PDF（含发票图片）" aria-label="生成对照 PDF（含发票图片）" :disabled="disabled || loading" @click="exportComparisonImagePdf">
      <AppIcon name="image" :size="16" />
    </AppButton>
    <AppButton v-if="showLabels" variant="secondary" size="sm" :disabled="disabled || loading" @click="exportFormXlsx">
      <AppIcon name="table" :size="14" />
      报销单 Excel
    </AppButton>
    <AppButton v-else size="icon" title="生成报销单 Excel" aria-label="生成报销单 Excel" :disabled="disabled || loading" @click="exportFormXlsx">
      <AppIcon name="table" :size="16" />
    </AppButton>
    <AppButton v-if="showLabels" variant="secondary" size="sm" :disabled="disabled || loading" @click="exportComparisonXlsx">
      <AppIcon name="clipboard" :size="14" />
      信息对照单
    </AppButton>
    <AppButton v-else size="icon" title="生成完整信息对照单" aria-label="生成完整信息对照单" :disabled="disabled || loading" @click="exportComparisonXlsx">
      <AppIcon name="clipboard" :size="16" />
    </AppButton>
  </div>
</template>

<script setup lang="ts">
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import AppButton from './ui/AppButton.vue'
import AppIcon from './ui/AppIcon.vue'
import LoadingOverlay from './LoadingOverlay.vue'
import { toast } from '../composables/toast'
import { useProfile } from '../composables/profile'
import { isAndroid } from '../composables/platform'
import { androidExportDir, baseName, exportWithSaveDialog, publishOutputFile } from '../composables/exportFile'
import type { MatchResult, Trip } from '../types'

const { profile } = useProfile()

const props = defineProps<{
  matchResults: MatchResult[]
  unmatchedInvoiceIds: string[]
  unmatchedPaymentIds: string[]
  formInfo: {
    name: string
    department: string
    destination: string
    travelStart: string
    travelEnd: string
    companions: number
    hotelLevel: string
  }
  /// 批量导出模式：提供 trips 时，每个文件按趟分别导出到所选目录
  trips?: Trip[]
  disabled?: boolean
  showLabels?: boolean
}>()

const loading = ref(false)
const loadingMessage = ref('')

// 默认文件名：区分出差地与出差时间，如 报销单_上海_20260520-20260522.html
function defaultFileName(prefix: string, ext: string): string {
  const dest = props.formInfo.destination || '未设置'
  const start = (props.formInfo.travelStart || '').replace(/-/g, '')
  const end = (props.formInfo.travelEnd || '').replace(/-/g, '')
  const time = start && end ? `${start}-${end}` : new Date().toISOString().slice(0, 10)
  return `${prefix}_${dest}_${time}.${ext}`
}

function tripFileName(prefix: string, ext: string, trip: Trip): string {
  const dest = trip.destination || '未设置'
  const start = (trip.travelStart || '').replace(/-/g, '')
  const end = (trip.travelEnd || '').replace(/-/g, '')
  const time = start && end ? `${start}-${end}` : new Date().toISOString().slice(0, 10)
  return `${prefix}_${dest}_${time}.${ext}`
}

function invoiceDirFrom(matches: MatchResult[]): string {
  for (const r of matches) {
    if (r.invoice.source.type === 'Pdf' && r.invoice.source.path) {
      return r.invoice.source.path.split(/[\\/]/).slice(0, -1).join('/')
    }
  }
  return ''
}

/// 批量模式：每趟导出一个单独文件。
/// 桌面 = 选一个目录后逐趟写入；Android 没有目录选择，改为逐趟写进应用缓存目录再逐个交给系统分享。
async function exportEachTrip(
  fn: (trip: Trip, dir: string) => Promise<string>,
  message: string,
) {
  if (!props.trips || props.trips.length === 0) return
  loadingMessage.value = message
  try {
    if (!isAndroid) {
      // 先让用户选目录：此时不开遮罩，否则会挡住系统对话框
      const { open } = await import('@tauri-apps/plugin-dialog')
      const dir = await open({ directory: true })
      if (typeof dir !== 'string') return
      loading.value = true
      for (const trip of props.trips) {
        await fn(trip, dir)
      }
      toast(`已导出 ${props.trips.length} 个文件到：${dir}`, 'success', {
        label: '打开文件夹',
        onClick: () => {
          invoke('open_file_with_system', { filePath: dir }).catch(e => {
            console.error('打开文件夹失败:', e)
            toast('打开文件夹失败: ' + e, 'error')
          })
        },
      })
      return
    }
    const dir = await androidExportDir()
    loading.value = true
    let done = 0
    for (const trip of props.trips) {
      const out = await fn(trip, dir)
      // 逐个交给系统：一次弹一个分享/保存面板，用户按顺序处理
      await publishOutputFile(out, baseName(out))
      done++
    }
    toast(`已导出 ${done} 个文件，请在系统面板中逐个保存`, 'success')
  } catch (e) {
    console.error('生成失败:', e)
    toast('生成失败: ' + e, 'error')
  } finally {
    loading.value = false
  }
}

function formArgs(trip: Trip) {
  return {
    matchResults: trip.matches,
    name: profile.value.name,
    department: profile.value.department,
    destination: trip.destination,
    travelStart: trip.travelStart,
    travelEnd: trip.travelEnd,
    companions: profile.value.companions,
    hotelLevel: trip.hotelLevel,
  }
}

async function exportFormHtml() {
  if (props.trips?.length) {
    await exportEachTrip(async (trip, dir) => {
      const outputPath = `${dir}/${tripFileName('报销单', 'html', trip)}`
      await invoke('generate_reimbursement_html', { ...formArgs(trip), outputPath })
      return outputPath
    }, '正在生成报销单...')
    return
  }
  loading.value = true
  loadingMessage.value = '正在生成报销单...'
  try {
    const outcome = await exportWithSaveDialog({
      fileName: defaultFileName('报销单', 'html'),
      filters: [{ name: 'HTML', extensions: ['html'] }],
      run: async (outputPath) => {
        await invoke('generate_reimbursement_html', {
          matchResults: props.matchResults,
          name: props.formInfo.name,
          department: props.formInfo.department,
          destination: props.formInfo.destination,
          travelStart: props.formInfo.travelStart,
          travelEnd: props.formInfo.travelEnd,
          companions: props.formInfo.companions,
          hotelLevel: props.formInfo.hotelLevel,
          outputPath
        })
      },
    })
    if (outcome === 'cancelled') return
    toast(outcome === 'shared' ? '报销单 HTML 已生成，已保存到应用导出目录' : '报销单 HTML 已生成！', 'success')
  } catch (e) {
    console.error('生成失败:', e)
    toast('生成失败: ' + e, 'error')
  } finally {
    loading.value = false
  }
}

async function exportComparisonImagePdf() {
  if (props.trips?.length) {
    await exportEachTrip(async (trip, dir) => {
      const outputPath = `${dir}/${tripFileName('对照表含图片', 'pdf', trip)}`
      await invoke('generate_comparison_image_pdf', {
        matchResults: trip.matches,
        invoiceDir: invoiceDirFrom(trip.matches),
        outputPath,
        destination: trip.destination || null,
      })
      return outputPath
    }, '正在生成对照单...')
    return
  }
  loading.value = true
  loadingMessage.value = '正在生成对照单...'
  try {
    const outcome = await exportWithSaveDialog({
      fileName: defaultFileName('对照表含图片', 'pdf'),
      filters: [{ name: 'PDF', extensions: ['pdf'] }],
      run: async (outputPath) => {
        await invoke('generate_comparison_image_pdf', {
          matchResults: props.matchResults,
          invoiceDir: invoiceDirFrom(props.matchResults),
          outputPath,
          destination: props.formInfo.destination || null,
        })
      },
    })
    if (outcome === 'cancelled') return
    toast(outcome === 'shared' ? '对照 PDF 已生成，已保存到应用导出目录' : '对照 PDF（含发票图片）已生成！', 'success')
  } catch (e) {
    console.error('生成失败:', e)
    toast('生成失败: ' + e, 'error')
  } finally {
    loading.value = false
  }
}

async function exportFormXlsx() {
  if (props.trips?.length) {
    await exportEachTrip(async (trip, dir) => {
      const outputPath = `${dir}/${tripFileName('报销单', 'xlsx', trip)}`
      await invoke('generate_reimbursement_xlsx', { ...formArgs(trip), outputPath })
      return outputPath
    }, '正在生成 Excel 报销单...')
    return
  }
  loading.value = true
  loadingMessage.value = '正在生成 Excel 报销单...'
  try {
    const outcome = await exportWithSaveDialog({
      fileName: defaultFileName('报销单', 'xlsx'),
      filters: [{ name: 'Excel', extensions: ['xlsx'] }],
      run: async (outputPath) => {
        await invoke('generate_reimbursement_xlsx', {
          matchResults: props.matchResults,
          name: props.formInfo.name,
          department: props.formInfo.department,
          destination: props.formInfo.destination,
          travelStart: props.formInfo.travelStart,
          travelEnd: props.formInfo.travelEnd,
          companions: props.formInfo.companions,
          hotelLevel: props.formInfo.hotelLevel,
          outputPath
        })
      },
    })
    if (outcome === 'cancelled') return
    toast(outcome === 'shared' ? '报销单 Excel 已生成，已保存到应用导出目录' : '报销单 Excel 已生成！', 'success')
  } catch (e) {
    console.error('生成失败:', e)
    toast('生成失败: ' + e, 'error')
  } finally {
    loading.value = false
  }
}

async function exportComparisonXlsx() {
  if (props.trips?.length) {
    await exportEachTrip(async (trip, dir) => {
      const outputPath = `${dir}/${tripFileName('信息对照单', 'xlsx', trip)}`
      await invoke('generate_comparison_xlsx', {
        matchResults: trip.matches,
        outputPath,
      })
      return outputPath
    }, '正在生成完整信息对照单...')
    return
  }
  loading.value = true
  loadingMessage.value = '正在生成完整信息对照单...'
  try {
    const outcome = await exportWithSaveDialog({
      fileName: defaultFileName('信息对照单', 'xlsx'),
      filters: [{ name: 'Excel', extensions: ['xlsx'] }],
      run: async (outputPath) => {
        await invoke('generate_comparison_xlsx', {
          matchResults: props.matchResults,
          outputPath
        })
      },
    })
    if (outcome === 'cancelled') return
    toast(outcome === 'shared' ? '完整信息对照单已生成，已保存到应用导出目录' : '完整信息对照单已生成！', 'success')
  } catch (e) {
    console.error('生成失败:', e)
    toast('生成失败: ' + e, 'error')
  } finally {
    loading.value = false
  }
}
</script>
