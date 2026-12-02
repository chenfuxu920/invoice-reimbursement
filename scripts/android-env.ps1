# Android 交叉编译环境
#
# 用法（在本脚本所在仓库根目录）：
#   . .\scripts\android-env.ps1            # 由当前 PowerShell 会话 source
#   . .\scripts\android-env.ps1 -Target x86_64
#
# 说明：
# - 本机 Android SDK 装在 E:\Android\SDK（adb 已在 PATH，但 emulator/sdkmanager 未加）。
# - NDK 由 sdkmanager 安装到 <SDK>\ndk\<version>，脚本自动挑选最高版本，
#   也可用 -NdkVersion 指定。
# - Tauri Android 的 minSdk 是 24（见 src-tauri/gen/android/app/build.gradle.kts），
#   所以 clang wrapper 用 <triple>24-clang.cmd。
#
# 设计取舍：不写死 NDK 版本。本机装的是 27.2.12479018（r27c），但脚本按目录排序取最新，
# 换机/升级 NDK 后不需要改脚本。

param(
    # 目标 ABI：x86_64（模拟器）/ aarch64 / armv7 / i686
    [ValidateSet('x86_64', 'aarch64', 'armv7', 'i686')]
    [string]$Target = 'x86_64',

    # Android SDK 根目录；默认读 ANDROID_SDK_ROOT / ANDROID_HOME，再退回 E:\Android\SDK
    [string]$SdkRoot,

    # NDK 版本号（如 27.2.12479018）；默认取 ndk 目录下最高版本
    [string]$NdkVersion,

    # JDK 根目录；默认读 JAVA_HOME，再退回本机 Temurin 25
    [string]$JavaHome
)

$ErrorActionPreference = 'Stop'

# ── SDK ────────────────────────────────────────────────
if (-not $SdkRoot) {
    $SdkRoot = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
    elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME }
    else { 'E:\Android\SDK' }
}
if (-not (Test-Path $SdkRoot)) { throw "Android SDK 不存在: $SdkRoot" }

# ── NDK ────────────────────────────────────────────────
$ndkRoot = Join-Path $SdkRoot 'ndk'
if (-not (Test-Path $ndkRoot)) { throw "未找到 NDK 目录: $ndkRoot（请先 sdkmanager --install ""ndk;<version>""）" }
if (-not $NdkVersion) {
    $NdkVersion = Get-ChildItem $ndkRoot -Directory |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1 -ExpandProperty Name
}
if (-not $NdkVersion) { throw "在 $ndkRoot 下没有找到可用的 NDK 版本目录" }
$NdkHome = Join-Path $ndkRoot $NdkVersion
if (-not (Test-Path (Join-Path $NdkHome 'source.properties'))) {
    throw "NDK 不完整（缺 source.properties）: $NdkHome"
}

# ── JDK ────────────────────────────────────────────────
# Gradle 8.14.x 的 Groovy 编译器只认到 Java 24 的 class file 版本，
# 用 JDK 25 会直接报 `Unsupported class file major version 69`。
# 所以按「17~24 优先、25 次之」的顺序挑一个可用的 JDK。
function Get-JavaMajor([string]$jdkPath) {
    $exe = Join-Path $jdkPath 'bin\java.exe'
    if (-not (Test-Path $exe)) { return $null }
    $line = (& $exe -version 2>&1 | Select-Object -First 1) -as [string]
    if ($line -match '"(\d+)') { return [int]$Matches[1] }
    return $null
}

if (-not $JavaHome) {
    $candidates = @()
    if ($env:JAVA_HOME) { $candidates += $env:JAVA_HOME }
    foreach ($base in @('E:\Android\JDK', 'C:\Program Files\Eclipse Adoptium', 'C:\Program Files\Java', "$env:USERPROFILE\.gradle\jdks")) {
        if (Test-Path $base) {
            $candidates += (Get-ChildItem $base -Directory -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
        }
    }
    $picked = $null
    # 先找 17~24
    foreach ($c in $candidates) {
        $maj = Get-JavaMajor $c
        if ($maj -and $maj -ge 17 -and $maj -le 24) { $picked = $c; break }
    }
    # 再看有没有 25+（能用但 Gradle 可能报错）
    if (-not $picked) {
        foreach ($c in $candidates) {
            $maj = Get-JavaMajor $c
            if ($maj) { $picked = $c; break }
        }
    }
    $JavaHome = $picked
}
if (-not $JavaHome) {
    throw "找不到可用的 JDK。请安装 JDK 17~21（Gradle 8.14 不支持 JDK 25 的 class file 版本）。"
}
if (-not (Test-Path (Join-Path $JavaHome 'bin\java.exe'))) { throw "JDK 不可用: $JavaHome" }
$javaMajor = Get-JavaMajor $JavaHome
if ($javaMajor -and $javaMajor -gt 24) {
    Write-Warning "选中的 JDK 主版本是 $javaMajor，Gradle 8.14.x 可能报 'Unsupported class file major version'。建议装 JDK 21。"
}

# ── ABI → Rust triple / NDK clang 前缀 ─────────────────
$abiByTarget = @{
    x86_64  = @{ Triple = 'x86_64-linux-android';        ClangPrefix = 'x86_64-linux-android';        Abi = 'x86_64' }
    aarch64 = @{ Triple = 'aarch64-linux-android';       ClangPrefix = 'aarch64-linux-android';       Abi = 'arm64-v8a' }
    armv7   = @{ Triple = 'armv7-linux-androideabi';     ClangPrefix = 'armv7a-linux-androideabi';    Abi = 'armeabi-v7a' }
    i686    = @{ Triple = 'i686-linux-android';          ClangPrefix = 'i686-linux-android';          Abi = 'x86' }
}
$info = $abiByTarget[$Target]
$Triple = $info.Triple

# ── 导出环境变量 ────────────────────────────────────────
$env:ANDROID_HOME = $SdkRoot
$env:ANDROID_SDK_ROOT = $SdkRoot
$env:NDK_HOME = $NdkHome
$env:ANDROID_NDK_ROOT = $NdkHome
$env:ANDROID_NDK_HOME = $NdkHome
$env:JAVA_HOME = $JavaHome
$env:PATH = "$JavaHome\bin;$SdkRoot\platform-tools;$SdkRoot\emulator;$env:USERPROFILE\.cargo\bin;$NdkHome;$env:PATH"

# cc-rs / cargo 交叉编译链接器（minSdk 24，与 build.gradle.kts 保持一致）
$hostTag = 'windows-x86_64'
$toolchainBin = Join-Path $NdkHome "toolchains\llvm\prebuilt\$hostTag\bin"
if (-not (Test-Path $toolchainBin)) { throw "NDK 工具链目录不存在: $toolchainBin" }

$clang = Join-Path $toolchainBin "$($info.ClangPrefix)24-clang.cmd"
$clangxx = Join-Path $toolchainBin "$($info.ClangPrefix)24-clang++.cmd"
if (-not (Test-Path $clang)) { throw "找不到 NDK clang: $clang" }

$envVarTriple = $Triple.Replace('-', '_')          # cc-rs 用下划线形式的环境变量名
$upperTriple = $Triple.ToUpper().Replace('-', '_') # cargo linker 用大写形式
Set-Item -Path "Env:CARGO_TARGET_${upperTriple}_LINKER" -Value $clang
Set-Item -Path "Env:CC_$envVarTriple" -Value $clang
Set-Item -Path "Env:CXX_$envVarTriple" -Value $clangxx
Set-Item -Path "Env:AR_$envVarTriple" -Value (Join-Path $toolchainBin 'llvm-ar.exe')
Set-Item -Path "Env:RANLIB_$envVarTriple" -Value (Join-Path $toolchainBin 'llvm-ranlib.exe')
if (Test-Path (Join-Path $toolchainBin 'llvm-strip.exe')) {
    Set-Item -Path "Env:STRIP_$envVarTriple" -Value (Join-Path $toolchainBin 'llvm-strip.exe')
}

$env:ANDROID_TARGET_ABI = $info.Abi

# ── Ninja（交叉编译 C/C++ 依赖时需要） ──────────────────
# 背景：恢复 OCR 要从源码编译 MNN（ocr-rs 的 build.rs 用 cmake crate）。
# Windows 上 CMake 会默认挑 Visual Studio 生成器，交叉编译到 Android 时它会去跑
# MSBuild 取 VCTargetsPath 然后失败；必须让 CMake 用 Ninja。
# 系统里通常没有独立安装 Ninja，但 Visual Studio 自带一份。
$ninjaFound = $null
$cmdNinja = Get-Command ninja -ErrorAction SilentlyContinue
if ($cmdNinja) { $ninjaFound = Split-Path $cmdNinja.Source -Parent }
if (-not $ninjaFound) {
    foreach ($cand in @(
            'E:\Visual Studio\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja',
            'C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja',
            'C:\Program Files\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja'
        )) {
        if (Test-Path (Join-Path $cand 'ninja.exe')) { $ninjaFound = $cand; break }
    }
}
if ($ninjaFound) {
    $env:PATH = "$ninjaFound;$env:PATH"
    $env:CMAKE_GENERATOR = 'Ninja'
    $env:NINJA_DIR = $ninjaFound
}

# ── NDK libc++ 搜索路径（仅编译 MNN / 启用 OCR 时需要） ──
# ocr-rs 的 build.rs 对 Android 会 `cargo:rustc-link-lib=c++_static`，
# 但 rustc 不知道 NDK sysroot 在哪，会报：
#   could not find native static library `c++_static`
# 注意：**这里故意不写进 RUSTFLAGS**。RUSTFLAGS 会参与 cargo 的 feature/fingerprint
# 计算，一旦设置就会让所有依赖重编；而且它作用于全部目标，实测会给普通（不带 OCR）
# 的构建引入不确定的链接差异。所以只在 android-apk.ps1 的 -WithOcr 分支里临时注入。
$ndkLibDir = Join-Path $toolchainBin "..\sysroot\usr\lib\$Triple"
$ndkLibDir = [System.IO.Path]::GetFullPath($ndkLibDir)
if (Test-Path $ndkLibDir) {
    $env:ANDROID_NDK_LIB_DIR = $ndkLibDir
}

# ── Cargo target 目录 ───────────────────────────────────
# Android 交叉编译产物很大：实测 target/x86_64-linux-android 单个目录 >10GB
# （MNN 静态库一次就 400MB+，debug 构建带完整调试符号）。若工程放在空间紧张的盘会
# 直接 `error: failed to build archive ... 磁盘空间不足 (os error 112)`。
# 默认把 Android 目标的产物放到 E 盘；想改就预设 CARGO_TARGET_DIR。
if (-not $env:CARGO_TARGET_DIR) {
    $targetRoot = 'E:\cargo-target\invoice-reimbursement-android'
    New-Item -ItemType Directory -Path $targetRoot -Force | Out-Null
    $env:CARGO_TARGET_DIR = $targetRoot
}

Write-Host "Android 环境就绪:" -ForegroundColor Green
Write-Host "  SDK        = $SdkRoot"
Write-Host "  NDK        = $NdkHome"
Write-Host "  JDK        = $JavaHome"
Write-Host "  Target     = $Triple (ABI $($info.Abi))"
Write-Host "  Linker     = $clang"
Write-Host "  TargetDir  = $env:CARGO_TARGET_DIR"
if ($ninjaFound) { Write-Host "  Ninja      = $ninjaFound" }
