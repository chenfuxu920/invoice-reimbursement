//! Android「选择文件夹」的 JNI 桥（与 `src-tauri/android/DirPicker.kt` 配对）。
//!
//! 上游都不支持目录选择（`webkitdirectory` 在 Android WebView 会退化成文件选择器、
//! `tauri-plugin-dialog` 只有 `ACTION_GET_CONTENT`、wry 的 `onFileChooser` 同样只选文件），
//! 因此这里自己走 SAF：Kotlin 侧用 `ACTION_OPEN_DOCUMENT_TREE` 选目录、递归把允许的
//! 扩展名复制到 `cacheDir/imports`，再回调本模块，Rust 侧返回**真实文件路径**。
//!
//! 与 `android_share.rs` 同构：Kotlin 在 onCreate 里主动注册（`nativeRegister`），
//! Rust 存 JavaVM + 类引用；之后 Rust 反调 `requestPick()`，结果经
//! `nativeDeliverPaths()` 回到一个一次性 channel 上。
//!
//! 为什么 `nativeDeliverPaths` 收 `Array<String>` 而不是自己遍历：中文文件名、树 URI
//! 这些只有 Java 侧好处理，Rust 侧只需要最终的文件系统路径。

use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString};
use jni::{JNIEnv, JavaVM};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 目录遍历 + 复制可能要读几十个 PDF，给足时间
const PICK_TIMEOUT: Duration = Duration::from_secs(180);

struct Bridge {
    vm: JavaVM,
    /// 缓存的 `DirPicker` 类引用（native 线程上不能 FindClass，见模块注释）
    picker_class: GlobalRef,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// 当前等待中的一次选择请求。Kotlin 回调时从这里取 sender 发结果。
static PENDING: Mutex<Option<Sender<Vec<String>>>> = Mutex::new(None);

fn clear_pending_exception(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// Kotlin `DirPicker.init()` 里调用的 native 方法（运行在 Java 主线程，FindClass 可用）
#[no_mangle]
pub extern "system" fn Java_com_invoice_1reimbursement_app_DirPicker_nativeRegister(
    mut env: JNIEnv,
    _class: JObject,
) {
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("[dirpicker] get_java_vm failed: {e}");
            return;
        }
    };
    let class = match env.find_class("com/invoice_reimbursement/app/DirPicker") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[dirpicker] find_class failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    let picker_class = match env.new_global_ref(class) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[dirpicker] new_global_ref failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    if BRIDGE.set(Bridge { vm, picker_class }).is_ok() {
        eprintln!("[dirpicker] 目录选择桥已注册");
    }
}

/// Kotlin 遍历完目录后回调，`paths` 是已复制到 cache 的真实路径数组
#[no_mangle]
pub extern "system" fn Java_com_invoice_1reimbursement_app_DirPicker_nativeDeliverPaths(
    mut env: JNIEnv,
    _class: JObject,
    paths: JObjectArray,
) {
    let mut out: Vec<String> = Vec::new();
    match env.get_array_length(&paths) {
        Ok(len) => {
            for i in 0..len {
                match env.get_object_array_element(&paths, i) {
                    Ok(elem) => {
                        let js = JString::from(elem);
                        // 先把 JavaStr 拷成 owned String，再 match —— 直接 match get_string()
                        // 会让它的临时 Result（借用 js）活到块尾，js 生命周期不够。
                        let got = env
                            .get_string(&js)
                            .map(|s| s.to_str().unwrap_or("").to_string());
                        match got {
                            Ok(s) => out.push(s),
                            Err(e) => eprintln!("[dirpicker] 读取第 {i} 个路径失败: {e}"),
                        }
                    }
                    Err(e) => {
                        eprintln!("[dirpicker] 取第 {i} 个元素失败: {e}");
                        clear_pending_exception(&mut env);
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("[dirpicker] 数组长度读取失败: {e}");
            clear_pending_exception(&mut env);
        }
    }
    eprintln!("[dirpicker] 收到 {} 个文件路径", out.len());
    if let Ok(mut pending) = PENDING.lock() {
        if let Some(tx) = pending.take() {
            let _ = tx.send(out);
        }
    }
}

/// 拉起系统目录选择器，阻塞等待结果。返回已复制到 cache 的文件路径列表。
pub fn pick_directory() -> Result<Vec<String>, String> {
    let bridge = BRIDGE
        .get()
        .ok_or("目录选择桥尚未就绪（应用可能还没完成启动）")?;

    // 先占位，避免并发调用互相串结果
    let (tx, rx): (Sender<Vec<String>>, Receiver<Vec<String>>) = channel();
    {
        let mut pending = PENDING.lock().map_err(|e| e.to_string())?;
        if pending.is_some() {
            return Err("已有一个目录选择正在进行".into());
        }
        *pending = Some(tx);
    }

    // 反调 Kotlin 的 requestPick()
    let mut env = bridge
        .vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread 失败: {e}"))?;
    let class = JClass::from(unsafe {
        JObject::from_raw(bridge.picker_class.as_obj().as_raw())
    });
    let launched = match env.call_static_method(&class, "requestPick", "()Z", &[]) {
        Ok(v) => v.z().unwrap_or(false),
        Err(e) => {
            clear_pending_exception(&mut env);
            *PENDING.lock().unwrap() = None;
            return Err(format!("调用 DirPicker.requestPick 失败: {e}"));
        }
    };
    if !launched {
        *PENDING.lock().unwrap() = None;
        return Err("无法拉起目录选择器".into());
    }

    // 等 Kotlin 回调（用户在系统选择器里操作 + 遍历复制）
    let result = rx.recv_timeout(PICK_TIMEOUT);
    *PENDING.lock().unwrap() = None;
    match result {
        Ok(paths) => Ok(paths),
        Err(_) => Err("目录选择超时或已取消".into()),
    }
}
