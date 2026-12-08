// 往 `tauri android init` 生成的工程里注入本项目自己的 Android 侧代码。
//
// 为什么需要这个脚本：
//   `src-tauri/gen/android` 是 `tauri android init` 的生成物（被 .gitignore 忽略），
//   不能直接把 Kotlin 桥、proguard keep 规则、分享 intent-filter 写在那里 ——
//   下次 init 会整份抹掉。源码统一放在 `src-tauri/android/`，每次构建前覆盖进去。
//
// 为什么用 Node 而不是 PowerShell：
//   本地（Windows / scripts/android-apk.ps1）和 CI（Linux / release.yml）必须用
//   **同一套**注入逻辑，否则两边产出的 APK 能力不一致（缺桥 → 分享/导出在真机上
//   抛 NoSuchMethodError，而且只在 release 包上才暴露，因为 debug 不混淆）。
//
// 幂等：可重复执行；Kotlin 文件整份覆盖，proguard / manifest 只在缺失时追加。

import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const tauriDir = join(root, 'src-tauri')
const androidDir = join(tauriDir, 'gen', 'android')
const pkgDir = join(androidDir, 'app', 'src', 'main', 'java', 'com', 'invoice_reimbursement', 'app')

function fail(msg) {
  console.error(`[android-inject] ${msg}`)
  process.exit(1)
}

if (!existsSync(androidDir)) {
  fail(`Android 工程不存在：${androidDir}\n先运行：npx tauri android init --ci`)
}

// ── 1. Kotlin 桥（JNI 反调：导出分享 / 目录选择 / 接收分享） ──────────────
const kotlinFiles = ['ShareBridge.kt', 'DirPicker.kt', 'ShareIntent.kt', 'MainActivity.kt']
mkdirSync(pkgDir, { recursive: true })
for (const name of kotlinFiles) {
  const src = join(tauriDir, 'android', name)
  if (!existsSync(src)) fail(`缺少 Kotlin 源文件：${src}`)
  copyFileSync(src, join(pkgDir, name))
  console.log(`[android-inject] ${name} 已注入`)
}

// ── 2. proguard keep 规则 ────────────────────────────────────────────
// release 构建 isMinifyEnabled=true，R8 会把这些「没有 Kotlin 调用者」的桥类整个移除。
// Kotlin 侧已有 @Keep，这里再写显式规则做双保险（缺一个在 release 包上就崩）。
const proguard = join(androidDir, 'app', 'proguard-rules.pro')
if (existsSync(proguard)) {
  const content = readFileSync(proguard, 'utf8')
  const rules = {
    ShareBridge: '导出分享 / 用系统打开桥：由 Rust 经 JNI 调用',
    DirPicker: '选择文件夹桥：由 Rust 经 JNI 调用',
    ShareIntent: '分享接收桥：由 Rust 经 JNI 调用',
  }
  let appended = ''
  for (const [cls, why] of Object.entries(rules)) {
    if (content.includes(cls)) continue
    appended += `\n# ${why}，R8 不能裁剪或改名\n-keep class com.invoice_reimbursement.app.${cls} { *; }\n`
    console.log(`[android-inject] proguard 已添加 ${cls} keep 规则`)
  }
  if (appended) writeFileSync(proguard, content + appended)
} else {
  console.warn('[android-inject] 未找到 proguard-rules.pro，跳过 keep 规则')
}

// ── 3. 分享到本应用 / 用本应用打开 的 intent-filter ───────────────────
// 只有写在 AndroidManifest 里才能被系统识别（没有运行时注册 API）。
// manifest 含 ${applicationId} 等占位符，整份覆盖会绑死模板版本，
// 所以只往 MainActivity 第一个 </intent-filter> 之后插固定 XML；已存在则跳过。
const manifestPath = join(androidDir, 'app', 'src', 'main', 'AndroidManifest.xml')
if (existsSync(manifestPath)) {
  const manifest = readFileSync(manifestPath, 'utf8')
  if (manifest.includes('android.intent.action.SEND')) {
    console.log('[android-inject] AndroidManifest 已含分享 intent-filter，跳过')
  } else {
    // 故意不用 */*：那会让本应用出现在所有分享菜单里（视频、纯文本…）。
    const shareMimes = `                <data android:mimeType="application/pdf" />
                <data android:mimeType="image/*" />
                <data android:mimeType="application/vnd.ms-excel" />
                <data android:mimeType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" />
                <data android:mimeType="text/csv" />
                <data android:mimeType="text/comma-separated-values" />
                <data android:mimeType="application/xml" />
                <data android:mimeType="text/xml" />
                <data android:mimeType="application/octet-stream" />`
    const filters = `
            <!-- 从其它 App 分享文件进来（微信 / 邮箱 / 浏览器 / 文件管理器） -->
            <intent-filter>
                <action android:name="android.intent.action.SEND" />
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
${shareMimes}
            </intent-filter>
            <!-- 在文件管理器里「用发票报销助手打开」 -->
            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
${shareMimes}
            </intent-filter>`
    // 只匹配 MainActivity 的那一个 intent-filter；紧跟其后的 </activity> 不能重复补。
    const pattern = /(<activity[^>]*android:name="\.MainActivity"[\s\S]*?<\/intent-filter>)/
    if (!pattern.test(manifest)) {
      fail('未找到 MainActivity 的 intent-filter 锚点，分享入口未注入')
    }
    writeFileSync(manifestPath, manifest.replace(pattern, `$1${filters}`))
    console.log('[android-inject] AndroidManifest 已注入分享 intent-filter')
  }
} else {
  console.warn('[android-inject] 未找到 AndroidManifest.xml，跳过分发入口')
}

console.log('[android-inject] 完成')
