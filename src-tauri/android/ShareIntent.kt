package com.invoice_reimbursement.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.annotation.Keep
import java.io.File
import java.lang.ref.WeakReference
import java.util.UUID

/**
 * 「在别的 App 里分享文件给发票报销助手」/「用发票报销助手打开文件」的接收端。
 *
 * ## 支持的入口
 *
 * - `ACTION_SEND`（单文件分享，微信/邮箱/浏览器最常见）
 * - `ACTION_SEND_MULTIPLE`（相册/文件管理器多选后分享）
 * - `ACTION_VIEW`（在文件管理器里点「用其它应用打开」）
 *
 * 这些 intent-filter 声明在 `AndroidManifest.xml` 的 MainActivity 上，由
 * `scripts/android-apk.ps1` 注入（`gen/android` 是生成物，不能直接改）。
 *
 * ## 为什么要复制到 cache
 *
 * 分享进来的是 `content://` URI，它的读权限只在这个 intent 的生命周期内有效，
 * 而且只有 Java 侧能读（[android.content.ContentResolver]）。Rust 和下游的
 * pdfplumber / calamine / OCR 都只认文件系统路径，所以先复制成真实文件。
 *
 * 复制到 `cacheDir/share-inbox/` 只是**中转**：前端拿到路径后调 `library_add`，
 * 由 Rust 复制进持久文件库（`app_data_dir/library`），入库完成后 Rust 会把中转载荷删掉
 * （见 `library.rs` 的 add_paths）。
 *
 * ## 防重复处理
 *
 * `launchMode="singleTask"` + `configChanges` 意味着旋转屏幕不会重建 Activity，但
 * 进程被系统回收后恢复、或从最近任务里重新打开时，`onCreate` 会拿着**同一个 intent**
 * 再跑一遍。所以处理前先把 action/data/EXTRA_STREAM 清掉，标记成已消费。
 *
 * ## 与 Rust 的约定
 *
 * `init()` 里调 [nativeRegister]，把 JavaVM 和本类引用交给 Rust（native 线程上
 * `FindClass` 用的是系统 ClassLoader，找不到 app 自己的类 —— ShareBridge 踩过这个坑）。
 * 处理完调 [nativeDeliverShared] 把路径数组推给 Rust。
 */
@Keep
object ShareIntent {
    /** 支持的扩展名（与 Rust `library.rs` / 前端 ACCEPT 保持一致） */
    private val ALLOWED_EXT = setOf(
        "pdf", "ofd", "xml",
        "xlsx", "xls", "csv",
        "jpg", "jpeg", "png", "bmp", "tif", "tiff", "webp",
    )

    /** 单次分享最多接收这么多文件，防止误分享一个相册把内存/存储打爆 */
    private const val MAX_FILES = 200

    /** 中转目录名（`cacheDir/share-inbox`） */
    private const val INBOX_DIR_NAME = "share-inbox"

    private var activityRef: WeakReference<Activity>? = null

    /** 由 MainActivity 在 onCreate 中调用 */
    @Keep
    @JvmStatic
    fun init(activity: Activity) {
        activityRef = WeakReference(activity)
        try {
            nativeRegister()
        } catch (t: Throwable) {
            android.util.Log.e("ShareIntent", "nativeRegister failed: ${t.message}")
        }
    }

    /** 通知 Rust：入口已就绪（Rust 保存 JavaVM + 类引用） */
    @Keep
    @JvmStatic
    external fun nativeRegister()

    /**
     * 处理一个可能是分享/打开请求的 intent。
     *
     * `MainActivity.onCreate`（冷启动）和 `onNewIntent`（应用已在前台）都要调用。
     * 不是分享类 intent 时直接返回。
     */
    @Keep
    @JvmStatic
    fun handle(intent: Intent?) {
        if (intent == null) return
        val activity = activityRef?.get() ?: return
        val action = intent.action
        if (action != Intent.ACTION_SEND &&
            action != Intent.ACTION_SEND_MULTIPLE &&
            action != Intent.ACTION_VIEW
        ) {
            return
        }
        val uris = extractUris(intent)
        // 立刻标记为已消费：同一个 intent 对象在 Activity 重建时会被再次读到
        intent.action = null
        intent.data = null
        intent.removeExtra(Intent.EXTRA_STREAM)
        if (uris.isEmpty()) {
            android.util.Log.i("ShareIntent", "分享请求里没有文件 URI")
            return
        }

        // 复制可能耗时（多个大 PDF），放后台线程
        Thread {
            val paths = ArrayList<String>()
            for (uri in uris) {
                if (paths.size >= MAX_FILES) break
                try {
                    val p = copyToInbox(activity, uri)
                    if (p != null) paths.add(p)
                } catch (t: Throwable) {
                    android.util.Log.w("ShareIntent", "接收 $uri 失败: ${t.message}")
                }
            }
            if (paths.isEmpty()) {
                android.util.Log.i("ShareIntent", "分享的文件都不受支持，已全部跳过")
                return@Thread
            }
            android.util.Log.i("ShareIntent", "收到 ${paths.size} 个分享文件")
            nativeDeliverShared(paths.toTypedArray())
        }.start()
    }

    /** 把路径交给 Rust（推进队列 + 发事件） */
    @Keep
    @JvmStatic
    external fun nativeDeliverShared(paths: Array<String>)

    // ------------------------------------------------------------ 内部实现

    private fun extractUris(intent: Intent): List<Uri> {
        val out = ArrayList<Uri>()
        when (intent.action) {
            Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                val uri = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                if (uri != null) out.add(uri)
                else intent.data?.let { out.add(it) }
            }

            Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                val list = intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
                if (list != null) out.addAll(list.filterNotNull())
            }

            Intent.ACTION_VIEW -> intent.data?.let { out.add(it) }
        }
        return out
    }

    /** 复制一个分享 URI 到中转目录，返回真实路径；类型不支持或读不到时返回 null */
    private fun copyToInbox(activity: Activity, uri: Uri): String? {
        var name = displayName(activity, uri)
        if (name.isNullOrBlank()) {
            name = "shared_${UUID.randomUUID()}"
        }
        val ext = name.substringAfterLast('.', "").lowercase()
        if (ext !in ALLOWED_EXT) {
            android.util.Log.i("ShareIntent", "跳过不支持的类型: $name")
            return null
        }
        // 每个文件放自己一层子目录：既避免同名覆盖，又让文件名保持原样。
        // 早期写法是 `<uuid>_<原名>` 存在同一层，结果这个前缀会被一路带进文件库，
        // UI 和批量导出的 zip 里都是 `8635d7c0-..._发票.pdf`，很难看。
        val slot = File(activity.cacheDir, "$INBOX_DIR_NAME/${UUID.randomUUID()}")
        slot.mkdirs()
        val dst = File(slot, safeName(name))
        val input = activity.contentResolver.openInputStream(uri)
        if (input == null) {
            android.util.Log.w("ShareIntent", "打不开分享文件: $name")
            return null
        }
        input.use { i -> dst.outputStream().use { o -> i.copyTo(o) } }
        return dst.absolutePath
    }

    /** 从 ContentResolver 拿展示名（很多分享方只在 DISPLAY_NAME 里给出好名字） */
    private fun displayName(activity: Activity, uri: Uri): String? {
        var result: String? = null
        try {
            val cursor = activity.contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null, null, null,
            )
            if (cursor != null) {
                try {
                    if (cursor.moveToFirst()) {
                        val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (idx >= 0) result = cursor.getString(idx)
                    }
                } finally {
                    cursor.close()
                }
            }
        } catch (t: Throwable) {
            android.util.Log.w("ShareIntent", "读取文件名失败: ${t.message}")
        }
        if (result != null) return result
        // query 拿不到就退回 URI 最后一段（`content://x/document/123` → `123`，没有扩展名）
        return uri.lastPathSegment?.substringAfterLast('/')
    }

    /** 去掉路径分隔符等危险字符，保住扩展名 */
    private fun safeName(name: String): String {
        var base = name.replace('/', '_').replace('\\', '_').replace('\u0000', '_').trim()
        if (base.isEmpty() || base == "." || base == "..") base = "shared"
        if (base.length > 120) {
            val dot = base.lastIndexOf('.')
            val ext = if (dot > 0 && base.length - dot <= 12) base.substring(dot) else ""
            base = base.take(120 - ext.length) + ext
        }
        return base
    }
}
