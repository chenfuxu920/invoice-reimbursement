import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type {
  LibraryAddResult,
  LibraryExportResult,
  LibraryFile,
  LibraryFileSource,
  LibraryFileState,
} from '../types/library'

/**
 * 文件库（收集箱的「原始文件」维度）。
 *
 * ## 数据归属
 *
 * - `files` 是**后端**的镜像：权威数据在 `app_data_dir/library/index.json`，
 *   每次启动 / 需要最新状态时调 `refresh()` 从后端拉。前端不持久化它。
 * - `fileStates` 是**前端**的业务状态：这个文件识别得怎么样、产出了哪些发票/账单。
 *   它跟着状态快照（`state.json`）一起持久化。
 *
 * 分开的原因是「删了文件」和「识别失败」是两件事：文件没了，状态也就没意义；
 * 但识别失败的文件仍然在库里，用户可以重试或导出。
 */
export const useLibraryStore = defineStore('library', () => {
  /** 文件库里的原始文件（新的在前） */
  const files = ref<LibraryFile[]>([])
  /** 逐文件的解析状态，键是文件 id（= 内容哈希） */
  const fileStates = ref<Record<string, LibraryFileState>>({})
  const loading = ref(false)
  const lastError = ref<string | null>(null)

  const totalCount = computed(() => files.value.length)
  const totalBytes = computed(() => files.value.reduce((sum, f) => sum + (f.size || 0), 0))

  /** 某个文件的解析状态（没记录过就当「待识别」） */
  function stateOf(id: string): LibraryFileState {
    return fileStates.value[id] ?? { status: 'pending', attempts: 0 }
  }

  /** 更新某个文件的状态（部分字段合并） */
  function setState(id: string, patch: Partial<LibraryFileState>) {
    const prev = stateOf(id)
    fileStates.value[id] = { ...prev, ...patch }
  }

  /**
   * 从后端重新拉文件列表，并清理已经不存在文件的孤儿状态。
   *
   * 清理是必要的：用户在系统设置里清过应用数据、或文件被外部删掉时，
   * `state.json` 里还留着这些 id 的状态，不清会越积越多。
   */
  async function refresh(): Promise<LibraryFile[]> {
    loading.value = true
    lastError.value = null
    try {
      const list = await invoke<LibraryFile[]>('library_list')
      files.value = list
      const alive = new Set(list.map(f => f.id))
      for (const id of Object.keys(fileStates.value)) {
        if (!alive.has(id)) delete fileStates.value[id]
      }
      return list
    } catch (e) {
      lastError.value = String(e)
      console.error('[library] 读取文件库失败:', e)
      return []
    } finally {
      loading.value = false
    }
  }

  /**
   * 把一批路径收进文件库（目录会由后端递归展开）。
   *
   * 内容相同的文件不会重复入库 —— 后端按内容哈希去重，`existing` 里返回已有的那条。
   */
  async function add(paths: string[], source: LibraryFileSource = 'unknown'): Promise<LibraryAddResult> {
    const result = await invoke<LibraryAddResult>('library_add', { paths, source })
    if (result.added.length > 0) {
      // 后端 list 按入库时间倒序，这里同样让最新的排前面
      files.value = [...result.added, ...files.value]
      for (const f of result.added) {
        if (!fileStates.value[f.id]) {
          fileStates.value[f.id] = { status: 'pending', attempts: 0 }
        }
      }
    }
    return result
  }

  /** 从文件库删除（连文件本体一起），并清掉对应的解析状态 */
  async function remove(ids: string[]): Promise<number> {
    const removed = await invoke<number>('library_remove', { ids })
    const drop = new Set(ids)
    files.value = files.value.filter(f => !drop.has(f.id))
    for (const id of ids) delete fileStates.value[id]
    return removed
  }

  /** 把选中的原始文件打包成 zip 并发布（Android 弹分享面板，桌面落导出目录） */
  async function exportZip(ids: string[], zipName: string): Promise<LibraryExportResult> {
    return invoke<LibraryExportResult>('library_export_zip', { ids, zipName })
  }

  /** 清空（配合「清空全部」使用；后端文件由 remove 逐个删） */
  function reset() {
    files.value = []
    fileStates.value = {}
    lastError.value = null
  }

  return {
    files,
    fileStates,
    loading,
    lastError,
    totalCount,
    totalBytes,
    stateOf,
    setState,
    refresh,
    add,
    remove,
    exportZip,
    reset,
  }
})
