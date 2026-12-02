/**
 * 文件库（收集箱里的「原始文件」）的类型定义。
 *
 * 语汇区分：
 * - **文件（LibraryFile）**：用户收进来的原始 PDF / 图片 / Excel，后端持久化在
 *   `app_data_dir/library`，字段由 Rust 维护（见 src-tauri/src/library.rs）。
 * - **文件状态（LibraryFileState）**：这个文件解析得怎么样了 —— 业务状态，前端维护、
 *   随状态快照落盘。两者分开是因为「删了文件」和「解析失败」是两件事。
 */

/** 文件大类：按扩展名初判，前端可再修正 */
export type LibraryFileKind = 'invoice' | 'bill'

/** 文件怎么进来的 */
export type LibraryFileSource = 'share' | 'picker' | 'directory' | 'drop' | 'unknown'

/** 解析状态 */
export type LibraryParseStatus = 'pending' | 'parsing' | 'parsed' | 'failed'

/** 后端文件库中的一份原始文件（对应 Rust `LibraryFile`） */
export interface LibraryFile {
  /** 稳定 id，等于内容哈希 —— 天然去重 */
  id: string
  /** 原文件名 */
  name: string
  /** 文件本体绝对路径（后端可读） */
  path: string
  /** 字节数 */
  size: number
  /** 内容哈希 */
  hash: string
  kind: LibraryFileKind
  /** 入库时间（毫秒时间戳） */
  addedAt: number
  source: LibraryFileSource
}

/** 文件维度的解析状态（前端维护，随状态快照持久化） */
export interface LibraryFileState {
  status: LibraryParseStatus
  /** 失败原因（status === 'failed' 时） */
  error?: string
  /** 解析出的发票 id（多条的情况：一份行程单可能拆出多条行程） */
  invoiceIds?: string[]
  /** 解析出的账单记录 id */
  paymentIds?: string[]
  /** 已尝试过几次解析，用于 UI 区分「还没试过」和「重试过仍失败」 */
  attempts?: number
}

/** `library_add` 的返回（对应 Rust `AddResult`） */
export interface LibraryAddResult {
  added: LibraryFile[]
  existing: LibraryFile[]
  skipped: string[]
}

/** `library_export_zip` 的返回（对应 Rust `LibraryExportResult`） */
export interface LibraryExportResult {
  path: string
  count: number
  /** Android 是否已弹分享面板；桌面为 false，path 就是最终位置 */
  shared: boolean
}

/**
 * 行程素材打包的一个条目（对应 Rust `MaterialEntry`）。
 *
 * `path` 是已知绝对路径，可能已经失效（Android 缓存中转、用户挪动过文件）；
 * 失效时后端会按 `name` 在文件库里找回本体，所以两者都要给。
 */
export interface MaterialEntry {
  /** 已知绝对路径，可为空（只有文件名的场景：行程单） */
  path?: string
  /** 文件名：zip 内条目名，也是按名回查文件库的依据 */
  name: string
  /** zip 内子目录：发票 / 行程单 / 水单 / 账单 */
  folder: string
}

/** `export_trip_materials` 的返回（对应 Rust `TripMaterialsExportResult`） */
export interface TripMaterialsExportResult {
  /** zip 绝对路径 */
  path: string
  /** 实际打包的文件数 */
  count: number
  /** 没找到原件的条目（中文说明），空数组表示全部打包成功 */
  missing: string[]
  /** Android 是否已弹分享面板；桌面为 false，path 就是用户选的位置 */
  shared: boolean
}

/** 来源的中文标签（UI 展示用） */
export const SOURCE_LABELS: Record<LibraryFileSource, string> = {
  share: '分享',
  picker: '选择文件',
  directory: '文件夹',
  drop: '拖拽',
  unknown: '其他',
}

/** 解析状态的中文标签 */
export const STATUS_LABELS: Record<LibraryParseStatus, string> = {
  pending: '待识别',
  parsing: '识别中',
  parsed: '已识别',
  failed: '识别失败',
}

/** 字节数的可读表示 */
export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}
