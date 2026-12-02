# 构建 Android APK（不依赖 `tauri android build` 的符号链接步骤）
#
# 为什么不用 `npx tauri android build`：
#   Tauri CLI 在 Windows 上会把 `target/<triple>/<profile>/lib*.so` **符号链接**到
#   `gen/android/app/src/main/jniLibs/<abi>/`。创建符号链接需要「开发者模式」或
#   管理员特权的 SeCreateSymbolicLinkPrivilege，普通用户会直接失败：
#     Creation symbolic link is not allowed for this system.
#   而硬链接（同盘）不需要特权。本脚本改成「cargo 构建 + 硬链接/复制 .so + 直接调 Gradle」，
#   绕过该限制，产物与 CLI 完全一致。
#
# 用法：
#   .\scripts\android-apk.ps1                          # x86_64 debug（模拟器）
#   .\scripts\android-apk.ps1 -Target aarch64          # arm64 debug（真机）
#   .\scripts\android-apk.ps1 -Release                 # x86_64 release
#   .\scripts\android-apk.ps1 -Install                 # 构建完直接装到已连接设备

param(
    [ValidateSet('x86_64', 'aarch64', 'armv7', 'i686')]
    [string]$Target = 'x86_64',

    # 默认 debug（带调试符号、不混淆，便于 logcat 排查）
    [switch]$Release,

    # 跳过前端构建（只重编 Rust 时用）
    [switch]$SkipFrontend,

    # 生产/独立运行包需要把前端资源嵌进二进制（Tauri 用 `dev = !custom-protocol` 判定）。
    # 默认加上；只有想做像 `tauri android dev` 那样连 dev server 调试时才用 -DevMode 去掉。
    [switch]$DevMode,

    # 启用 OCR（PaddleOCR + MNN）。需要 MNN 源码，x86_64 会从源码编译 MNN（首次数分钟）。
    [switch]$WithOcr,

    # MNN 源码目录（含 CMakeLists.txt）。默认读环境变量 MNN_SOURCE_DIR，再退回 E:\Android\mnn\MNN
    [string]$MnnDir,

    # 构建完安装到已连接的设备/模拟器
    [switch]$Install,

    # 指定 adb serial（多设备时用）
    [string]$Device
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$androidDir = Join-Path $root 'src-tauri\gen\android'
$tauriDir = Join-Path $root 'src-tauri'

if (-not (Test-Path $androidDir)) {
    throw "Android 工程不存在：$androidDir`n先运行：. .\scripts\android-env.ps1 ; npx tauri android init --ci"
}

# ── 环境 ───────────────────────────────────────────────
. (Join-Path $PSScriptRoot 'android-env.ps1') -Target $Target | Out-Null

# ABI / Rust target / Gradle flavor 的对应关系
$map = @{
    x86_64  = @{ Abi = 'x86_64';      Triple = 'x86_64-linux-android';    Flavor = 'x86_64' }
    aarch64 = @{ Abi = 'arm64-v8a';   Triple = 'aarch64-linux-android';   Flavor = 'arm64' }
    armv7   = @{ Abi = 'armeabi-v7a'; Triple = 'armv7-linux-androideabi'; Flavor = 'arm' }
    i686    = @{ Abi = 'x86';         Triple = 'i686-linux-android';      Flavor = 'x86' }
}
$abi = $map[$Target].Abi
$triple = $map[$Target].Triple
$flavor = $map[$Target].Flavor
$profile = if ($Release) { 'release' } else { 'debug' }

# ── 1. 前端构建 ────────────────────────────────────────
if (-not $SkipFrontend) {
    Write-Host "[1/4] 构建前端…" -ForegroundColor Green
    Push-Location $root
    # smart-frontend-build 只在 src/ 变更时才真的跑 vite build，避免无谓重编
    node scripts/smart-frontend-build.mjs
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "前端构建失败" }
    Pop-Location
} else {
    Write-Host "[1/4] 跳过前端构建" -ForegroundColor DarkGray
}

# ── 2. Rust 交叉编译 ───────────────────────────────────
Write-Host "[2/4] 交叉编译 Rust ($triple, $profile)…" -ForegroundColor Green

# ── OCR 开关 ───────────────────────────────────────────
# ocr-rs 依赖 MNN。arm64/armv7 有官方预编译包，x86_64 没有 → 必须从源码编 MNN。
# 默认不启用 OCR：普通构建不需要 MNN 源码，产出的包 OCR 降级（health() 返回 false，
# PDF 文字层解析/Excel/报表全都不受影响）。用 -WithOcr 显式开启。
$ocrEnabled = $false
if ($WithOcr) {
    $mnn = if ($MnnDir) { $MnnDir }
    elseif ($env:MNN_SOURCE_DIR) { $env:MNN_SOURCE_DIR }
    else { 'E:\Android\mnn\MNN' }
    if (-not (Test-Path (Join-Path $mnn 'CMakeLists.txt'))) {
        throw "找不到 MNN 源码（缺 CMakeLists.txt）: $mnn`n" +
              "获取方式（国内用 gitee 镜像）：`n" +
              "  git clone --depth=1 --branch 3.4.1 https://gitee.com/mirrors/MNN.git E:\Android\mnn\MNN"
    }
    if (-not (Test-Path (Join-Path $mnn 'CMakeLists.txt'))) { throw "MNN 源码不完整: $mnn" }
    $env:MNN_SOURCE_DIR = $mnn
    $env:CMAKE_GENERATOR = 'Ninja'
    # 注意：这里不需要再往 RUSTFLAGS 注入 `-L native=<NDK sysroot>`。
    # vendor/ocr-rs 已把 Android 的 STL 从 c++_static 改成 c++_shared，
    # 不再需要找 libc++_static.a；而且 RUSTFLAGS 一变就会让 cargo 重编全部依赖，
    # 实测还会给不带 OCR 的构建引入额外的链接差异。
    $ocrEnabled = $true
    Write-Host "      OCR 已启用，MNN 源码: $mnn" -ForegroundColor DarkGray
} else {
    Write-Host "      OCR 未启用（用 -WithOcr 开启）" -ForegroundColor DarkGray
}

Push-Location $tauriDir
$cargoArgs = @('build', '--target', $triple, '--lib')
if ($Release) { $cargoArgs += '--release' }
# 显式列 feature，避免 default 里误带 ocr 造成「没准备 MNN 却去编」。
# 不加 custom-protocol 时 Tauri 会走 dev 模式，APK 单独安装必然白屏。
$featureList = @('pdfplumber')
if (-not $DevMode) { $featureList += 'custom-protocol' }
if ($ocrEnabled) { $featureList += 'ocr' }
$cargoArgs += @('--no-default-features', '--features', ($featureList -join ','))
Write-Host "      features: $($featureList -join ',')" -ForegroundColor DarkGray
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "Rust 交叉编译失败" }
Pop-Location

$soName = 'libinvoice_reimbursement_lib.so'
# cargo 产物目录可能被 android-env.ps1 指到别的盘（默认 E:\cargo-target\...），不能写死
$targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $tauriDir 'target' }
$soSrc = Join-Path $targetRoot "$triple\$profile\$soName"
if (-not (Test-Path $soSrc)) { throw "找不到 .so：$soSrc" }

# ── 3. 把 .so 放进 jniLibs（硬链接优先，失败则复制） ──
Write-Host "[3/4] 放置 .so 到 jniLibs/$abi …" -ForegroundColor Green
# 先清掉其它 ABI 的残留。切换 Target 构建（比如 x86_64 → aarch64）时，上一次的目录
# 还留在 jniLibs 下，而 universal flavor 的 abiFilters 含全部 ABI，于是旧 ABI 的 .so
# 会被一起打进 APK —— 实测让 arm64 包白白多出 20 MB。
$jniRoot = Join-Path $androidDir "app\src\main\jniLibs"
if (Test-Path $jniRoot) {
    Get-ChildItem -Directory $jniRoot | Where-Object { $_.Name -ne $abi } | ForEach-Object {
        Remove-Item -Recurse -Force $_.FullName
        Write-Host "      已清理其它 ABI 残留: $($_.Name)" -ForegroundColor DarkGray
    }
}
$jniDir = Join-Path $androidDir "app\src\main\jniLibs\$abi"
New-Item -ItemType Directory -Path $jniDir -Force | Out-Null
$soDst = Join-Path $jniDir $soName
if (Test-Path $soDst) { Remove-Item $soDst -Force }
$linked = $false
try {
    New-Item -ItemType HardLink -Path $soDst -Target $soSrc -Force -ErrorAction Stop | Out-Null
    $linked = $true
} catch {
    Copy-Item $soSrc $soDst -Force
}
Write-Host ("      {0} -> {1} ({2:N1} MB, {3})" -f $soName, $abi, ((Get-Item $soDst).Length / 1MB), $(if ($linked) { '硬链接' } else { '复制' })) -ForegroundColor DarkGray

# ── 3.5 启用 OCR 时补 libc++_shared.so ──────────────────
# MNN 的 C++ 代码是按 c++_shared 编的（NDK 的 ANDROID_STL 默认），于是我们的 .so
# 会带上 DT_NEEDED: libc++_shared.so。只链接 c++_static 并不够（ocr-rs 里那句
# rustc-link-lib=c++_static 只影响它自己的 wrapper），运行时 dlopen 会报：
#   UnsatisfiedLinkError: library "libc++_shared.so" not found
# 所以必须把这个 so 一起打进 APK 的 lib/<abi>/。
if ($ocrEnabled) {
    $stlSrc = Join-Path $env:ANDROID_NDK_LIB_DIR 'libc++_shared.so'
    if (-not (Test-Path $stlSrc)) { throw "找不到 libc++_shared.so: $stlSrc" }
    Copy-Item $stlSrc (Join-Path $jniDir 'libc++_shared.so') -Force
    Write-Host ("      libc++_shared.so 已打包 ({0:N1} MB)" -f ((Get-Item (Join-Path $jniDir 'libc++_shared.so')).Length / 1MB)) -ForegroundColor DarkGray
} else {
    # 上一次可能开了 OCR，残留的 STL 会让 APK 里多一份没用的库，顺手清掉
    $stale = Join-Path $jniDir 'libc++_shared.so'
    if (Test-Path $stale) { Remove-Item $stale -Force }
}

# ── 3.6 注入 Android 侧 Kotlin 代码（导出分享 + 选择文件夹） ──
# gen/android 是 `tauri android init` 生成的、被 .gitignore 忽略的目录，不能直接往里改
# 我们的 Kotlin 代码（下次 init 会被抹掉）。所以源码放在 src-tauri/android/，
# 每次构建前整份覆盖进去 —— 用「模板覆盖」而不是正则打补丁，因为这些文件都很小，
# 覆盖比 patch 更可预测，也不会因模板缩进变化而失效。
# 详见 src-tauri/src/platform/{android_share,android_dir_picker}.rs 与 docs/ANDROID.md。
$ktSrcDir = Join-Path $tauriDir 'android'
if (Test-Path $ktSrcDir) {
    $ktDstDir = Join-Path $androidDir 'app\src\main\java\com\invoice_reimbursement\app'
    New-Item -ItemType Directory -Path $ktDstDir -Force | Out-Null
    foreach ($name in @('ShareBridge.kt', 'DirPicker.kt', 'ShareIntent.kt', 'MainActivity.kt')) {
        $src = Join-Path $ktSrcDir $name
        if (Test-Path $src) {
            Copy-Item $src (Join-Path $ktDstDir $name) -Force
            Write-Host "      $name 已注入" -ForegroundColor DarkGray
        } else {
            Write-Warning "缺少 Kotlin 源文件: $src"
        }
    }

    # R8 双保险：release 构建 isMinifyEnabled=true，会把这些「没有 Kotlin 调用者」的
    # 桥类裁掉（Kotlin 侧已加 @Keep，这里再写显式 keep 规则，不依赖注解处理）。
    $proguard = Join-Path $androidDir 'app\proguard-rules.pro'
    if (Test-Path $proguard) {
        $pgContent = Get-Content $proguard -Raw -ErrorAction SilentlyContinue
        $rules = @{
            'ShareBridge' = '导出分享桥：由 Rust 经 JNI 调用'
            'DirPicker'   = '选择文件夹桥：由 Rust 经 JNI 调用'
            'ShareIntent' = '分享接收桥：由 Rust 经 JNI 调用'
        }
        foreach ($cls in $rules.Keys) {
            if ($pgContent -notmatch [regex]::Escape($cls)) {
                Add-Content -Path $proguard -Value "`n# $($rules[$cls])，R8 不能裁剪或改名`n-keep class com.invoice_reimbursement.app.$cls { *; }`n"
                Write-Host "      proguard 已添加 $cls keep 规则" -ForegroundColor DarkGray
            }
        }
    }
}

# ── 3.7 注入「分享到本应用 / 用本应用打开」的 intent-filter ──
# 必须写在 AndroidManifest 里才能被系统识别（没有运行时注册 intent-filter 的 API）。
# manifest 里含 ${applicationId} 等占位符和 Tauri 模板配置，整份覆盖会绑死模板版本，
# 所以只往 MainActivity 的 </intent-filter> 之后插一段固定 XML —— 幂等，已存在就跳过。
$manifestPath = Join-Path $androidDir 'app\src\main\AndroidManifest.xml'
if (Test-Path $manifestPath) {
    $manifest = Get-Content $manifestPath -Raw
    if ($manifest -notmatch 'android\.intent\.action\.SEND') {
        # 能接的 MIME：PDF / 图片 / Excel / CSV / XML（OFD 常见）/ 通用二进制。
        # 不用 */* —— 那会让本应用出现在所有分享菜单里（视频、纯文本…），体验很差。
        $shareMimes = @'
                <data android:mimeType="application/pdf" />
                <data android:mimeType="image/*" />
                <data android:mimeType="application/vnd.ms-excel" />
                <data android:mimeType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" />
                <data android:mimeType="text/csv" />
                <data android:mimeType="text/comma-separated-values" />
                <data android:mimeType="application/xml" />
                <data android:mimeType="text/xml" />
                <data android:mimeType="application/octet-stream" />
'@
        $filters = @"
            <!-- 从其它 App 分享文件进来（微信 / 邮箱 / 浏览器 / 文件管理器） -->
            <intent-filter>
                <action android:name="android.intent.action.SEND" />
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
$shareMimes
            </intent-filter>
            <!-- 在文件管理器里「用发票报销助手打开」 -->
            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
$shareMimes
            </intent-filter>
"@
        $pattern = '(?s)(<activity[^>]*android:name="\.MainActivity".*?</intent-filter>)'
        if ($manifest -match $pattern) {
            # 注意不要补 </activity>：原文本里紧跟着的就是它，多写一个会让 XML 结构坏掉
            # （Gradle 报 "Error parsing AndroidManifest.xml"）。
            $manifest = $manifest -replace $pattern, ('$1' + "`n" + $filters)
            Set-Content -Path $manifestPath -Value $manifest -NoNewline
            Write-Host "      AndroidManifest 已注入分享 intent-filter" -ForegroundColor DarkGray
        } else {
            Write-Warning "未找到 MainActivity 的 intent-filter 锚点，分享入口未注入"
        }
    }
}

# ── 4. Gradle 打包 ─────────────────────────────────────
Write-Host "[4/4] Gradle 打包 (assembleUniversal…)" -ForegroundColor Green
# 用 universal flavor（Tauri 生成的 RustPlugin 里定义的聚合 flavor）。
# 它的 abiFilters 含全部 ABI，但 jniLibs 下只放当前 ABI 的 .so 时 AGP 只会打进存在的那个，
# 因此单 ABI 构建用它是安全的，且 task 名稳定（不需要处理 x86_64 这种带下划线的 flavor 名）。
$profileCap = if ($Release) { 'Release' } else { 'Debug' }
$flavorTask = "assembleUniversal$profileCap"
$rustTask = "rustBuildUniversal$profileCap"
$mirrorScript = Join-Path $PSScriptRoot 'gradle-mirror.gradle'

Push-Location $androidDir
try {
    # -x 跳过 RustPlugin 的 BuildTask：它内部会调 `tauri android android-studio-script`，
    # 而那条链路又会走符号链接。Rust 产物我们上一步已经放好了。
    # --init-script 装上国内 Maven 镜像：直连 dl.google.com 会长时间卡在重试。
    & .\gradlew.bat $flavorTask "-x" $rustTask --init-script $mirrorScript --console=plain
    if ($LASTEXITCODE -ne 0) { throw "Gradle 打包失败" }
} finally {
    Pop-Location
}

# ── 定位产出 ───────────────────────────────────────────
$apkDir = Join-Path $androidDir 'app\build\outputs\apk'
$apks = Get-ChildItem $apkDir -Recurse -Filter '*.apk' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match [regex]::Escape($flavor) } |
    Sort-Object LastWriteTime -Descending
if (-not $apks) {
    # 兜底：不带 flavor 名时取最新
    $apks = Get-ChildItem $apkDir -Recurse -Filter '*.apk' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending
}
if (-not $apks) { throw "在 $apkDir 下没有找到 APK" }
$apk = $apks | Select-Object -First 1

# ── release 包签名 ─────────────────────────────────────
# Gradle 的 release 产物是 *-unsigned.apk，无法直接安装。这里用本机 debug keystore 签一下，
# 只用于本机/模拟器验证。正式发布请换成自己的 keystore 并妥善保管。
if ($Release -and $apk.Name -like '*unsigned*') {
    Write-Host "签名 release 包…" -ForegroundColor Green
    $buildTools = Get-ChildItem (Join-Path $env:ANDROID_SDK_ROOT 'build-tools') -Directory |
        Sort-Object { [version]($_.Name -replace '[^\d\.]', '') } -Descending | Select-Object -First 1
    $apksigner = Join-Path $buildTools.FullName 'apksigner.bat'
    $ks = Join-Path $env:USERPROFILE '.android\debug.keystore'
    if ((Test-Path $apksigner) -and (Test-Path $ks)) {
        $signedPath = $apk.FullName -replace '-unsigned\.apk$', '-signed.apk'
        if (Test-Path $signedPath) { Remove-Item $signedPath -Force }
        & $apksigner sign --ks $ks --ks-pass pass:android --key-pass pass:android `
            --ks-key-alias androiddebugkey --out $signedPath $apk.FullName 2>&1 | Out-Null
        if ($LASTEXITCODE -eq 0 -and (Test-Path $signedPath)) {
            $apk = Get-Item $signedPath
            Write-Host "     已用 debug keystore 签名（仅供本机验证）" -ForegroundColor DarkGray
        } else {
            Write-Warning "签名失败，产出的仍是未签名包（不能直接 adb install）"
        }
    } else {
        Write-Warning "找不到 apksigner 或 debug.keystore，跳过签名"
    }
}

Write-Host ""
Write-Host "APK: $($apk.FullName)" -ForegroundColor Cyan
Write-Host ("     {0:N1} MB, 构建于 {1:yyyy-MM-dd HH:mm:ss}" -f ($apk.Length / 1MB), $apk.LastWriteTime) -ForegroundColor DarkGray

# ── 可选安装 ───────────────────────────────────────────
if ($Install) {
    $adb = Join-Path $env:ANDROID_SDK_ROOT 'platform-tools\adb.exe'
    $adbArgs = @()
    if ($Device) { $adbArgs += @('-s', $Device) }
    Write-Host "安装到设备…" -ForegroundColor Green
    & $adb @adbArgs install -r $apk.FullName
    if ($LASTEXITCODE -ne 0) { throw "安装失败（检查设备是否在线：adb devices）" }
    Write-Host "安装完成。启动：" -ForegroundColor Green
    Write-Host "  adb shell am start -n com.invoice_reimbursement.app/.MainActivity"
}
