//! Android 本地文件交出桥（与 `src-tauri/android/ShareBridge.kt` 配对）：
//! 导出分享（`ACTION_SEND`）与「用系统打开」（`ACTION_VIEW`）。
//!
//! ## 为什么是这个形态
//!
//! Android 上把文件「给用户」唯一正规的做法是 `ACTION_SEND` / `ACTION_VIEW` +
//! `FileProvider` 生成的 `content://` URI，而这些都必须在 Java 层调用。Tauri 2 没有把
//! Activity / JNIEnv 暴露给业务 Rust 代码（`run_on_android_context` 是 runtime/plugin
//! 内部 API），wry 也没实现 Web Share / 下载监听。所以用「Kotlin 主动交给 Rust」的单向注册：
//!
//! 1. `MainActivity.onCreate` → `ShareBridge.init(this)`
//! 2. Kotlin 调 `nativeSetActivity(activity)`（本文件下面的 `#[no_mangle]` 函数）
//!    → Rust 保存 `JavaVM` + Activity 的全局引用（`OnceLock` 静态）
//! 3. Rust 命令 `publish_output_file` → 反调 `ShareBridge.shareFile(path, mime, title)`
//! 4. Rust 命令 `open_file_with_system` → 反调 `ShareBridge.openFile(path, mime)`
//!
//! 两个动作共用同一份注册（同一个类、同一个 Activity），所以 `open_file` 不需要额外的
//! `init` / proguard keep / MainActivity 改动。
//!
//! 选这条而不是自己实现 `JNI_OnLoad`：本项目的 cdylib 里没有其他人定义 `JNI_OnLoad`，
//! 但 `JNI_OnLoad` 里也拿不到 Activity（那时 Activity 还没创建），仍要反射
//! `ActivityThread` 这种 hidden API。让 Kotlin 显式传过来最稳。
//!
//! ## JNI 名称编码
//!
//! 包名 `com.invoice_reimbursement.app` 里的 `_` 在 JNI 里要写成 `_1`：
//! `com_invoice_1reimbursement_app`。这与 tauri-build 生成的
//! `TAURI_ANDROID_PACKAGE_NAME_PREFIX` 一致。

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::OnceLock;

struct Bridge {
    vm: JavaVM,
    #[allow(dead_code)]
    activity: GlobalRef,
    /// 缓存的 `ShareBridge` 类全局引用。
    ///
    /// **必须缓存**：`FindClass` 在「native 创建的线程」（非 Java 线程）上用的是
    /// 系统 ClassLoader，看不到 app 自己的类，会抛 `ClassNotFoundException`
    /// —— 而且这个 pending exception 如果不清理，进程会直接 FATAL EXCEPTION。
    /// 注册时（`nativeSetActivity` 由 Java 主线程调用）缓存下来最稳。
    share_class: GlobalRef,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// Kotlin 侧 `ShareBridge.init(activity)` 里调用的 native 方法。
/// 这里运行在 Java 主线程，`FindClass` 可以正常工作。
#[no_mangle]
pub extern "system" fn Java_com_invoice_1reimbursement_app_ShareBridge_nativeSetActivity(
    mut env: JNIEnv,
    _class: JObject,
    activity: JObject,
) {
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("[share] get_java_vm failed: {e}");
            return;
        }
    };
    let global = match env.new_global_ref(activity) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[share] new_global_ref(activity) failed: {e}");
            return;
        }
    };
    let class = match env.find_class("com/invoice_reimbursement/app/ShareBridge") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[share] find_class(ShareBridge) failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    let share_class = match env.new_global_ref(class) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[share] new_global_ref(class) failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    if BRIDGE
        .set(Bridge {
            vm,
            activity: global,
            share_class,
        })
        .is_ok()
    {
        eprintln!("[share] Activity 已注册，导出分享可用");
    }
}

/// JNI 调用失败后可能留下 pending exception；不清理会在后续 JNI 调用或线程退出时
/// 触发 FATAL EXCEPTION。这里把异常打印出来再清掉，把问题降级成普通 Err。
///
/// `exception_describe` 会把异常类名 + message + 栈直接打到 logcat（tag 为我们的进程），
/// 比自己拼 toString 更可靠 —— 之前的实现里 `get_string` 本身也可能失败，导致只剩 "(unknown)"。
fn clear_pending_exception(env: &mut JNIEnv) {
    if !env.exception_check().unwrap_or(false) {
        return;
    }
    let _ = env.exception_describe();
    let _ = env.exception_clear();
}

/// `ShareBridge.shareFile(String, String, String) -> String`
const SHARE_SIG: &str = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;";

/// `ShareBridge.openFile(String, String) -> String`
const OPEN_SIG: &str = "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;";

/// 导出 / 打开文件的 MIME（决定分享面板和 `ACTION_VIEW` 的候选应用）
fn mime_for(path: &str) -> &'static str {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "csv" => "text/csv",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "txt" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        // 批量导出原始文件打的是 zip（见 library::export_zip）
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// 通过系统分享面板把文件交出去。失败返回可读错误。
pub fn share_file(path: &str, title: &str) -> Result<(), String> {
    let bridge = BRIDGE
        .get()
        .ok_or("分享桥尚未就绪（Activity 未注册），请稍后重试")?;

    let mut env = bridge
        .vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread 失败: {e}"))?;

    // 用注册时缓存的类（不能用 FindClass：native 线程上它是系统 ClassLoader）
    // share_class 是 GlobalRef，保证在 JVM 生命周期内有效；这里只是重新包一个 JClass 视图。
    let class = JClass::from(unsafe { JObject::from_raw(bridge.share_class.as_obj().as_raw()) });

    // 先单独解析方法 ID：比在 call_static_method 里失败更容易定位问题
    // （曾经因 R8 裁剪而报 NoSuchMethodError，这里能把原因说清楚）
    if let Err(e) = env.get_static_method_id(&class, "shareFile", SHARE_SIG) {
        clear_pending_exception(&mut env);
        return Err(format!(
            "找不到 ShareBridge.shareFile（是否被 R8 裁剪？检查 @Keep / proguard keep 规则）: {e}"
        ));
    }

    let mime = mime_for(path);
    let j_path = env
        .new_string(path)
        .map_err(|e| format!("new_string(path) 失败: {e}"))?;
    let j_mime = env
        .new_string(mime)
        .map_err(|e| format!("new_string(mime) 失败: {e}"))?;
    let j_title = env
        .new_string(title)
        .map_err(|e| format!("new_string(title) 失败: {e}"))?;

    let ret = match env.call_static_method(
        &class,
        "shareFile",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        &[
            JValue::Object(&j_path),
            JValue::Object(&j_mime),
            JValue::Object(&j_title),
        ],
    ) {
        Ok(v) => v,
        Err(e) => {
            clear_pending_exception(&mut env);
            return Err(format!("调用 ShareBridge.shareFile 失败: {e}"));
        }
    };

    let obj = match ret.l() {
        Ok(o) => o,
        Err(e) => {
            clear_pending_exception(&mut env);
            return Err(format!("shareFile 返回值不是对象: {e}"));
        }
    };
    if obj.is_null() {
        Ok(())
    } else {
        let jstr = JString::from(obj);
        let msg: String = env
            .get_string(&jstr)
            .map_err(|e| format!("读取错误信息失败: {e}"))?
            .into();
        Err(msg)
    }
}

/// 用系统里已安装的应用打开本地文件（发票详情页的「用系统打开」）。
///
/// 文件落在应用私有目录（`/data/data/<pkg>/library/blobs/...`）时，Kotlin 侧会先复制一份
/// 到 `cacheDir/open-view`——因为 FileProvider 只覆盖 `file_paths.xml` 声明的
/// `external-path` 与 `cache-path`。详见 `ShareBridge.kt` 的 `openFile`。
pub fn open_file(path: &str) -> Result<(), String> {
    let bridge = BRIDGE
        .get()
        .ok_or("打开桥尚未就绪（Activity 未注册），请稍后重试")?;

    let mut env = bridge
        .vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread 失败: {e}"))?;

    // 与 share_file 相同：用注册时缓存的类，不能用 FindClass（native 线程上是系统 ClassLoader）
    let class = JClass::from(unsafe { JObject::from_raw(bridge.share_class.as_obj().as_raw()) });

    if let Err(e) = env.get_static_method_id(&class, "openFile", OPEN_SIG) {
        clear_pending_exception(&mut env);
        return Err(format!(
            "找不到 ShareBridge.openFile（是否被 R8 裁剪？检查 @Keep / proguard keep 规则）: {e}"
        ));
    }

    let mime = mime_for(path);
    let j_path = env
        .new_string(path)
        .map_err(|e| format!("new_string(path) 失败: {e}"))?;
    let j_mime = env
        .new_string(mime)
        .map_err(|e| format!("new_string(mime) 失败: {e}"))?;

    let ret = match env.call_static_method(
        &class,
        "openFile",
        OPEN_SIG,
        &[JValue::Object(&j_path), JValue::Object(&j_mime)],
    ) {
        Ok(v) => v,
        Err(e) => {
            clear_pending_exception(&mut env);
            return Err(format!("调用 ShareBridge.openFile 失败: {e}"));
        }
    };

    let obj = match ret.l() {
        Ok(o) => o,
        Err(e) => {
            clear_pending_exception(&mut env);
            return Err(format!("openFile 返回值不是对象: {e}"));
        }
    };
    if obj.is_null() {
        Ok(())
    } else {
        let jstr = JString::from(obj);
        let msg: String = env
            .get_string(&jstr)
            .map_err(|e| format!("读取错误信息失败: {e}"))?
            .into();
        Err(msg)
    }
}
