/**
 * 移动端文件桥的命令名（与 src-tauri 侧约定）。
 *
 * 集中定义成常量：前端只认这里的名字，改名只改这一处，
 * 方便和 Rust 侧同一份约定对齐；散在各处的字符串最容易对不上。
 */

/// 把文件【字节】交给后端落盘为临时文件，返回后端可读的真实路径。
///
/// 不走路径而是走字节的原因：Android 的选择器只给 content:// URI，Rust 侧 std::fs
/// 打不开；而 WebView 的 <input type="file"> 能直接拿到 File（含文件名与扩展名），
/// 从根上绕过了 URI 与扩展名两件事。桌面端不需要调用。
export const CMD_STAGE_INPUT_FILE_BYTES = 'stage_input_file_bytes'

/// 取 Android 端的导出目录（后端创建好的应用缓存目录），替代前端的 appCacheDir()，
/// 省掉一个前端 path 插件依赖。
export const CMD_GET_EXPORT_DIR = 'get_export_dir'

/// 把后端生成的本地文件发布给用户：Android 走系统分享面板（FileProvider +
/// ACTION_SEND），桌面返回原路径。
export const CMD_PUBLISH_OUTPUT_FILE = 'publish_output_file'

/// Android：拉起系统「选择文件夹」对话框（SAF ACTION_OPEN_DOCUMENT_TREE），
/// 返回目录内被接受的文件在应用缓存里的真实路径。
///
/// 为什么要专门一条命令：Android WebView 不支持 `<input webkitdirectory>`
/// （会退化成普通文件选择器），`plugin-dialog` 与 wry 也都只有文件选择。
/// 实现见 src-tauri/src/platform/android_dir_picker.rs。
export const CMD_PICK_INPUT_DIRECTORY = 'pick_input_directory'

// ---------------------------------------------------------------- 文件库
//
// 「收集」与「解析」解耦：文件先进持久文件库（app_data_dir/library），再按需解析。
// 实现见 src-tauri/src/library.rs。

/// 列出文件库（新的在前）
export const CMD_LIBRARY_LIST = 'library_list'

/// 把一批路径收进文件库（目录会递归展开，内容相同的自动去重）
export const CMD_LIBRARY_ADD = 'library_add'

/// 从文件库删除（连文件本体一起）
export const CMD_LIBRARY_REMOVE = 'library_remove'

/// 批量导出原始文件：打包成 zip 后走分享面板 / 落导出目录
export const CMD_LIBRARY_EXPORT_ZIP = 'library_export_zip'

/// 取走其它 App 分享进来的文件路径（Android；桌面恒为空）
export const CMD_TAKE_SHARED_FILES = 'take_shared_files'

// ---------------------------------------------------------------- 状态持久化
//
// 业务数据整体快照落盘，见 src-tauri/src/state.rs。

/// 读取状态快照（首次启动返回 null）
export const CMD_STATE_LOAD = 'state_load'

/// 保存状态快照（整体覆盖，原子写）
export const CMD_STATE_SAVE = 'state_save'

/// 删除状态快照
export const CMD_STATE_CLEAR = 'state_clear'
