# 启动 Android 模拟器并等待开机完成
#
# 用法：
#   .\scripts\android-emulator.ps1                       # 用默认 AVD，后台启动并等待 boot
#   .\scripts\android-emulator.ps1 -Avd Medium_Phone_API_36.1
#   .\scripts\android-emulator.ps1 -NoWait               # 只启动不等
#   .\scripts\android-emulator.ps1 -Headless             # 无窗口（CI / 只想跑 adb）
#
# 关键坑（已踩）：
# 1. `emulator -list-avds` 在没设 ANDROID_AVD_HOME / ANDROID_SDK_HOME 时会返回空，
#    即使 %USERPROFILE%\.android\avd 下有 AVD。所以本脚本显式设置 ANDROID_AVD_HOME。
# 2. Windows 上 x86_64 镜像需要硬件加速（WHPX / AEHD / HAXM），否则起不来或极慢，
#    脚本启动前会探测并提示。
# 3. `-no-snapshot-load` 走冷启动，避免上次快照状态污染（首次跑最稳）。

param(
    [string]$Avd,

    # 启动后是否等待 sys.boot_completed
    [switch]$NoWait,

    # 无窗口模式
    [switch]$Headless,

    # 等待 boot 的超时秒数
    [int]$TimeoutSeconds = 300
)

$ErrorActionPreference = 'Stop'

# ── 定位 SDK / emulator / adb ──────────────────────────
$sdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME }
else { 'E:\Android\SDK' }

$emulator = Join-Path $sdk 'emulator\emulator.exe'
$adb = Join-Path $sdk 'platform-tools\adb.exe'
if (-not (Test-Path $emulator)) { throw "找不到 emulator: $emulator" }
if (-not (Test-Path $adb)) { throw "找不到 adb: $adb" }

# AVD 搜索路径必须显式给，见文件头说明
$avdHome = Join-Path $env:USERPROFILE '.android\avd'
$env:ANDROID_AVD_HOME = $avdHome
$env:ANDROID_SDK_ROOT = $sdk
$env:ANDROID_HOME = $sdk

# ── 选 AVD ─────────────────────────────────────────────
if (-not $Avd) {
    $avds = & $emulator -list-avds 2>$null | Where-Object { $_ -and $_.Trim() -ne '' }
    if (-not $avds) {
        throw "没有可用的 AVD。先创建一个，例如：sdkmanager --install ""system-images;android-36.1;google_apis_playstore;x86_64"" 然后用 avdmanager create avd 建一个。"
    }
    $Avd = ($avds | Select-Object -First 1).Trim()
    Write-Host "未指定 -Avd，使用第一个可用 AVD: $Avd"
}

# ── 探测硬件加速 ───────────────────────────────────────
$accel = & $emulator -accel-check 2>&1 | Out-String
Write-Host "硬件加速探测: $($accel.Trim())" -ForegroundColor DarkGray
if ($accel -match 'not (installed|working)|HAXM|disabled|failed') {
    Write-Warning "硬件加速不可用，模拟器可能极慢或起不来。可考虑安装 AEHD / 开启 Windows Hypervisor Platform。"
}

# ── 已运行则直接返回 ───────────────────────────────────
$running = & $adb devices 2>$null | Select-String -Pattern '^emulator-\d+\s+device'
if ($running) {
    Write-Host "已有模拟器在线，跳过启动：" -ForegroundColor Yellow
    $running | ForEach-Object { Write-Host "  $($_.Line.Trim())" }
} else {
    $args = @('-avd', $Avd, '-no-snapshot-load', '-no-boot-anim')
    if ($Headless) {
        # 无窗口：GPU 用软件渲染，否则 headless 下没有 GPU 上下文会崩
        $args += @('-no-window', '-gpu', 'swiftshader_indirect')
    } else {
        $args += @('-gpu', 'auto')
    }

    Write-Host "启动模拟器: $emulator $($args -join ' ')" -ForegroundColor Green
    Start-Process -FilePath $emulator -ArgumentList $args -WindowStyle Minimized
}

if ($NoWait) {
    Write-Host "已发起启动（未等待 boot）。用 adb devices 检查状态。"
    exit 0
}

# ── 等待 boot 完成 ─────────────────────────────────────
Write-Host "等待设备上线…" -ForegroundColor Green
& $adb wait-for-device
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
$booted = $false
while ((Get-Date) -lt $deadline) {
    $state = (& $adb shell getprop sys.boot_completed 2>$null | Out-String).Trim()
    if ($state -eq '1') { $booted = $true; break }
    Start-Sleep -Seconds 3
    Write-Host '.' -NoNewline
}
Write-Host ''

if (-not $booted) {
    throw "模拟器在 $TimeoutSeconds 秒内没有完成启动。检查 emulator 窗口或加 -NoWait 后手动排查。"
}

# 关掉动画，后续 UI 自动化/截图更稳
& $adb shell settings put global window_animation_scale 0 2>$null
& $adb shell settings put global transition_animation_scale 0 2>$null
& $adb shell settings put global animator_duration_scale 0 2>$null

$serial = ((& $adb devices) -split "`n" | Select-String -Pattern '^emulator-\d+\s+device' | Select-Object -First 1) -replace '\s+device.*', ''
Write-Host "模拟器已就绪: $($serial.Trim())" -ForegroundColor Green
& $adb shell getprop ro.product.cpu.abi
