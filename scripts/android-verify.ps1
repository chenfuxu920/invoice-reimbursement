# 在模拟器/真机上安装并验证 Android APK
#
# 做的事：安装 APK → 冷启动 → 等 WebView 加载 → 截图 → 抓崩溃/错误日志 → 报告进程状态。
# 这是「真的跑起来了吗」的可重复验证，不依赖肉眼。
#
# 用法：
#   .\scripts\android-verify.ps1                                  # 自动找最新 APK + 唯一在线设备
#   .\scripts\android-verify.ps1 -Apk path\to\app.apk -Device emulator-5554
#   .\scripts\android-verify.ps1 -ShotDir docs\android-shots

param(
    [string]$Apk,
    [string]$Device,
    [string]$ShotDir,
    [int]$BootWaitSeconds = 25,
    [switch]$UninstallFirst,
    # 启动后要点的 UI 元素描述（可选，用于冒烟测试导入流程）
    [string]$TapText
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$sdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME }
else { 'E:\Android\SDK' }
$adb = Join-Path $sdk 'platform-tools\adb.exe'
if (-not (Test-Path $adb)) { throw "找不到 adb: $adb" }

if (-not $ShotDir) { $ShotDir = Join-Path $root 'docs\android-shots' }
New-Item -ItemType Directory -Path $ShotDir -Force | Out-Null

$PKG = 'com.invoice_reimbursement.app'
$ACTIVITY = "$PKG/.MainActivity"

# 注意：不要把 adb 参数写成 PowerShell 函数的位置参数。
# `am start -W` 里的 -W 会被 PowerShell 当成 -WarningAction 的简写而报「参数名称存在歧义」。
# 统一用 -AdbArgs 传数组。
function Invoke-Adb {
    param([Parameter(Mandatory)][string[]]$AdbArgs)
    $prefix = @()
    if ($Device) { $prefix = @('-s', $Device) }
    & $adb @prefix @AdbArgs
}

# ── 0. 设备 ────────────────────────────────────────────
$devices = (& $adb devices) -split "`n" | Select-String -Pattern '\s+device$' | ForEach-Object { ($_ -split '\s+')[0] }
if (-not $devices) { throw "没有在线设备。先运行 .\scripts\android-emulator.ps1" }
if (-not $Device) {
    $Device = $devices | Select-Object -First 1
    Write-Host "使用设备: $Device" -ForegroundColor DarkGray
}

# ── 1. 找 APK ──────────────────────────────────────────
if (-not $Apk) {
    $apkDir = Join-Path $root 'src-tauri\gen\android\app\build\outputs\apk'
    $Apk = (Get-ChildItem $apkDir -Recurse -Filter '*.apk' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
    if (-not $Apk) { throw "没找到 APK，先运行 .\scripts\android-apk.ps1" }
}
Write-Host "APK: $Apk" -ForegroundColor Cyan
Write-Host ("     {0:N1} MB" -f ((Get-Item $Apk).Length / 1MB)) -ForegroundColor DarkGray

# ── 2. 安装 ────────────────────────────────────────────
if ($UninstallFirst) {
    Write-Host "卸载旧版…" -ForegroundColor Yellow
    Invoke-Adb -AdbArgs @('uninstall', $PKG) | Out-Null
}
Write-Host "安装…" -ForegroundColor Green
$installOut = Invoke-Adb -AdbArgs @('install', '-r', '-t', $Apk) 2>&1 | Out-String
Write-Host $installOut.TrimEnd() -ForegroundColor DarkGray
if ($installOut -notmatch 'Success') { throw "安装失败：$installOut" }

Invoke-Adb -AdbArgs @('logcat', '-c') 2>&1 | Out-Null

# ── 3. 启动 ────────────────────────────────────────────
Write-Host "启动 $ACTIVITY …" -ForegroundColor Green
$startOut = Invoke-Adb -AdbArgs @('shell', 'am', 'start', '-W', '-n', $ACTIVITY) 2>&1 | Out-String
Write-Host $startOut.TrimEnd() -ForegroundColor DarkGray

# ── 4. 等待 WebView 加载 ───────────────────────────────
Write-Host "等待应用加载（${BootWaitSeconds}s）…" -ForegroundColor Green
Start-Sleep -Seconds $BootWaitSeconds

# ── 4.5 可选：点一个 UI 元素做冒烟测试 ─────────────────
if ($TapText) {
    Write-Host "尝试点击包含「$TapText」的元素…" -ForegroundColor Green
    Invoke-Adb -AdbArgs @('shell', 'uiautomator', 'dump', '/sdcard/ui.xml') 2>&1 | Out-Null
    Invoke-Adb -AdbArgs @('pull', '/sdcard/ui.xml', (Join-Path $env:TEMP 'ui.xml')) 2>&1 | Out-Null
    $ui = Get-Content (Join-Path $env:TEMP 'ui.xml') -Raw -ErrorAction SilentlyContinue
    if ($ui -and $ui -match [regex]::Escape($TapText)) {
        # WebView 内容在 uiautomator 里通常是单个 node，坐标需要从 bounds 里取；
        # 拿不到就点屏幕中央偏上（导入区位置），作为兜底。
        Write-Host "  在 UI 树中匹配到文案，按中心点点击" -ForegroundColor DarkGray
        Invoke-Adb -AdbArgs @('shell', 'input', 'tap', '540', '900') 2>&1 | Out-Null
    } else {
        Write-Host "  UI 树里没匹配到（WebView 内容常不暴露），按预设坐标点击" -ForegroundColor DarkYellow
        Invoke-Adb -AdbArgs @('shell', 'input', 'tap', '540', '900') 2>&1 | Out-Null
    }
    Start-Sleep -Seconds 3
}

# ── 5. 进程 & 前台 Activity ────────────────────────────
$alive = (Invoke-Adb -AdbArgs @('shell', 'pidof', $PKG) 2>&1 | Out-String).Trim()
$hasPid = $alive -match '^\d+'
$actDump = Invoke-Adb -AdbArgs @('shell', 'dumpsys', 'activity', 'activities') 2>&1 | Out-String
$focused = ($actDump -split "`n" | Select-String -Pattern 'topResumedActivity|mResumedActivity' | Select-Object -First 1)?.Line.Trim()

# ── 6. 截图 ────────────────────────────────────────────
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$remoteShot = '/sdcard/invoice-android-verify.png'
$localShot = Join-Path $ShotDir "android-$stamp.png"
Invoke-Adb -AdbArgs @('shell', 'screencap', '-p', $remoteShot) 2>&1 | Out-Null
Invoke-Adb -AdbArgs @('pull', $remoteShot, $localShot) 2>&1 | Out-Null
Invoke-Adb -AdbArgs @('shell', 'rm', '-f', $remoteShot) 2>&1 | Out-Null
$shotOk = Test-Path $localShot

# ── 7. 错误日志 ────────────────────────────────────────
$logRaw = Invoke-Adb -AdbArgs @('logcat', '-d', '-v', 'brief') 2>&1 | Out-String
$errLines = $logRaw -split "`n" | Where-Object {
    $_ -match 'FATAL EXCEPTION|AndroidRuntime|RustStdoutStderr|panic|Uncaught|chromium.*ERROR|net::ERR|TAURI'
} | Select-Object -First 40

# ── 8. 报告 ────────────────────────────────────────────
Write-Host ""
Write-Host "================ 验证结果 ================" -ForegroundColor Cyan
Write-Host ("设备          : {0}" -f $Device)
Write-Host ("进程存活      : {0}" -f $(if ($hasPid) { "是 (pid $alive)" } else { "否 ✗" })) -ForegroundColor $(if ($hasPid) { 'Green' } else { 'Red' })
if ($focused) { Write-Host ("前台 Activity : {0}" -f $focused) }
if ($shotOk) {
    Write-Host ("截图          : {0}" -f $localShot) -ForegroundColor Green
} else {
    Write-Host "截图          : 失败 ✗" -ForegroundColor Red
}

if ($errLines) {
    Write-Host ""
    Write-Host "--- 相关日志（前 40 行）---" -ForegroundColor Yellow
    $errLines | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkYellow }
} else {
    Write-Host "日志          : 未发现崩溃/panic/WebView 错误" -ForegroundColor Green
}
Write-Host "==========================================" -ForegroundColor Cyan
Write-Host ""
Write-Host "看实时日志：" -ForegroundColor DarkGray
Write-Host "  $adb logcat -s RustStdoutStderr:V Tauri:V chromium:V"
