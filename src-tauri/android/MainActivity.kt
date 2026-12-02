package com.invoice_reimbursement.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts

/**
 * Android 入口 Activity。
 *
 * 这个文件由 `scripts/android-apk.ps1` 在每次构建前覆盖进 `gen/android`（该目录是
 * `tauri android init` 的生成物、被 .gitignore 忽略，不能直接往里改我们的代码）。
 * 之所以用「整份模板覆盖」而不是正则打补丁：MainActivity 很短，覆盖比 patch 更可预测，
 * 也不会因为模板换行/缩进变化而失效。
 *
 * 相比 Tauri 生成的原始版本，多了三件事：
 * 1. `dirPickerLauncher`：`ACTION_OPEN_DOCUMENT_TREE`（选文件夹），见 DirPicker.kt；
 * 2. onCreate 里注册三个桥（导出分享 / 目录选择 / 分享接收）；
 * 3. `onNewIntent`：应用已在前台时又被分享文件，走这里而不是 onCreate。
 *
 * `registerForActivityResult` 必须在 Activity 创建之前调用，所以 launcher 写成属性。
 */
class MainActivity : TauriActivity() {
  private val dirPickerLauncher =
    registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
      DirPicker.handleResult(uri)
    }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // 导出分享桥（FileProvider + ACTION_SEND）
    ShareBridge.init(this)
    // 选择文件夹桥（SAF 目录选择 + 递归复制）
    DirPicker.init(this) { dirPickerLauncher.launch(null) }
    // 分享 / 「用本应用打开」入口
    ShareIntent.init(this)
    // 冷启动：如果这次启动就是被分享唤起的，intent 里带着文件
    ShareIntent.handle(intent)
  }

  /**
   * `launchMode="singleTask"`：应用已经在前台时再次被分享，系统不会重建 Activity，
   * 而是把新 intent 送到这里。不实现这个方法就会丢掉所有「热分享」。
   */
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    ShareIntent.handle(intent)
  }
}
