package com.invoice_reimbursement.app

import android.app.Activity
import android.content.ContentResolver
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.provider.DocumentsContract
import androidx.annotation.Keep
import java.io.File
import java.lang.ref.WeakReference
import java.security.MessageDigest
import java.util.UUID

/**
 * 安卓端的「选择文件夹」桥。
 *
 * ## 为什么必须自己实现
 *
 * 上游三条路都不支持目录：
 * - `<input type="file" webkitdirectory>`：Android WebView 会**退化成普通文件选择器**
 *   （实测弹出的是文件列表 PickActivity，没有「使用此文件夹」按钮）；
 * - `tauri-plugin-dialog`：Android 实现只发 `ACTION_GET_CONTENT`，源码里还留着
 *   `// TODO: ACTION_OPEN_DOCUMENT ??`，没有目录模式；
 * - wry 的 `onShowFileChooser`：同样只走 `createIntent()`（文件）。
 *
 * 所以走 Android 标准的 Storage Access Framework：
 * `ACTION_OPEN_DOCUMENT_TREE` 选中一棵目录树 → 递归遍历 → 把符合扩展名的文件
 * **复制到应用缓存目录** → 回调 Rust 真实路径数组。
 *
 * ## 为什么是「复制」而不是把 content:// 交给 Rust
 *
 * `content://` 树只有 Java 侧能读（DocumentsContract / DocumentFile），而 Rust 以及
 * 下游的 pdfplumber / calamine / OCR 都只认文件系统路径。复制到 `cacheDir/imports/`
 * 之后，后续链路与桌面版完全一致 —— 同一个 `handleInvoiceFiles`，不需要任何平台分支。
 *
 * ## 缓存不会无限累积
 *
 * 早期版本用 `UUID.randomUUID() + 原名` 命名，**每导入一次就多一份副本**，反复导入
 * 同一文件夹会让缓存翻倍。现在的布局是：
 *
 * ```
 * cacheDir/imports/<sha256 前 16 位>/<原文件名>
 * ```
 *
 * 三件事同时解决：
 * 1. **按内容去重** —— 目录名是文件内容的 SHA-256，同一份文件（哪怕改名、复制到别处）
 *    落在同一个目录下，目标已存在就直接复用、不再拷贝；
 * 2. **文件名保持原样** —— 后端用 `Path::file_name()` 取末段当展示名，多一层 hash
 *    目录不影响 UI，不会出现 `a1b2c3d4_发票.pdf` 这种丑名字；
 * 3. **跨会话清理** —— 前端 store 不持久化（重启即清空），所以进程首次 [init] 时把
 *    上次会话的副本整个删掉，生命周期与 store 对齐。
 *
 * 进程内多次「全局导入」是增量的：先前导入的文件仍被前端 store 引用（导出、重解析还要
 * 读），所以**不能**每次 pick 前清空，只能靠内容去重。
 *
 * ## 为什么用 DocumentsContract 而不是 androidx.documentfile
 *
 * Tauri 的 Android 模板没有引入 `androidx.documentfile:documentfile`。用 framework 自带的
 * `DocumentsContract` + `ContentResolver.query` 递归即可，零额外依赖，也不用改
 * `gen/android/app/build.gradle.kts`（那是生成物）。
 *
 * ## 与 MainActivity 的约定
 *
 * `MainActivity` 负责用 `registerForActivityResult(OpenDocumentTree())` 建 launcher
 * （必须在 onCreate 之前注册），在 onCreate 里调 [init] 把 launcher 交给本对象；
 * Rust 调用 [requestPick] 拉起选择器，结果经 [handleResult] 回到这里。
 */
@Keep
object DirPicker {
    /** 只收这些扩展名，其余（缩略图、desktop.ini 之类）直接跳过 */
    private val ALLOWED_EXT = setOf(
        "pdf", "ofd", "xml",
        "xlsx", "xls", "csv",
        "jpg", "jpeg", "png", "bmp", "tif", "tiff", "webp",
    )

    /** 递归深度上限，防止误选根目录时卡死 */
    private const val MAX_DEPTH = 6

    /** 单次最多收这么多文件，避免一次导入过多把耗时/内存打爆 */
    private const val MAX_FILES = 500

    /** 单次导入写入缓存的总字节上限（去重命中的文件不重复计入），防止误选大目录把缓存打爆 */
    private const val MAX_TOTAL_BYTES = 512L * 1024 * 1024

    /** 缓存根目录名（`cacheDir/imports`） */
    private const val IMPORT_DIR_NAME = "imports"

    /** 内容哈希取前多少个十六进制字符当目录名：16 字符 = 64 bit，几百个文件不会碰撞 */
    private const val HASH_DIR_LEN = 16

    private var activityRef: WeakReference<Activity>? = null
    private var launcher: (() -> Unit)? = null

    /**
     * 是否已清理过上次会话的副本。
     *
     * Activity 因配置变更（旋转屏幕等）重建时 [init] 会再次调用，但进程内的 WebView 与
     * 前端 store 未必一起重建 —— 此时若再清缓存，已经导入的路径会全部失效。所以清理
     * 只做一次，用进程级（object 单例）标志兜住。
     */
    @Volatile
    private var cacheCleared = false

    /** 由 MainActivity 在 onCreate 中调用 */
    @Keep
    @JvmStatic
    fun init(activity: Activity, launch: () -> Unit) {
        activityRef = WeakReference(activity)
        launcher = launch
        if (!cacheCleared) {
            cacheCleared = true
            // 前端 store 不持久化，进程重启后旧副本已无人引用，直接清掉。
            // 同步执行：启动时目录一般是空的或只有上一会话的几百个小文件，耗时极短。
            try {
                clearStaleCache(activity)
            } catch (t: Throwable) {
                android.util.Log.w("DirPicker", "清理旧副本失败: ${t.message}")
            }
        }
        try {
            // 把 JavaVM 与 DirPicker 类引用交给 Rust（反调 requestPick 时要用）。
            // 必须在这里注册而不是反调时 FindClass —— native 线程上 FindClass 用的是
            // 系统 ClassLoader，看不到 app 自己的类（ShareBridge 上踩过这个坑）。
            nativeRegister()
        } catch (t: Throwable) {
            android.util.Log.e("DirPicker", "nativeRegister failed: ${t.message}")
        }
    }

    /** 通知 Rust：桥已就绪（Rust 保存 JavaVM + 类引用） */
    @Keep
    @JvmStatic
    external fun nativeRegister()

    /** Rust 侧调用：拉起系统目录选择器。返回 false 表示桥还没就绪 */
    @Keep
    @JvmStatic
    fun requestPick(): Boolean {
        val launch = launcher ?: run {
            android.util.Log.e("DirPicker", "launcher 未注册，无法选择文件夹")
            return false
        }
        val activity = activityRef?.get() ?: run {
            android.util.Log.e("DirPicker", "activity 已回收，无法选择文件夹")
            return false
        }
        // 关键：Rust 是在 spawn_blocking 的后台线程里反调进来的，
        // 而 ActivityResultLauncher.launch() **必须在主线程**调用，否则抛
        // "LifecycleOwner ... is attempting to register while current state is RESUMED"
        // 之类的异常（实测表现为前端 catch 到错误后退化成普通文件选择器）。
        activity.runOnUiThread { launch() }
        return true
    }

    /** MainActivity 的 ActivityResult 回调转进来 */
    @Keep
    @JvmStatic
    fun handleResult(uri: Uri?) {
        val activity = activityRef?.get()
        if (activity == null || uri == null) {
            // 桥未就绪 / 用户取消
            nativeDeliverPaths(emptyArray())
            return
        }
        // 遍历 + 复制可能耗时（几十个 PDF），放到后台线程，避免卡 UI
        Thread {
            val paths = try {
                collectAndCopy(activity, uri)
            } catch (t: Throwable) {
                android.util.Log.e("DirPicker", "遍历目录失败: ${t.message}", t)
                emptyList()
            }
            android.util.Log.i("DirPicker", "从目录收集到 ${paths.size} 个文件")
            nativeDeliverPaths(paths.toTypedArray())
        }.start()
    }

    /** 把结果送回去（Rust 侧在 channel 上等） */
    @Keep
    @JvmStatic
    external fun nativeDeliverPaths(paths: Array<String>)

    /** 清空上次会话遗留的导入副本（进程首次 [init] 时调用一次） */
    private fun clearStaleCache(context: Context) {
        val dir = File(context.cacheDir, IMPORT_DIR_NAME)
        if (!dir.exists()) return
        val before = dir.walkTopDown().count { it.isFile }
        if (!dir.deleteRecursively()) {
            android.util.Log.w("DirPicker", "旧副本未完全删除（可能仍有占用）")
        }
        android.util.Log.i("DirPicker", "清理上次会话的导入副本: $before 个文件")
    }

    private fun collectAndCopy(context: Context, treeUri: Uri): List<String> {
        val resolver = context.contentResolver
        val outDir = File(context.cacheDir, IMPORT_DIR_NAME).apply { mkdirs() }
        // LinkedHashSet：同一份内容出现在不同子目录（或用户重复选同一目录）时，
        // 哈希目录相同 → 目标路径相同 → 只回传一次，下游不会重复解析。
        val result = LinkedHashSet<String>()
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        /** 本次真正写入磁盘的字节数（命中已有副本的计 0） */
        var writtenBytes = 0L

        fun childrenOf(docId: String): Cursor? {
            val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, docId)
            return try {
                resolver.query(
                    childrenUri,
                    arrayOf(
                        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                        DocumentsContract.Document.COLUMN_MIME_TYPE,
                    ),
                    null, null, null,
                )
            } catch (t: Throwable) {
                android.util.Log.w("DirPicker", "query 子项失败 docId=$docId: ${t.message}")
                null
            }
        }

        fun walk(docId: String, depth: Int) {
            if (depth > MAX_DEPTH || result.size >= MAX_FILES) return
            val cursor = childrenOf(docId) ?: return
            // 不用 cursor.use { }：inline lambda 里不允许 continue（Kotlin 实验特性），
            // 而这里需要 continue 跳过子目录/不需要的扩展名。
            try {
                val idIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val nameIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val mimeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
                if (idIdx < 0 || nameIdx < 0 || mimeIdx < 0) return
                while (cursor.moveToNext()) {
                    if (result.size >= MAX_FILES) return
                    val childId = cursor.getString(idIdx) ?: continue
                    val name = cursor.getString(nameIdx) ?: continue
                    val mime = cursor.getString(mimeIdx) ?: ""
                    if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                        walk(childId, depth + 1)
                        continue
                    }
                    val ext = name.substringAfterLast('.', "").lowercase()
                    if (ext !in ALLOWED_EXT) continue
                    try {
                        val fileUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, childId)
                        // 不用 `?: run { continue }`：run 是 inline lambda，里面不能 continue
                        val copied = copyOne(resolver, fileUri, name, outDir) ?: continue
                        val dst = copied.first
                        val bytes = copied.second
                        if (bytes > 0 && writtenBytes + bytes > MAX_TOTAL_BYTES) {
                            android.util.Log.w("DirPicker", "超出缓存总量上限，跳过 $name")
                            dst.delete()   // 刚写的这份回滚，别留个孤儿文件
                            continue
                        }
                        writtenBytes += bytes
                        result.add(dst.absolutePath)
                    } catch (t: Throwable) {
                        android.util.Log.w("DirPicker", "跳过 $name: ${t.message}")
                    }
                }
            } finally {
                cursor.close()
            }
        }

        walk(rootDocId, 0)
        android.util.Log.i("DirPicker", "本次新写入 ${writtenBytes / 1024} KB")
        return result.toList()
    }

    /**
     * 把单个 SAF 文档复制进缓存，按**内容哈希**去重。
     *
     * 布局：`cacheDir/imports/<sha256 前 16 位>/<原文件名>`
     *
     * @return `(目标文件, 本次实际写入的字节数)`；字节数为 0 表示命中已有副本、没写盘。
     *         打不开输入流时返回 null。
     */
    private fun copyOne(
        resolver: ContentResolver,
        src: Uri,
        name: String,
        outDir: File,
    ): Pair<File, Long>? {
        // 先写临时文件、边写边算哈希，写完再按哈希重命名到最终位置：
        // 中途失败（权限被撤销、存储抖动）不会留下半截 PDF 被下游当成真发票去解析。
        val tmp = File(outDir, ".part_${UUID.randomUUID()}")
        val digest = MessageDigest.getInstance("SHA-256")
        try {
            val input = resolver.openInputStream(src) ?: return null
            var bytes = 0L
            input.use { i ->
                tmp.outputStream().use { o ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = i.read(buf)
                        if (n < 0) break
                        if (n == 0) continue
                        digest.update(buf, 0, n)
                        o.write(buf, 0, n)
                        bytes += n
                    }
                }
            }
            // 取 SHA-256 前 8 字节（16 个十六进制字符 = 64 bit）当目录名，几百个文件不可能碰撞
            val hash = digest.digest().take(HASH_DIR_LEN / 2).joinToString("") {
                // 不能直接 "%02x".format(it)：Byte 有符号，会输出 ffffffff
                (it.toInt() and 0xFF).toString(16).padStart(2, '0')
            }
            val dstDir = File(outDir, hash).apply { mkdirs() }
            val dst = File(dstDir, safeFileName(name))
            // 长度一起校验：万一哈希撞了或被截断，宁可重写也不要交个坏文件出去
            if (dst.isFile && dst.length() == bytes) {
                return dst to 0L
            }
            if (!tmp.renameTo(dst)) {
                android.util.Log.w("DirPicker", "重命名临时文件失败: $name")
                return null
            }
            return dst to bytes
        } finally {
            // 成功时 tmp 已被 rename 掉，exists() 自然为 false
            if (tmp.exists()) tmp.delete()
        }
    }

    /** 把 SAF 给的 displayName 清洗成安全的单段文件名 */
    private fun safeFileName(name: String): String {
        var base = name.replace('/', '_').replace('\\', '_').replace('\u0000', '_').trim()
        if (base.isEmpty() || base == "." || base == "..") base = "file"
        // ext4 单段上限 255 字节（中文 3 字节/字），留足余量；
        // 截断时必须保住扩展名，否则下游 collect_files 会按扩展名把它过滤掉。
        if (base.length > 120) {
            val dot = base.lastIndexOf('.')
            val ext = if (dot > 0 && base.length - dot <= 12) base.substring(dot) else ""
            base = base.take(120 - ext.length) + ext
        }
        return base
    }
}
