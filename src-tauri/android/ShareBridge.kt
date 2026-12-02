package com.invoice_reimbursement.app

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import androidx.annotation.Keep
import androidx.core.content.FileProvider
import java.io.File
import java.lang.ref.WeakReference

/**
 * 导出文件分享桥。
 *
 * 为什么需要它：Android 上「导出报表」必须经过系统分享面板（ACTION_SEND + FileProvider），
 * 而 Tauri 2 没有把 Android 的 Activity / JNIEnv 暴露给 Rust 业务代码，wry 也没有实现
 * Web Share 或下载监听。所以这里用一条最小的桥：
 *
 *   MainActivity.onCreate -> ShareBridge.init(this) -> nativeSetActivity(activity)
 *        （Kotlin 主动把 Activity 交给 Rust，Rust 保存 JavaVM + 全局引用与类引用）
 *   Rust 命令 publish_output_file -> ShareBridge.shareFile(path, mime, title)
 *        （Rust 反调这个静态方法，弹出系统分享面板）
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
}
