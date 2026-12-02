# Android 版构建与运行

本项目是 Tauri 2 桌面应用（Vue 3 + Rust），Android 版通过 **Tauri 2 的移动端能力**复用同一套前端与 Rust 业务代码，只在平台差异处做条件分支。**桌面（Windows）构建与行为完全不受影响**。

> 状态：**Android 版核心功能已在模拟器实测全部通过，包含 OCR 与导出分享。**
> 已验证：APK 构建 → 安装 → 启动 → 中文 UI → 系统文件选择器 → 文件字节上传 → 后端落盘 →
> Excel 账单解析 → **图片发票 OCR 识别 → 结构化解析** → **导出文件走系统分享面板**。
> 剩余可选项见「已知限制」（都是体验优化，不影响功能可用）。

---

## 1. 环境要求

| 组件 | 版本 / 位置 | 说明 |
| --- | --- | --- |
| Rust | 1.92+ | 需安装 Android target：`rustup target add aarch64-linux-android x86_64-linux-android` |
| Android SDK | `E:\Android\SDK` | 需 `platform-tools`、`platforms;android-35`、`build-tools;35.0.0` |
| Android NDK | `27.2.12479018` | `sdkmanager --install "ndk;27.2.12479018"` |
| JDK | 17 ~ 21 推荐 | 本机 Temurin 25 亦可，但若 Gradle 报 class file 版本错误，换 JDK 21 |
| CMake | 3.x（可选） | 仅在编译 MNN（恢复 OCR）时需要 |

本项目 `minSdk = 24`、`compileSdk = 36`、`targetSdk = 36`（见 `src-tauri/gen/android/app/build.gradle.kts`）。

### 安装缺失组件

```powershell
$env:JAVA_HOME = "C:\Program Files\Eclipse Adoptium\jdk-25.0.1.8-hotspot"
$sdk = "E:\Android\SDK"
& "$sdk\cmdline-tools\latest\bin\sdkmanager.bat" --install `
    "ndk;27.2.12479018" "platform-tools" "platforms;android-35" "build-tools;35.0.0"
```

> 若没有 `cmdline-tools`：下载
> `https://dl.google.com/android/repository/commandlinetools-win-11076708_latest.zip`，
> 解压后把其中的 `cmdline-tools` 目录放到 `<SDK>\cmdline-tools\latest`。

---

## 2. 一次性初始化

```powershell
# 1) 前端依赖
npm install

# 2) Rust Android 目标
rustup target add aarch64-linux-android x86_64-linux-android

# 3) 生成 Android 工程（会创建 src-tauri/gen/android，该目录已被 .gitignore 忽略）
. .\scripts\android-env.ps1 -Target x86_64
npx tauri android init --ci
```

`src-tauri/gen/android` 是**生成产物**，不入库。换机器或删掉后重跑 `tauri android init` 即可。

---

## 3. 构建 APK

**推荐用脚本**（它把下面「为什么不用 tauri android build」里的所有坑都绕开了）：

```powershell
# 模拟器（x86_64）debug
.\scripts\android-apk.ps1 -Target x86_64

# 模拟器 release（内嵌前端资源，体积小、可独立安装）
.\scripts\android-apk.ps1 -Target x86_64 -Release

# 真机（arm64）
.\scripts\android-apk.ps1 -Target aarch64 -Release

# 构建完直接装到已连接设备
.\scripts\android-apk.ps1 -Target x86_64 -Install
```

产物：`src-tauri/gen/android/app/build/outputs/apk/universal/{debug,release}/app-universal-{debug,release}.apk`

### 为什么不用 `npx tauri android build`

Tauri CLI 在 Windows 上会把 `target/<triple>/<profile>/lib*.so` **符号链接**到
`gen/android/app/src/main/jniLibs/<abi>/`。创建符号链接需要「开发者模式」或管理员特权
（`SeCreateSymbolicLinkPrivilege`），普通账户直接失败：

```
Failed to create a symbolic link ... Creation symbolic link is not allowed for this system.
```

而**硬链接**（同盘）不需要特权。`scripts/android-apk.ps1` 因此改成四步：
`前端构建 → cargo 交叉编译 → 硬链接/复制 .so 到 jniLibs → 直接调 gradlew`，
并用 `-x rustBuildUniversal<Profile>` 跳过 Gradle 里那个会回调 CLI 的 Rust 任务。
产物与 CLI 完全一致。

### debug 与 release 的关键差异（很重要）

Tauri 判断「前端从哪来」的依据**不是 debug/release profile，而是 `custom-protocol` feature**：

```rust
// tauri/build.rs
let custom_protocol = has_feature("custom-protocol");
let dev = !custom_protocol;   // ← 关键
```

| 构建方式 | 前端来源 | 结果 |
| --- | --- | --- |
| `cargo build`（无该 feature） | `tauri.conf.json` 的 `devUrl` | APK 单独安装必白屏，日志 `Failed to request http://localhost:1420/` |
| `cargo build --features custom-protocol` | `frontendDist`（`dist/`，嵌入二进制） | 独立可安装，不依赖任何服务 |

`tauri build` / `tauri android build` 内部会自动加这个 feature；本项目绕开 CLI 直接调
cargo，所以 `scripts/android-apk.ps1` **默认显式传 `--features custom-protocol`**
（对应 `Cargo.toml` 里的 `custom-protocol = ["tauri/custom-protocol"]`）。
只有想复刻 `tauri android dev` 的连调体验时才用 `-DevMode` 去掉它。

调试连 dev server 时的额外注意：`npm run dev` 默认只监听 IPv6 `::1`，
`adb reverse` 走 IPv4 会连不上，必须 `npm run dev -- --host 127.0.0.1` +
`adb reverse tcp:1420 tcp:1420`。

体积参考：debug 包 ~365 MB（`.so` 带完整调试符号），release 包 **~22 MB**
（LTO + strip）。release 产物默认 `*-unsigned.apk`，脚本会用本机 debug keystore
签一份 `*-signed.apk` 供本机验证。

**ABI 怎么选**：

| 场景 | ABI | 参数 |
| --- | --- | --- |
| Windows 上的模拟器 | `x86_64` | `-Target x86_64` |
| 真实安卓手机 | `aarch64` | `-Target aarch64` |

> 注意：**OCR 恢复之前，模拟器只能用 x86_64**。原因见「恢复 OCR」一节。

---

## 4. 启动模拟器并安装

```powershell
# 启动模拟器（脚本会处理 ANDROID_AVD_HOME、等待开机完成、关动画）
.\scripts\android-emulator.ps1

# 安装并启动
$adb = "E:\Android\SDK\platform-tools\adb.exe"
& $adb install -r "src-tauri\gen\android\app\build\outputs\apk\x86_64\debug\app-x86_64-debug.apk"
& $adb shell am start -n com.invoice_reimbursement.app/.MainActivity

# 看日志
& $adb logcat -s RustStdoutStderr:V Tauri:V chromium:V | Select-String -Pattern "invoice|panic|error"
```

`-Headless` 可无窗口运行；`-NoWait` 只启动不等待。

### 关于本机的 AVD 坑

`emulator -list-avds` 在未设置 `ANDROID_AVD_HOME` 时会返回**空**（即使 `%USERPROFILE%\.android\avd` 下有 AVD）。`scripts/android-emulator.ps1` 已处理。

---

## 5. 代码层面的平台差异（改了什么）

### 5.1 Rust 侧

| 位置 | 改动 | 原因 |
| --- | --- | --- |
| `Cargo.toml` | `reqwest` 改用 `rustls-tls` | Android 没有 OpenSSL 开发包，`native-tls`→`openssl-sys` 交叉编译直接失败 |
| `Cargo.toml` | 移除 `medpdf` | 它的 `font-kit` 传递依赖拉 `fontconfig`/`freetype`，Android 无这些 native 库。本项目只用它的两个与字体无关的函数，已等价实现 |
| `src/pdf/medpdf_compat.rs` | **新增** | 逐行等价实现 `create_blank_page` / `insert_content_stream`（含 q/Q 配平），保证导出 PDF 行为不变 |
| `Cargo.toml` | `ocr-rs` 移到 `[target.'cfg(not(target_os = "android"))'.dependencies]`，新增 `ocr` feature | Android 不编译 MNN |
| `build.rs` | 生成 `cfg(ocr_available)` | 让业务代码只判断「OCR 能否用」，不散落平台条件 |
| `src/ocr/engine.rs` | 双实现 | `ocr_available` 时是真的 PaddleOCR 引擎；否则 stub：`health()` 恒 false、`recognize_*` 返回明确错误。**PDF 文字层解析不经过这里，不受影响** |
| `src/platform/mod.rs` | **新增** | 跨平台文件桥：`stage_input_file_bytes`（字节落盘成真实路径）、`get_export_dir`、`publish_output_file` |
| `src/lib.rs` | 新增 3 条命令 | `stage_input_file_bytes` / `get_export_dir` / `publish_output_file` |
| `src/lib.rs` | `open_file_with_system` 在移动端返回明确错误 | 移动端没有「用其他程序打开本地文件」的通用能力 |

### 5.2 前端侧

- Android 上**不再使用** `plugin-dialog` 的 `open()` 选文件（它只返回 `content://` URI），改用 WebView 原生 `<input type="file">`，拿 `File` 对象直接读字节。
- Android 上隐藏「检查更新」「GitHub」入口，短路 updater 调用（移动端不支持自更新）。
- 移动端跳过拖放事件注册（Android 无拖拽）。

### 5.3 为什么输入走「字节通道」而不是 JNI

Android 文件选择器只给 `content://` URI，Rust 的 `std::fs` 打不开。两条路：

1. **JNI**：拿 `ContentResolver` 复制到私有目录。但 Tauri 2 没有公开的 Android context API，只能自己定义 `JNI_OnLoad` 抢符号、或写需要修改 `gen/android` 的 Kotlin 插件（而 `gen/android` 是生成物、被 gitignore）。风险高。
2. **字节通道**（采用）：WebView 的 `<input type="file">` 由 wry 的 `RustWebChromeClient.onShowFileChooser` 完整支持，前端拿到的 `File` 可直接 `arrayBuffer()`，**同时还能拿到文件名（含扩展名）**——而 `content://` URI 恰恰拿不到扩展名，会破坏「发票 / 行程单 / 账单」的类型判定。

---

## 6. 已知限制

| 限制 | 影响 | 现状 |
| --- | --- | --- |
| **发票原件是缓存路径** | 系统清理 `cache/` 后，历史发票的「查看原图」会失效 | 建议后续把导入文件落到 `app_data_dir` 持久目录，或识别后归档 |
| **OCR 模型不随 APK 打包** | 首次使用需在「设置 → OCR 识别服务 → 下载 OCR 模型」拉取（约 20 MB） | 可后续放进 `bundle.resources` 并调整 `find_models_dir` |
| **`ocr-rs` 用 vendor 版本** | 上游升级需手动同步 | 只改了两处依赖声明（裁掉 avif/imageproc 的 `image/default`）+ 两行 STL 链接参数，文件头有 `ponytail:` 注释 |
| **`gen/android` 是生成物** | 重新 `tauri android init` 后 Kotlin 桥/manifest 改动会丢 | `scripts/android-apk.ps1` 每次构建都会幂等重建（复制 `ShareBridge.kt`、patch `MainActivity`、追加 proguard 规则），所以只需重跑脚本 |
| 移动端不支持自更新 | 无（已在 UI 隐藏入口） | — |

---

## 7. 启用 OCR（MNN x86_64）

`ocr-rs` 的 `build.rs` 里，预编译 MNN 只发布 **android-arm64-v8a / android-armeabi-v7a**，
没有 x86_64。所以：

- **真机（arm64）**：无需额外准备，预编译包会自动下载。
- **模拟器（x86_64）**：必须用 NDK 从源码编 MNN。**该路径已实测跑通**，配方如下。

### 7.1 一次性准备

```powershell
# 1) 取 MNN 源码（GitHub 直连常被重置，用 gitee 镜像）
git clone --depth=1 --branch 3.4.1 https://gitee.com/mirrors/MNN.git E:\Android\mnn\MNN

# 2) Ninja：CMake 交叉编译到 Android 不能用 Visual Studio 生成器
#    （会去跑 MSBuild 取 VCTargetsPath 然后失败）。Visual Studio 自带一份，
#    scripts/android-env.ps1 会自动把它加进 PATH 并设 CMAKE_GENERATOR=Ninja。

# 3) NDK 的 libc++ 搜索路径：ocr-rs 对 Android 会 rustc-link-lib=c++_static，
#    但 rustc 不知道 NDK sysroot，报 `could not find native static library c++_static`。
#    scripts/android-env.ps1 会自动往 RUSTFLAGS 里加：
#      -L native=<NDK>/toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/<triple>
```

### 7.2 构建带 OCR 的 APK

```powershell
.\scripts\android-apk.ps1 -Target x86_64 -Release -WithOcr
# 或指定 MNN 位置
.\scripts\android-apk.ps1 -Target x86_64 -Release -WithOcr -MnnDir E:\Android\mnn\MNN
```

脚本做的事：
1. 检查 `MNN_SOURCE_DIR`（默认 `E:\Android\mnn\MNN`）里有 `CMakeLists.txt`
2. 导出 `MNN_SOURCE_DIR` / `CMAKE_GENERATOR=Ninja`
3. **仅在此时**往 `RUSTFLAGS` 注入 `-L native=<NDK sysroot>/usr/lib/<triple>`
4. cargo 传 `--features pdfplumber,custom-protocol,ocr`
5. 额外把 NDK 的 `libc++_shared.so` 打进 `lib/<abi>/`

### 7.3 打包/运行时踩到的三个坑（都已修，记录备查）

启用 OCR 时，`libinvoice_reimbursement_lib.so` 会从 19.4 MB 涨到 25 MB+，同时引入了
`image`（含 avif）、`imageproc`、`ravif/rav1e`、MNN 静态库和 C++ 运行时。这条链上有三个
独立的坑，任何一个不修都会让应用**启动即 SIGSEGV**（且崩溃点在 linker 的 `call_constructors`，
即 .so 加载阶段的 C++ 全局构造函数，看日志完全看不出是哪个 crate）。

**坑 1：`rav1e` 的 SIMD 静态初始化在 x86_64 Android 上崩溃**

`ocr-rs` 依赖 `image` / `fast_image_resize` / `imageproc`，它们的**默认 features** 会启用
`image` 的 `avif`，进而拉入 `ravif → rav1e`（AV1 编码器）。rav1e 的
`transform::inverse::av1_idct64` 在 `.so` 加载期做 SIMD 分派，x86_64 Android 上直接空指针。

修法（`src-tauri/vendor/ocr-rs`，见坑 2 的 vendor 说明）：
- `[dependencies.image] default-features = false, features = ["bmp","jpeg","png","tiff","webp"]`
- `[dependencies.imageproc] default-features = false, features = ["rayon"]`
  —— 因为 `imageproc` 的 `default` 里**显式**写了 `image/default`，只改 image 不够。

修完 `cargo tree -i rav1e` 应为「did not match any packages」。

**坑 2：静态 libc++ 与 Android bionic 冲突**

`ocr-rs` 的 `build.rs` 对 Android 用 `ANDROID_STL=c++_static` 且
`cargo:rustc-link-lib=c++_static`。这会把静态 libc++ 的实现符号
（`getauxval`、`__cxa_atexit`、`operator new` 等）**一起塞进我们的 `.so`**，
与 bionic 的同名实现打架，表现同样是加载期 SIGSEGV。

修法：vendor 一份 `ocr-rs`（`src-tauri/vendor/ocr-rs`，共 246 KB，只含 `src/ cpp/ build.rs Cargo.toml`），
把它改成 `ANDROID_STL=c++_shared` + `cargo:rustc-link-lib=dylib=c++_shared`，
并把 NDK 的 `libc++_shared.so` 一起打进 APK（`scripts/android-apk.ps1` 的 `-WithOcr` 分支已自动做）。

于是也不再需要往 `RUSTFLAGS` 里塞 `-L native=<NDK sysroot>` 了 —— 那个 hack 只在链静态
libc++ 时才需要，而且实测它会给**不带 OCR** 的构建也引入同样的崩溃（cargo 因 fingerprint
变化重编全部依赖），所以现在彻底去掉了。

> vendor 的代价：`ocr-rs` 升级需要手动同步上游改动。这里只改了两处依赖声明和两行链接参数，
> 业务代码零改动；文件头都写了 `ponytail:` 注释说明原因。

**坑 3：`libc++_shared.so` 必须随 APK 打包**

即使改成 shared，`lib/<abi>/` 里没有 `libc++_shared.so` 也会
`UnsatisfiedLinkError: library "libc++_shared.so" not found`。脚本已自动从
`$NDK/toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/<triple>/libc++_shared.so`
拷到 `jniLibs/<abi>/`。

### 7.4 排查这类崩溃的方法（可复用）

Android 上「启动即崩、日志只有 FATAL EXCEPTION 或一个 SIGSEGV」时：

```powershell
# 1) 拉 tombstone
adb pull /data/tombstones/tombstone_XX D:\tmp\
# 2) 看 backtrace 的 pc 行
#    #00 pc 0000000001837720  .../base.apk (offset 0x280000) (getauxval+16)
# 3) 关键：**pc 就是 .so 内的文件偏移**（不要减 offset 0x280000，那个是 .so 在 APK 里的位置）
#    用「未 strip」的 .so 解符号
cargo build ... --config 'profile.release.strip=false'   # 项目 release profile 默认 strip=true
llvm-addr2line -e <so> -f -C 0x1837720
# 或者更省事，用 NDK 自带工具（要求 <sym>/<abi>/<libname>.so 目录结构）
$NDK\ndk-stack.cmd -sym <symdir> -dump tombstone_XX
```

> 验证偏移语义的小技巧：`llvm-nm <so> | findstr getauxval`，看符号地址是否与 tombstone
> 的 pc 是同量级 —— 相同就说明 pc 是文件偏移。

### 7.5 模型文件与部署

OCR 需要三个文件：`PP-OCRv5_mobile_det.mnn`、`PP-OCRv5_mobile_rec.mnn`、`ppocr_keys_v5.txt`，
源码目录是 `src-tauri/models/`。运行时按以下顺序找（`ocr/model_downloader.rs::models_dir_candidates`）：

1. `app_data_dir()/models`
2. **`/data/data/<pkg>/files/models`**（Android 兜底；`adb run-as` 可写，方便侧载验证）
3. `/storage/emulated/0/Android/data/<pkg>/files/models`、`/sdcard/Android/data/<pkg>/files/models`
4. `resource_dir()/models`（打包内置）

> 两个关键坑：
> 1. `tauri.conf.json` 的 `identifier` 是 `com.invoice-reimbursement.app`（连字符），而 Android 的
>    `applicationId` 是 `com.invoice_reimbursement.app`（下划线）—— Tauri 生成 Android 工程时把
>    `-` 换成了 `_`。代码里拼路径必须做同样归一化，否则永远拼不中。
> 2. 实测 `app.path().app_data_dir()` 在 Android 上返回 `/data/user/0/<pkg>`
>    （**没有 `files` 子目录**），只靠它会 miss —— 这也是上面列多个候选的原因。

**侧载模型做验证**（release 包也行：先用 debug buildType 装一次，之后 `adb install -r` 覆盖成
release 包时应用数据会保留）：

```powershell
$adb = "E:\Android\SDK\platform-tools\adb.exe"
& $adb shell "mkdir -p /data/local/tmp/ocr"
& $adb push src-tauri\models\PP-OCRv5_mobile_det.mnn /data/local/tmp/ocr/
& $adb push src-tauri\models\PP-OCRv5_mobile_rec.mnn /data/local/tmp/ocr/
& $adb push src-tauri\models\ppocr_keys_v5.txt        /data/local/tmp/ocr/
& $adb shell "chmod 644 /data/local/tmp/ocr/*"
& $adb shell "run-as com.invoice_reimbursement.app mkdir -p files/models"
& $adb shell "run-as com.invoice_reimbursement.app sh -c 'cp /data/local/tmp/ocr/* files/models/'"
```

成功时启动日志：

```
[ocr] probe models dir: /data/data/com.invoice_reimbursement.app/files/models -> exists=true
OCR engine initialized from: /data/data/com.invoice_reimbursement.app/files/models
```

普通用户路径是应用内「设置 → OCR 识别服务 → 下载 OCR 模型」（写入 `app_data_dir/models`）。

---

## 7.6 导出与分享（Kotlin + JNI 桥）

Android 上没有「另存为」对话框，把文件交给用户的唯一正规做法是
**`FileProvider` 生成 `content://` URI + `ACTION_SEND` 分享面板**，两者都必须在 Java 层调用。

**为什么不走纯前端**：先实测过 WebView 的 `navigator.share` —— Tauri Android 的 WebView
里不可用；wry 也没实现 `Web Share` 或 `DownloadListener`。**为什么自己不写 `JNI_OnLoad`**：
那时 Activity 还不存在，仍要反射 `ActivityThread` 这类 hidden API。最终用「Kotlin 主动交给
Rust」的单向注册：

```
MainActivity.onCreate  → ShareBridge.init(this) → nativeSetActivity(activity)
                                                   （Rust 存 JavaVM + Activity + ShareBridge 类的全局引用）
publish_output_file    → android_share::share_file()
                       → ShareBridge.shareFile(path, mime, title)   （Rust 反调静态方法）
                       → FileProvider.getUriForFile + ACTION_SEND → 系统分享面板
```

| 文件 | 作用 |
| --- | --- |
| `src-tauri/android/ShareBridge.kt` | Kotlin 桥（入库；构建时复制进 `gen/android`） |
| `src-tauri/src/platform/android_share.rs` | JNI 实现（缓存类引用、反调、清理 pending exception） |
| `scripts/android-apk.ps1` | 复制 Kotlin、幂等 patch `MainActivity`、追加 proguard keep 规则 |

### 这条链上踩过的三个坑

1. **`FindClass` 在 native 线程上找不到 app 的类**。Rust 侧在 `std::thread` 里调
   `FindClass("com/invoice_reimbursement/app/ShareBridge")` 会抛
   `ClassNotFoundException` —— native 创建的线程用的是**系统 ClassLoader**。
   **而且这个 pending exception 不清会直接让进程 FATAL EXCEPTION**。
   修法：在 `nativeSetActivity`（Java 主线程）里 `FindClass` 并缓存 `GlobalRef`，
   反调时直接用缓存的类；同时所有 JNI 失败路径都调 `exception_describe()` + `exception_clear()`。
2. **R8 把桥类裁掉了**。Tauri 的 Android 模板 release 构建是
   `isMinifyEnabled = true`；`ShareBridge` 没有任何 Kotlin 调用者，被 R8 整个移除，
   表现为 `java.lang.NoSuchMethodError: no static method ...ShareBridge;.shareFile(...)`
   （类能找到、方法找不到）。修法：类和方法都加 `@androidx.annotation.Keep`，
   并在 `app/proguard-rules.pro` 里加 `-keep class ...ShareBridge { *; }` 双保险。
3. **JNI 名称里的包名编码**。包名 `com.invoice_reimbursement.app` 的 `_` 在 JNI 里要写成
   `_1`，即 `Java_com_invoice_1reimbursement_app_ShareBridge_nativeSetActivity`
   （与 tauri-build 的 `TAURI_ANDROID_PACKAGE_NAME_PREFIX` 一致）。

导出的文件写到 `cacheDir/exports/`，命中 `res/xml/file_paths.xml` 里已有的
`<cache-path path=".">`，所以不需要新增 provider 配置。

> 验证方式：临时在 `setup` 里起个线程，8 秒后生成一个 txt 并调用 `publish_output_file`，
> 实测弹出系统分享面板（`ChooserActivityLauncher`，显示 "Sharing 1 file"）。验证完已移除探针。

---

## 7.7 选择文件夹（SAF，Android 独有）

桌面端「全局导入」选的是**文件夹**（`plugin-dialog` 的 `open({ directory: true })`，
后端 `collect_files` 递归展开）。Android 上这条路走不通：

| 尝试 | 结果 |
| --- | --- |
| `<input type="file" webkitdirectory>` | ❌ Android WebView 会**退化成普通文件选择器**（实测弹出的是文件列表，没有「Use this folder」） |
| `tauri-plugin-dialog` 的 `open({directory:true})` | ❌ Android 实现只发 `ACTION_GET_CONTENT`，源码里还留着 `// TODO: ACTION_OPEN_DOCUMENT ??` |
| wry 的 `onShowFileChooser` | ❌ 同样只走 `createIntent()`（文件） |

所以自己走 SAF：

```
[前端] 全局导入 → invoke('pick_input_directory')
                    ↓
[Rust]  spawn_blocking → DirPicker.requestPick() ──JNI反调──▶ [Kotlin] launcher.launch(null)
                    ↓                                                  ↓
              mpsc channel 等待                          ACTION_OPEN_DOCUMENT_TREE 系统目录选择器
                    ↑                                                  ↓
[Rust] nativeDeliverPaths(paths) ◀──JNI回调──────── [Kotlin] 递归遍历 + 复制到 cacheDir/imports
                    ↓
[前端] handleInvoiceFiles(paths)  ← 与桌面完全同一条链路（collect_files 展开）
```

**为什么是「复制到 cache」而不是把 `content://` 交给 Rust**：`content://` 树只有 Java 侧
（`DocumentsContract`）能读，而 Rust 以及下游的 pdfplumber / calamine / OCR 都只认文件系统
路径。复制之后整条链路与桌面版一致，前端不需要任何平台分支。

**相关文件**：

| 文件 | 作用 |
| --- | --- |
| `src-tauri/android/DirPicker.kt` | SAF 目录选择 + 递归遍历复制（用 framework 的 `DocumentsContract`，**不依赖 androidx.documentfile**，因为 Tauri 模板没引它） |
| `src-tauri/src/platform/android_dir_picker.rs` | JNI 桥（注册 JavaVM/类引用、mpsc 等待、超时 180s） |
| `src-tauri/android/MainActivity.kt` | 注册 `OpenDocumentTree` launcher（**整份模板覆盖**进 gen/android，不再用正则打补丁） |
| `src/composables/filePicker.ts` | `pickDirectory()`，桌面返回空数组 |

遍历策略：最大深度 6 层、最多 500 个文件、单次写入上限 512 MB、只收 pdf/ofd/xml/xlsx/xls/csv/jpg/jpeg/png/bmp/tif/tiff/webp。

### 缓存不累积（按内容哈希去重）

早期实现用 `UUID.randomUUID() + 原名` 命名，**每导入一次就多一份副本**：反复导入同一个
文件夹，`cacheDir/imports` 会线性膨胀（500 × N 个文件），且同一份发票会被下游重复解析。

现在的布局：

```
cacheDir/imports/<sha256 前 16 位>/<原文件名>
   5f3a9c1e7b2d4a80/成都博朗君悦_2566.55.pdf
   5f3a9c1e7b2d4a80/成都博朗君悦_2566.55.pdf   ← 剪贴板里的同一份，复用上面那份
```

三件事一起解决：

| 问题 | 做法 |
| --- | --- |
| 重复导入同一目录 | 目录名是**文件内容的 SHA-256**（取前 8 字节 = 64 bit），目标已存在且长度一致就直接复用，不重新拷贝 |
| 同一文件改名/在多个子目录各一份 | 内容相同 → 哈希相同 → 落到同一个路径，`LinkedHashSet` 保证只回传一次，下游只解析一遍 |
| 跨会话累积 | 前端 store **完全不持久化**（`src/stores/` 里没有任何 `persist`/`localStorage`），进程重启后旧路径全部失效 → 进程首次 `init` 时 `deleteRecursively()` 清空整个 `imports` |

两个实现细节：

- **文件名保持原样**。后端用 `Path::file_name()` 取末段当展示名（`invoice_pipeline.rs`
  的 `build_itinerary_doc` 等），多一层哈希目录不影响 UI，不会出现 `a1b2c3d4_发票.pdf`。
- **原子落盘**。先写 `.part_<uuid>` 临时文件、边写边算哈希，写完再 `renameTo` 到最终位置；
  中途失败（权限撤销、存储抖动）时 `finally` 删掉半截文件，不会让下游拿个截断的 PDF 去
  当发票解析。

> 为什么**不能**每次 pick 前清空 `imports`：进程内多次「全局导入」是**增量**的，先前导入的
> 文件仍被前端 store 引用（查看详情、导出报表要读），清掉会让这些路径失效。所以只能靠
> 内容去重，清理只发生在进程启动那一刻。

### 这条链上踩的五个坑

1. **`launcher.launch()` 必须在主线程**。Rust 是在 `spawn_blocking` 的后台线程里反调的，
   直接在后台线程调 `launch()` 会抛异常，前端 catch 后**静默退化成多选文件**（表现为「点了
   全局导入还是文件选择器」）。修法：Kotlin 侧 `activity.runOnUiThread { launch() }`。
2. **Kotlin 不允许 inline lambda 里 `continue`**（`The feature "break continue in inline lambdas"
   is experimental`）。`cursor.use { }` 和 `?: run { }` 都是 inline lambda —— 改用
   `try/finally` 手动 `close()`，以及 `if (x == null) { ...; continue }`。
3. **`DocumentsContract` 而不是 `DocumentFile`**：`androidx.documentfile:documentfile` 没有
   被 Tauri 模板引入，用 framework 的 `DocumentsContract.buildChildDocumentsUriUsingTree`
   + `ContentResolver.query` 递归，零额外依赖。
4. **「USE THIS FOLDER」灰掉的真正原因不是触摸问题**。Android 11+ **禁止选择存储根目录**
   （`/sdcard`）和 **Download 根目录** —— 选中它们时界面上方会显示「Can't use this folder /
   To protect your privacy, choose another folder」，底部按钮 `enabled="false"`，所以怎么点都没
   反应。必须进到**子目录**（如 `Download/invoice-test`）才能选。判断方法：`adb shell
   uiautomator dump` 后看 `<node text="USE THIS FOLDER" ... enabled="...">`，一分钟就能排除，
   别再怀疑模拟器输入层。
5. **SAF 不依赖 MediaStore**。它走的是 `ExternalStorageProvider`（直接列文件系统目录），所以
   `adb push` / `adb shell mkdir` 创建的文件在目录选择器里**能正常看到**，不需要先
   `content call --uri content://media/external/file --method scan_file` 去建索引
   （早期文档里那条结论是错的）。

> **端到端已验证**（模拟器 Medium_Phone_API_36.1，`/sdcard/Download/invoice-test` 下 13 个
> 真实发票/账单文件，见 §9.1）：
>
> | 步骤 | 实测日志 / 结果 |
> | --- | --- |
> | 选 `Download/invoice-test` | `DirPicker: 本次新写入 971 KB` → `从目录收集到 13 个文件` |
> | Rust 收到 | `[dirpicker] 收到 13 个文件路径` |
> | 缓存布局 | 13 个 `<hash>/<原名>` 目录、13 个文件、共 1168 KB |
> | **再导入一次同一目录** | `本次新写入 0 KB`（全部命中缓存），文件数 13→13、体积 1168→1168 KB |
> | 重启 App | `清理上次会话的导入副本: 13 个文件`，`cache/imports` 整个消失，cache 回到 428 KB |
>
> 截图：选到被禁选的根目录时的提示见 [dir-05-sdcard.png](android-shots/dir-05-sdcard.png)，
> 选中目录后的权限确认框见 [dir-06-allow.png](android-shots/dir-06-allow.png)。

---

## 7.8 分享到应用 / 用应用打开（intent filter）

需求：在微信、邮箱、文件管理器里直接把文件**分享**给本应用，或者在文件管理器里点
「用发票报销助手打开」，文件就进收集箱 —— 不用先把票据攒到一个文件夹再一次性导入。

### 数据流

```text
其它 App ──ACTION_SEND / SEND_MULTIPLE / VIEW──▶ MainActivity
   ├─ 冷启动：onCreate(intent)
   └─ 已在前台：onNewIntent(intent)      ← launchMode="singleTask"，不实现就丢掉热分享
        │
        ▼
ShareIntent.kt  把 content:// 复制到 cacheDir/share-inbox/<uuid>_<原名>
        │
        ▼  nativeDeliverShared(paths)     [JNI]
android_share_intent.rs  推进队列 + emit("library://shared")
        │
        ▼
前端  take_shared_files() 取走 ─▶ intakeFiles()（入库 + 后台解析）
```

### intent-filter 由构建脚本注入

`gen/android` 是生成物，manifest 里又有 `${applicationId}` 等占位符，整份覆盖会绑死
Tauri 模板版本。所以 `scripts/android-apk.ps1` 只往 MainActivity 的 `</intent-filter>`
之后插一段固定 XML，**幂等**（已存在 `android.intent.action.SEND` 就跳过）。

能接的 MIME：`application/pdf`、`image/*`、两种 Excel、`text/csv`、`application/xml`、
`text/xml`、`application/octet-stream`。**故意不用 `*/*`** —— 那会让本应用出现在所有
分享菜单里（视频、纯文本…），体验很差。

### 为什么「队列 + 事件」两条通道都要

冷启动时 Activity 的 `onCreate` 可能早于 Rust 的 `setup()`，也早于 WebView 里的
`listen()`。只发事件会**丢**；只放队列则应用已在前台时前端**不知道该去取**。

所以：队列保证不丢，事件保证及时。前端**先 `await listen()` 再 `take_shared_files()`**，
把窗口期关掉；`take` 是原子的，两条通道不会重复处理同一批文件。

### 这条链上踩的四个坑

1. **`onNewIntent` 必须实现**。`launchMode="singleTask"` 下应用已在前台时 Activity 不会
   重建，新 intent 只送到 `onNewIntent`（不是 `onCreate`）。不实现就丢掉所有「热分享」。
2. **同一个 intent 会被处理两次**。进程被回收后恢复、或从最近任务重新打开时，`onCreate`
   会拿着**同一个 intent** 再跑一遍。修法：处理前先把 `action` / `data` / `EXTRA_STREAM`
   清掉，标记为已消费。
3. **JNI 函数名里的下划线要按规则编码**。包名 `invoice_reimbursement` 在 JNI 里必须写成
   `invoice_1reimbursement`（`_` → `_1`），否则运行时报 `NoSuchMethodError`。
   `ShareBridge` / `DirPicker` / `ShareIntent` 三个桥都是同一个坑。
4. **R8 会裁掉没有 Kotlin 调用者的桥类**。`@Keep` 注解 + 构建脚本里的显式
   `-keep class ... { *; }` 双保险，缺一个在 release 包上就会 `ClassNotFoundException`。

---

## 7.9 文件库与状态持久化

早期模型是「选文件 → 立刻解析 → 结果只存在内存里」：关掉 App 全丢，也回答不了
「我到底收过哪些文件」。现在改成**收集与解析解耦**：

```text
收（分享 / 选文件 / 选文件夹 / 拖拽）
   └─▶ 文件库（后端持久化 · 内容去重 · 可批量导出）
          └─▶ 解析（后台）
                 └─▶ 发票 / 账单 / 匹配（业务状态，整体快照持久化）
```

### 存储布局

```text
<app_data_dir>/                      # Android: /data/data/<pkg>（Tauri 的 appDataDir = getDataDir()）
  library/
    index.json                       # 文件元数据（library.rs 维护）
    blobs/<sha256 前 16 位>/<原文件名>   # 文件本体
  state.json                         # 业务状态快照（state.rs 只管读写）
```

> 路径要按实际打印的来，别想当然写成 `/data/data/<pkg>/files` —— Tauri v2 的
> `app_data_dir()` 在 Android 上映射的是 `getDataDir()`，不是 `getFilesDir()`。
> 调试时用 `adb shell run-as <pkg> find . -name index.json` 一查就知道。

**为什么不用 `cacheDir`**：`cacheDir` 会被系统在存储紧张时清、用户点「清除缓存」也会清。
原始发票不能放那儿。早先 `DirPicker` 复制的就是 `cacheDir/imports`，只适合做中转。

### 去重与中转清理

`blobs/<内容哈希>/<原名>`：同一份文件被分享多次、改名、放在不同目录，都只存一份。
文件名保留原样（哈希目录已经隔离了重名），UI 和批量导出都是用户认得的名字。

入库时如果来源在 **cache 目录**下（分享 / 选择器的中转副本），顺手删掉
—— 否则等于换个地方继续累积。

### 状态快照

前端各 store 的响应式状态整体序列化进 `state.json`：

| 策略 | 做法 | 为什么 |
| --- | --- | --- |
| 防抖 | 600ms | 批量解析会连续触发几百次变更，不能每张发票写一次盘 |
| 切后台立即落盘 | `visibilitychange === 'hidden'` | Android 后台进程随时可能被回收，等不起防抖 |
| 原子写 + 锁 | `.tmp` + rename + `Mutex` | 进程被杀不会留下半个 JSON 把状态读废 |
| 版本号 | `version` 不符直接丢弃 | 不做半吊子迁移——结构变了宁可空着从新开始 |
| 排除瞬时字段 | `loading` / `progress` 不存 | 否则下次启动 UI 卡在加载态 |

`library.files` **不存**：它是后端的镜像，启动时 `library.refresh()` 重拉，权威永远在后端。
但 `library.fileStates`（逐文件识别状态）要存，那是纯前端产生的业务状态。

### 批量导出原始文件

选中的文件在**后端**打包成 zip（同名条目自动改名 `名字(2).pdf`），再走
`platform::publish_output_file` 发布 —— Android 弹系统分享面板、桌面直接落导出目录，
和普通导出（报销单 / 对照表）是同一条通道。

### 按行程打包原始素材

「已收文件」是文件视角；报销要交付的是「这趟出差的原始票据」。行程详情页顶部的
**打包原始素材**把一趟行程用到的原件重新归拢成一个 zip（`src-tauri/src/trip_materials.rs`）：

```text
行程原始素材_成都_20260506-20260515.zip
  ├ 素材清单.txt        ← 行程摘要 + 逐文件归类 + 缺失说明
  ├ 发票/...           ← invoice.source.path
  ├ 行程单/...         ← invoice.itinerary_file（只有文件名，后端按名回文件库找）
  ├ 水单/...           ← invoice.water_bills
  └ 账单/...           ← 文件库里全部账单文件（整份账单，不按行程拆）
```

- **为什么解析放后端**：三类引用的确定性不一样 —— 发票有绝对路径，行程单只有文件名
  （`doc.file_name`），水单可能指向已被清掉的缓存。统一规则：路径还在就直接用 →
  否则按文件名回 `library/index.json` 找（同名取最新入库）→ 都没有就进 `missing`，
  绝不编造空包。同一份原件被多个条目引用时按真实路径只打一次。
- **两端交付**：桌面先弹「另存为」拿 `output_path`（缺 `.zip` 会自动补上）；Android
  不传，后端写到 `cache/exports` 后走 `publish_output_file` 弹分享面板（MIME 由
  `android_share::mime_for` 给出 `application/zip`）。
- **缺失不致命**：原件找不到时导出照常完成，界面提示「N 个原件已不在文件库，未打包」，
  清单里也逐条列出，方便回去重新导入。

> **已知缺口**：水单走的是「选择文件 → 缓存中转」，没有经过 `library_add` 入库
> （见 `WaterBillManager.vue`），Android 上缓存被系统清掉后水单原件会丢。打包时它会被
> 计入「未打包」而不是静默漏掉；要长期留存需要让添加水单时一并入库。

### 实测记录（模拟器 Medium_Phone_API_36.1）

| 步骤 | 结果 |
| --- | --- |
| 分享 PDF（`am start -a SEND` + 自家 FileProvider URI） | `ShareIntent: 收到 1 个分享文件` → `[share-intent] 收到 1 个分享文件，等待前端取走` |
| 前端取走并入库 | `library/index.json` 出现条目；`state.json` 出现对应发票（天府通 ¥3，票号 26517000000383784514） |
| **再分享同一份文件** | 库里条目数仍为 1 —— 按内容哈希去重，走 `existing` 分支不重复复制 |
| **重装 APK + 重启进程** | `library/index.json` 与 `state.json` 都还在，重新打开数据完整 |
| **批量导出** | `cache/exports/原始发票文件_20261110.zip`（221 KB）→ 系统分享面板显示 `Sharing 1 file`；解压得 `tf.pdf`(76.5 KB) + `st-test.pdf`(145.3 KB)，字节数与源文件一致 |
| **跨入口去重** | 同一份天府通 PDF：`share` 入口 hash `f3ea34a4a17ec8ae`，早先 `directory` 入口算出来的也是同一个 hash |

截图：[已收文件列表](android-shots/library-02-list.png)、[批量导出的分享面板](android-shots/library-03-export-share.png)

> **测 `ACTION_SEND` 的一个测试环境坑**：`adb shell am start` **无法把自己也没有的 URI 权限
> 转授**给接收方，会报 `Permission Denial: ... requires that you obtain access using
> ACTION_OPEN_DOCUMENT`，加 `--grant-read-uri-permission` 也没用。
> 绕过去的方法是让 app 分享 **自己的 FileProvider URI**
> （`content://<pkg>.fileprovider/my_cache_images/x.pdf`）—— 自己读自己不需要授权，
> 于是能真正走完「intent → 复制 → 入库 → 解析」全链路。
> 真实场景（微信 / 邮箱）里发送方会带 `FLAG_GRANT_READ_URI_PERMISSION`，不会有这个问题。

---

## 7.10 用系统打开发票原文件（ACTION_VIEW）

发票详情页的「用系统打开」在桌面端是 `cmd /c start` / `open` / `xdg-open`
（`lib.rs` 的 `open_file_with_system`），Android 上对应 `ACTION_VIEW` +
`FileProvider` 生成的 `content://` URI。实现放在**同一个** `ShareBridge` 里
（`ShareBridge.openFile`），因为它和导出分享共用 Activity、FileProvider 与 JNI 注册，
不需要再来一套 `init` / proguard keep / MainActivity 改动。

### 为什么必须先复制一份到缓存

`FileProvider.getUriForFile()` 只认 `res/xml/file_paths.xml` 里声明的根，本项目声明的是：

```xml
<paths>
  <external-path name="my_images" path="." />        <!-- /sdcard -->
  <cache-path name="my_cache_images" path="." />     <!-- cacheDir -->
</paths>
```

而文件库落在 `app_data_dir/library/blobs`，也就是 `/data/data/<pkg>/library/...`
—— 两个根都不覆盖它，直接拿它生成 URI 会抛：

```
java.lang.IllegalArgumentException: Failed to find configured root that contains /data/data/com.invoice_reimbursement.app/library/blobs/xx/x.pdf
```

所以 `ShareBridge.openFile` 会先把文件复制到 `cacheDir/open-view/<路径哈希>-<大小>/<原名>`：

- **已经在 cacheDir 里的不复制**（分享中转、导出文件本来就在范围内）；
- 键里带**大小**，同一个文件重复点「用系统打开」命中同一份副本，不会每点一次堆一份；
- 每次打开前清理**超过 1 小时**的副本（正在被外部阅读器查看的不会有这么老）。

### 手机上没有能打开它的应用时

`startActivity` 会抛 `ActivityNotFoundException`（没装 PDF 阅读器 / 图片查看器）。
这时退化成**分享面板**（`shareFile`），用户仍能把文件发出去或存网盘，
不会卡在一个点了没反应的死按钮上。

### 前端要给出反馈

`open_file_with_system` 失败时后端返回 `Err(描述)`，前端 `InvoiceDetailModal.vue`
必须 toast 出来 —— 早先这里只 `console.error`，手机上表现就是「按钮无效」。

---

## 7.11 行程单 ↔ 网约车发票的跨批次配对

### 问题

后端 `pair_invoices_with_itineraries`（`pdf/invoice_pipeline.rs`）只在**一次解析批次内**
配对：遍历本批的行程单，在本批发票里找金额相符、还没有行程明细的那张；**找不到就造一张
占位发票**（`seller_name="市内交通"`、无发票号、`itinerary_file` 指向行程单）。

桌面端一次拖进整个报销文件夹，发票和行程单同批到达，所以几乎不会留下占位发票。

手机上每个文件是单独进来的（微信分享一条、文件管理器「用其它应用打开」一条、收件箱再补一条），
于是：

1. 先导入滴滴**行程单** → 批里没有发票 → 生成一张「市内交通」占位发票；
2. 后导入滴滴**发票** → 这一批只有它自己 → 不会回头认领那张占位发票。

用户看到的就是「行程单自己形成了一张没有发票号的空发票」，报销时对不上账。

### 做法：配对提升到发票集合级别

`src/composables/itineraryPairing.ts` 的 `reconcileItineraryPairing()` 做全量重配：

1. 找出所有**占位发票**（`isItineraryPlaceholder`：有行程明细 + 无发票号 +
   销售方是「市内交通」+ 有 `itinerary_file`，四个条件缺一不可）；
2. 对每张占位发票，在**真实发票**里找金额相符、行程明细为空、且没被别的占位发票认领的那张：
   先按分精确匹配（`≤0.01`），找不到再放宽到 `≤2.0`（与后端回退逻辑一致）；
3. 命中 → 把行程明细、`itinerary_file` 搬过去，类别设为 `CityTransport`，删掉占位发票；
4. 同一份行程单被**重复识别**（`itinerary_file` 已在某张真实发票上）→ 直接丢弃这条重复记录。

算法**幂等**：已经配对好的数据再执行一遍不产生任何改动。所以可以无脑地在这些地方调用：

| 时机 | 位置 | 作用 |
| --- | --- | --- |
| 每批解析完 | `parsePipeline.ts` 的 `parseFiles` 末尾 | 新发票当场认领历史占位发票（反之亦然） |
| 应用启动 | `persistence.ts` 的 `initPersistence` | 修复升级前已经产生的错配历史数据 |

用户一旦给占位发票补上发票号（详情页可编辑），它就不再是占位记录，不会被合并或删除。

> **为什么不把这套逻辑放后端**：后端的解析是「一次调用一批文件」，本身不持有跨批次的
> 发票集合；而权威发票列表在前端 store（并整体持久化到 `state.json`）。
> 在前端做全量重配最简单，也天然覆盖「重新识别」这条路径。

---

## 8. 故障排查（都是本次移植实际踩到的）

### 8.1 环境与构建

| 现象 | 原因 / 解法 |
| --- | --- |
| `failed to run command rustup target add: program not found` | `%USERPROFILE%\.cargo\bin` 不在 PATH。`android-env.ps1` 会加。 |
| `Failed to lookup version of installed NDK` | NDK 目录不完整（缺 `source.properties`），或残留 `xxx.backup` 目录。sdkmanager 中断后常留 `.backup` + `.temp` 残留，需要手动清理。 |
| `Could not find directory of OpenSSL installation` | `reqwest` 用了 native-tls。改成 `default-features = false` + `rustls-tls`。 |
| `pkg-config has not been configured to support cross-compilation`（fontconfig / freetype） | 有 crate 依赖了 native 字体库（本项目曾是 `medpdf → font-kit`）。Android 没有这些库，必须去掉或换纯 Rust 实现。 |
| Gradle 发行版下载超时（`services.gradle.org`） | 用腾讯云镜像预置到 wrapper 缓存：`https://mirrors.cloud.tencent.com/gradle/gradle-<ver>-bin.zip`。 |
| Gradle 十分钟没进展、daemon CPU 为 0、大量 TCP `CloseWait` | 卡在 `dl.google.com` / `maven.google.com`。用 `--init-script scripts/gradle-mirror.gradle` 切阿里云镜像（脚本已默认带上）。 |
| `Unsupported class file major version 69` | JDK 太新。Gradle 8.14.x 只认到 Java 24。装 JDK 21，`android-env.ps1` 会自动优先挑 17~24 的 JDK。 |
| `Permission updater:default not found` | `capabilities/default.json` 引用了移动端没有的插件权限。把 `updater:default` 拆到 `capabilities/desktop-updater.json` 并加 `"platforms": ["windows", "macOS", "linux"]`。注意枚举值是 **`macOS`**，写 `macos` 会报 `unknown variant`。 |
| 启动即 panic：`No rustls crypto provider is configured` | `tauri-plugin-updater` 的 reqwest 用 `rustls-no-provider`，Android 上没人装 provider。移动端本就无自更新，把该插件移出 Android 依赖即可。 |

### 8.2 运行时

| 现象 | 原因 / 解法 |
| --- | --- |
| 启动白屏，日志 `Failed to request http://localhost:1420/` | 装的是 **debug** 包，它按设计加载 dev server。跑 `npm run dev -- --host 127.0.0.1` + `adb reverse tcp:1420 tcp:1420`，或改用 release 包。 |
| 从文件选择器返回后白屏，但进程没死、无 JS 错误 | 模拟器 GPU 纹理内存不足（日志 `tile_manager.cc WARNING: tile memory limits exceeded`）。**滑动一下屏幕就恢复**。属于模拟器渲染问题，不是应用 bug；可给模拟器加内存或换 `-gpu swiftshader_indirect`。 |
| 点「选择账单文件」后什么都没发生、`cache/imports` 无文件 | 先确认点的是文件条目而不是空白（用 `adb shell uiautomator dump` 拿精确 bounds）。用户取消时 WebView 会派发 `cancel`，前端按空选择收尾，属正常。 |
| APK 体积异常（如 365MB → 757MB） | 增量打包残留。删掉旧 APK 后重新 `assemble` 即可。debug 包带完整调试符号（本项目 `.so` 有 ~350MB），release 会 strip，体积小得多。 |
| `error: failed to build archive ... 磁盘空间不足 (os error 112)` | Android 交叉编译产物很大（实测 `target/x86_64-linux-android` >10GB，MNN 静态库单个就 400MB+）。`scripts/android-env.ps1` 默认把 `CARGO_TARGET_DIR` 指到 `E:\cargo-target\invoice-reimbursement-android`；想换就预设该环境变量。 |
| CMake 报 `Failed to run MSBuild command ... VCTargetsPath` | 交叉编译 MNN 时 CMake 选了 Visual Studio 生成器。`android-env.ps1` 会把 Ninja 加进 PATH 并设 `CMAKE_GENERATOR=Ninja`（Ninja 由 Visual Studio 自带）。 |
| `could not find native static library c++_static` | rustc 不知道 NDK sysroot。`android-env.ps1` 会自动往 `RUSTFLAGS` 加 `-L native=<NDK>/.../sysroot/usr/lib/<triple>`。 |
| `git clone https://github.com/alibaba/MNN` 报 `Connection was reset` | GitHub 直连不稳。用 gitee 镜像：`https://gitee.com/mirrors/MNN.git`。 |
| 桌面 `cargo check` 突然报 `failed to run custom build command for ocr-rs` | **环境变量污染**：在同一个 PowerShell 进程里先 dot-source 了 `scripts/android-env.ps1`（导出了 `CC`/`CXX`/`AR`/`CARGO_TARGET_DIR`/`MNN_SOURCE_DIR` 等 Android 交叉编译变量），再做桌面构建，`ocr-rs` 的 `build.rs` 会按 Android 那套去找工具链而失败。**桌面与 Android 构建务必分进程**（本会话实测：干净进程里桌面 `cargo check` 绿，同进程混合则报错）。 |

### 8.3 定位前端问题的手段

wry 的 `RustWebChromeClient` 实现了 `onConsoleMessage`，**前端 `console.log/error` 会进 logcat**：

```powershell
adb logcat -s Tauri/Console:V Tauri/Plugin:V
```

配合 `src/main.ts` 里的 `window.onerror` / `unhandledrejection` 兜底，Android WebView 里的静默白屏能直接看到原因。

---

## 9. 实测记录

### 9.1 真实发票数据集（2026-05-06 成都出差）

用 `D:\文档\发票\20260506成都\原始发票` 的 **13 个真实文件**（11 PDF + 微信 xlsx + 支付宝 csv）
在 `Medium_Phone_API_36.1`（x86_64 / API 36.1）上跑通**完整链路**：

| 阶段 | 结果 |
|---|---|
| 推送到设备 | 13 个文件全部成功（中文 / 全角括号文件名完好） |
| 微信账单 xlsx | **130 条**支付记录 |
| 支付宝 csv | 共 **168 条**账单 |
| PDF 发票解析 | **9 张全部成功**，seller / amount / item / 发票号 / 日期 / 分类全对 |
| 行程单 PDF | 天府通电子行程单 1 条行程、滴滴出行行程报销单 3 条行程 |
| 自动匹配 | **已匹配 9 / 未匹配 0** |
| 自动分趟 | **出差趟数 1**（No.01 2026-05-06 至 2026-05-15 成都），城市间交通 2 + 发票 8 张，**合计 ¥6729.11**；1 张超出行程日期的发票（05-17 湖南滴滴 294.16）正确落入「未归档」 |
| 导出 | 报销单 Excel → `报销单_成都_20260506-20260515.xlsx` → **系统分享面板**（Quick Share / Gmail / Drive / Bluetooth） |

解析出的真实明细（`[cell] invoice built:` 日志）：

```
成都博朗君悦酒店管理有限责任公司               2566.55  住宿服务   26512000001996635841  2026-05-14  Hotel
北京桔子水晶酒店管理咨询有限公司成都第四分公司    364.65  住宿服务   26512000001996778296  2026-05-14  Hotel
成都天府通金融支付股份有限公司                   3.00  预付卡销售  26517000000383784514  2026-05-17  CityTransport
湖南滴滴出行科技有限公司                      294.16  运输服务   26437000000190130662  2026-05-17  CityTransport
成都滴滴优行科技有限公司                      381.10  运输服务   26517000000384876250  2026-05-17  CityTransport
阿斯兰航空服务（上海）有限公司（飞猪 成都-长沙）  1740.00  经纪代理服务 26317000001789554184  2026-05-17  Flight
阿斯兰航空服务（上海）有限公司（飞猪 长沙-成都）  1010.00  经纪代理服务 26317000001789554185  2026-05-17  Flight
成都何日君温泉酒店有限公司                     369.65  住宿服务   26512000002038107556  2026-05-17  Hotel
```

截图：`docs/android-shots/real-*.png`（导入 → 匹配 → 分趟 → 分享面板全过程）

> **注意**：这批测试是通过 CDP 驱动完成的，原因见 §11.1「模拟器触摸事件问题」。

### 9.2 合成数据集（早期验证）

在 `Medium_Phone_API_36.1`（x86_64 / API 36.1 / 1080×2400）模拟器上验证。
**debug 包（连 dev server）与 release 包（独立运行）都验证过完整链路。**

| 步骤 | 结果 | 证据 |
| --- | --- | --- |
| 安装 + 冷启动 | `Status: ok`，COLD 启动 <1s，进程存活 | — |
| 中文 UI 渲染 | 完整渲染，含底部移动端 tab bar | `docs/android-shots/android-first-launch.png` |
| 页面导航 | 底部 tab 切换正常（设置页完整渲染） | `docs/android-shots/android-nav-test.png` |
| 点「选择账单文件」 | 唤起 `com.google.android.documentsui/.picker.PickActivity`，且**无任何 `Tauri/Plugin` 调用**（证明走原生 `<input type="file">`，不是 dialog 插件） | `docs/android-shots/android-picker-inputfile.png` |
| 选中 xlsx | `change` 事件触发，`1 file(s) test-wechat-bill.xlsx:5641` | logcat `Tauri/Console` |
| 后端落盘 | `cache/imports/<uuid>_test-wechat-bill.xlsx`（5641 字节） | `adb shell run-as … ls cache/imports` |
| 账单解析 | 微信账单 Excel 解析出 **3 条**记录，时间/商户/金额/支付方式/来源全部正确 | `docs/android-shots/android-bills-list.png` |
| **图片发票 OCR** | 生成的测试发票图（含「增值税电子普通发票 / 上海锦江之星酒店 / 328.00 / 12345678」）经 MNN 识别后，结构化结果为：分类 **住宿费**、金额 **¥328.00**、销售方 **上海锦江之星酒店**、发票号 **12345678**、日期 **2026-05-20** —— 全部正确 | `docs/android-shots/android-ocr-result.png`、`android-ocr-invoice-card.png` |
| **导出分享** | `publish_output_file` 走 ShareBridge → FileProvider → ACTION_SEND，实测弹出系统分享面板（`ChooserActivityLauncher`，显示 "Sharing 1 file" 与 Quick Share / Gmail / Drive 等目标） | `docs/android-shots/android-share-panel.png` |
| **独立 release 包** | 22–30 MB，安装后**无 dev server** 也能完整运行、导入解析、OCR 识别 | `docs/android-shots/android-release-standalone.png` |

复现命令：

```powershell
.\scripts\android-emulator.ps1                                    # 起模拟器
.\scripts\android-apk.ps1 -Target x86_64 -Release -Install        # 构建+签名+安装
$adb = "E:\Android\SDK\platform-tools\adb.exe"
& $adb push docs\android-shots\test-wechat-bill.xlsx /sdcard/Download/
& $adb shell am start -n com.invoice_reimbursement.app/.MainActivity
# 然后在 App 里点「选择账单文件」→ 选 test-wechat-bill.xlsx
```

---

## 10. 相关脚本

| 脚本 | 用途 |
| --- | --- |
| `scripts/android-env.ps1` | 设置 SDK/NDK/JDK/交叉编译链接器环境变量（source 使用），自动挑兼容的 JDK |
| `scripts/android-apk.ps1` | 一键构建 APK：前端 → cargo → 硬链接 .so → gradlew，绕开符号链接限制 |
| `scripts/android-emulator.ps1` | 启动 AVD、等待 boot、关动画、打印 ABI |
| `scripts/android-verify.ps1` | 安装 + 冷启动 + 截图 + 抓崩溃日志，一条命令给出「跑起来了吗」的结论 |
| `scripts/gradle-mirror.gradle` | Gradle 阿里云镜像 init script（不污染全局配置） |
| `scripts/android-cdp.ps1` | 通过 Chrome DevTools Protocol 在 App 的 WebView 里执行 JS（见 §11.1） |

---

## 11. 模拟器上做自动化验证的两个坑

### 11.1 `adb shell input tap` 对部分元素无效

实测现象（release 与 debug 包都一样）：页面上**一部分按钮点不动**，另一部分正常。

- ✅ 能点：「点击选择发票和账单」大区域、「PDF 发票 / Excel 账单」小按钮、底部 tab
- ❌ 点不动：「手动添加空发票」「手动添加支付记录」「全局导入」「清空全部」「开始自动匹配」

排查结论（重要）：**不是产品 bug，也不是按钮 disabled**。

- 用 `adb shell input keyevent 61`（TAB）能把这些按钮**逐个聚焦**（能看到焦点框）——而 disabled
  元素不可聚焦，说明按钮是可用状态；
- 用 CDP 查 `button.disabled` 全是 `false`；
- 用 `input motionevent DOWN/UP`、换多个坐标点、短 swipe 都不行；
- **但用 CDP 的 `Runtime.evaluate` 执行 `element.click()` 一切正常**。

也就是说：**触摸事件没有派发到 WebView 的那部分区域**（模拟器 x86_64 + edge-to-edge 组合下的
输入映射问题），JS 层的 handler 本身是好的。

**因此做 Android 端到端自动化验证时，不要依赖 `adb input tap` 点页面内的按钮，改用 CDP**：

```powershell
# 前置：装 debug 包（只有 debuggable 包才开 WebView 调试口）
.\scripts\android-cdp.ps1 -Expression "document.body.innerText.slice(0,200)"
.\scripts\android-cdp.ps1 -Expression "(()=>{const b=[...document.querySelectorAll('button')].find(x=>x.textContent.includes('自动匹配')); b.click(); return 'ok'})()"
```

脚本做了三件事：`adb forward tcp:9222 localabstract:webview_devtools_remote_<pid>`、
连 WebSocket、发 `Runtime.evaluate`；并且**带上 `userGesture: true`** —— 少了它，
`file input` 的 click（导入按钮走的就是这条）会被浏览器以「没有用户手势」为由拦掉。

> 系统文件选择器（DocumentsUI）是原生界面，`adb shell input tap` 在那里仍然有效，
> 所以「CDP 点导入按钮 → adb 点文件」是可行的组合。

### 11.2 分享面板读不到文件（已修）

第一次跑通导出时 logcat 出现：

```
W/ChooserPreview: Could not read content://...fileprovider/...xlsx ...
W/ContentProviderHelper: Permission Denial: opening provider androidx.core.content.FileProvider
from ProcessRecord{... com.android.intentresolver ...} that is not exported from UID 10238
```

能发出去，但分享面板里没有预览。原因：`FLAG_GRANT_READ_URI_PERMISSION` 只加在 `ACTION_SEND`
上，选择器进程（intentresolver）不在授权范围内。

修法（`src-tauri/android/ShareBridge.kt`）：chooser 也加读权限，并把 URI 放进 `clipData`：

```kotlin
chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
chooser.clipData = ClipData.newRawUri(title, uri)
```

修完复测：分享面板正常、logcat 无 `Permission Denial`。
