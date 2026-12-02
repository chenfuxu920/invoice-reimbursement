package com.invoice_reimbursement.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import androidx.annotation.Keep
import androidx.core.content.FileProvider
import java.io.File
import java.lang.ref.WeakReference

/**
 * 本地文件交出桥：分享（ACTION_SEND）与用系统应用打开（ACTION_VIEW）。
 *
 * 为什么需要它：Android 上「导出报表」必须经过系统分享面板（ACTION_SEND + FileProvider），
 * 「用系统打开」必须经过 `content://` URI + ACTION_VIEW，这两者都离不开 FileProvider 与
 * Activity，而 Tauri 2 没有把 Activity / JNIEnv 暴露给 Rust 业务代码，wry 也没有实现
 * Web Share 或下载监听。所以这里用一条最小的桥：
 *
 *   MainActivity.onCreate -> ShareBridge.init(this) -> nativeSetActivity(activity)
 *        （Kotlin 主动把 Activity 交给 Rust，Rust 保存 JavaVM + 全局引用与类引用）
 *   Rust 命令 publish_output_file -> ShareBridge.shareFile(path, mime, title)
 *        （Rust 反调这个静态方法，弹出系统分享面板）
 *   Rust 命令 open_file_with_system -> ShareBridge.openFile(path, mime)
 *        （发票详情页的「用系统打开」，拉起 PDF 阅读器 / 图片查看器）
 *
 * 这个文件由 scripts/android-apk.ps1 在每次构建前复制进 gen/android（该目录是生成物，
 * 不入库），并幂等地给 MainActivity 打上 init 调用。见 docs/ANDROID.md「导出与分享」。
 *
 * ## 必须有 @Keep
 *
 * release 构建开了 `isMinifyEnabled = true`（Tauri 模板默认），R8 会把这个「没有任何
 * Kotlin 代码调用」的类整个裁掉，表现为 JNI 侧 `GetStaticMethodID` 失败、
 * `java.lang.NoSuchMethodError: no static method ...ShareBridge;.shareFile(...)`。
 * `@Keep`（androidx.annotation）让 R8 保留类名与方法签名。
 */
@Keep
object ShareBridge {
    private var activityRef: WeakReference<Activity>? = null

    /** 由 MainActivity 在 onCreate 中调用 */
    @Keep
    @JvmStatic
    fun init(activity: Activity) {
        activityRef = WeakReference(activity)
        try {
            nativeSetActivity(activity)
        } catch (t: Throwable) {
            android.util.Log.e("ShareBridge", "nativeSetActivity failed: ${t.message}")
        }
    }

    /** 通知 Rust 侧：Activity 就绪（Rust 会保存 JavaVM 与该 Activity 的全局引用） */
    @Keep
    @JvmStatic
    external fun nativeSetActivity(activity: Activity)

    /**
     * 把文件交给系统分享面板。
     * 成功返回 null，失败返回错误描述（Rust 侧会把它变成 Err）。
     *
     * 文件必须落在 FileProvider 已声明的路径下（res/xml/file_paths.xml 的 cache-path/external-path）。
     * 本项目的导出一律写到 cacheDir/exports，命中 `<cache-path path=".">`。
     */
    @Keep
    @JvmStatic
    fun shareFile(path: String, mime: String, title: String): String? {
        val activity = activityRef?.get() ?: return "Activity 尚未就绪，无法分享"
        return try {
            val file = File(path)
            if (!file.exists()) return "要分享的文件不存在: $path"
            val authority = "${activity.packageName}.fileprovider"
            val uri: Uri = FileProvider.getUriForFile(activity, authority, file)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                putExtra(Intent.EXTRA_SUBJECT, title)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(send, title)
            chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            // 给 chooser 也带上读权限 + clipData：否则分享面板（intentresolver 进程）读不到
            // 这个 content:// URI，logcat 会报
            //   Permission Denial: opening provider androidx.core.content.FileProvider from
            //   ProcessRecord{... com.android.intentresolver ...}
            // 表现为「可以发送但面板里没有预览」。加上这两行后面板能正常预览。
            chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            chooser.clipData = ClipData.newRawUri(title, uri)
            activity.startActivity(chooser)
            null
        } catch (t: Throwable) {
            android.util.Log.e("ShareBridge", "share failed: ${t.message}", t)
            t.message ?: t.toString()
        }
    }

    // ------------------------------------------------- 用系统应用打开（ACTION_VIEW）

    /** 打开用的中转目录名（`cacheDir/open-view`） */
    private const val OPEN_DIR_NAME = "open-view"

    /** 中转副本保留时长：过了就删，避免反复打开把缓存越撑越大 */
    private const val OPEN_CACHE_TTL_MS = 60L * 60L * 1000L

    /**
     * 用系统里已安装的应用打开一个本地文件（发票详情页的「用系统打开」）。
     * 成功返回 null，失败返回错误描述（Rust 侧会把它变成 Err）。
     *
     * 桌面端这一步是 `cmd /c start` / `open` / `xdg-open`，Android 对应
     * `ACTION_VIEW` + `content://` URI（FileProvider 授权给目标应用读）。
     *
     * ## 为什么要先复制一份到缓存
     *
     * FileProvider 只能为 `res/xml/file_paths.xml` 里声明的根生成 URI，本项目声明的是
     * `external-path`（`/sdcard`）与 `cache-path`（`cacheDir`）。而文件库落在
     * `app_data_dir/library/blobs`（即 `/data/data/<pkg>/library`），两个根都不覆盖它，
     * 直接 `getUriForFile` 会抛
     * `IllegalArgumentException: Failed to find configured root that contains ...`。
     * 已经在 cacheDir 里的（分享中转、导出文件）不复制，直接用。
     *
     * ## 没有可打开的应用时
     *
     * 抛 `ActivityNotFoundException`（手机没装 PDF 阅读器 / 图片查看器）。这时退化成
     * 分享面板，用户仍能把文件发给别人或存到网盘，不会卡在一个死按钮上。
     */
    @Keep
    @JvmStatic
    fun openFile(path: String, mime: String): String? {
        val activity = activityRef?.get() ?: return "Activity 尚未就绪，无法打开文件"
        return try {
            val src = File(path)
            if (!src.exists()) return "要打开的文件不存在: $path"
            val target = stageForOpen(activity, src)
            val authority = "${activity.packageName}.fileprovider"
            val uri: Uri = FileProvider.getUriForFile(activity, authority, target)
            val view = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            try {
                activity.startActivity(view)
                null
            } catch (_: ActivityNotFoundException) {
                android.util.Log.i("ShareBridge", "没有可打开 $mime 的应用，改用分享面板")
                shareFile(target.absolutePath, mime, src.name)
            }
        } catch (t: Throwable) {
            android.util.Log.e("ShareBridge", "open failed: ${t.message}", t)
            t.message ?: t.toString()
        }
    }

    /**
     * 保证文件位于 FileProvider 可映射的目录下，返回该文件（可能已经是 [src] 本身）。
     *
     * 中转路径：`cacheDir/open-view/<path 哈希>-<大小>/<原文件名>`。键里带大小，
     * 同一个文件重复打开会命中同一份副本，不会每次点都堆一份新的。
     */
    private fun stageForOpen(activity: Activity, src: File): File {
        val cacheRoot = activity.cacheDir.absolutePath + File.separator
        if (src.absolutePath.startsWith(cacheRoot)) return src

        val base = File(activity.cacheDir, OPEN_DIR_NAME)
        base.mkdirs()
        pruneOpenCache(base)

        val slot = File(base, "${Integer.toHexString(src.absolutePath.hashCode())}-${src.length()}")
        val dst = File(slot, src.name.replace('/', '_').replace('\\', '_'))
        // 同大小视为同一份（hash 已经锁定了源路径）；文件被替换时大小通常会变，触发重拷
        if (dst.exists() && dst.length() == src.length()) return dst
        slot.mkdirs()
        src.inputStream().use { i -> dst.outputStream().use { o -> i.copyTo(o) } }
        return dst
    }

    /** 删掉超过 [OPEN_CACHE_TTL_MS] 的中转副本。正在被外部应用查看的副本没这么老。 */
    private fun pruneOpenCache(base: File) {
        try {
            val cutoff = System.currentTimeMillis() - OPEN_CACHE_TTL_MS
            base.listFiles()?.forEach { f ->
                if (f.lastModified() < cutoff) f.deleteRecursively()
            }
        } catch (t: Throwable) {
            android.util.Log.w("ShareBridge", "清理打开缓存失败: ${t.message}")
        }
    }
}
