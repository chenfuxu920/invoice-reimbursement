//! 「分享文件到本应用」的 Rust 侧接收端（Android）。
//!
//! ## 数据流
//!
//! ```text
//! 其它 App ──ACTION_SEND/MULTIPLE/VIEW──▶ MainActivity.onCreate / onNewIntent
//!        ─▶ ShareIntent.handle()  把 content:// 复制成 cacheDir/share-inbox/<uuid>_<name>
//!        ─▶ ShareIntent.nativeDeliverShared(paths)          [JNI，本文件]
//!        ─▶ SHARED_QUEUE.push + emit("library://shared")
//!        ─▶ 前端 take_shared_files() 取走 ─▶ library_add 入库
//! ```
//!
//! ## 为什么「队列 + 事件」两条通道都要
//!
//! 冷启动时 Activity 的 `onCreate` 可能早于 Rust 的 `setup()`，也早于 WebView 里的
//! `listen()` 建立。只发事件会丢；只放队列则应用已经在前台时前端不知道来了新文件。
//!
//! 所以：**队列保证不丢，事件保证及时**。前端先 `await listen(...)` 再 `take_shared_files()`
//! 把窗口期彻底关掉；`take` 本身是原子的，两条通道不会重复处理同一批文件。
//!
//! ## 与 DirPicker 的差别
//!
//! DirPicker 是「Rust 主动发起、等 Java 回调」的一次性请求-响应；分享是「Java 主动推送」，
//! 没有等待者。所以这里是单向投递，不需要 mpsc channel。

use jni::objects::{GlobalRef, JObject, JObjectArray, JString};
use jni::{JNIEnv, JavaVM};
use std::sync::{Mutex, OnceLock};
use tauri::AppHandle;
use tauri::Emitter;

/// 前端监听的事件名
pub const SHARED_EVENT: &str = "library://shared";

/// 保存 JavaVM 与 ShareIntent 类引用。
///
/// 当前流程是 Java 单向推送（Kotlin → Rust），不需要从 Rust 反调，所以这两个字段
/// 暂时没人读；留着是为了和 `android_dir_picker` 保持同一套桥结构 —— 将来若需要
/// Rust 主动询问 Kotlin（例如查询前台状态），可以直接复用，不必重写注册逻辑。
#[allow(dead_code)]
struct Bridge {
    vm: JavaVM,
    class: GlobalRef,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// Rust `setup()` 里存进来的 AppHandle，用于 emit 事件
static APP: OnceLock<AppHandle> = OnceLock::new();

/// 已接收但还没被前端取走的文件路径
static SHARED_QUEUE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn clear_pending_exception(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// 在 `setup()` 里调用，让 JNI 回调能把事件发给前端
pub fn set_app_handle(app: AppHandle) {
    let _ = APP.set(app);
}

/// Kotlin `ShareIntent.init()` 里调用的 native 方法（跑在 Java 主线程，FindClass 可用）
#[no_mangle]
pub extern "system" fn Java_com_invoice_1reimbursement_app_ShareIntent_nativeRegister(
    mut env: JNIEnv,
    _class: JObject,
) {
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("[share-intent] get_java_vm failed: {e}");
            return;
        }
    };
    let class = match env.find_class("com/invoice_reimbursement/app/ShareIntent") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[share-intent] find_class failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    let class = match env.new_global_ref(class) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[share-intent] new_global_ref failed: {e}");
            clear_pending_exception(&mut env);
            return;
        }
    };
    if BRIDGE.set(Bridge { vm, class }).is_ok() {
        eprintln!("[share-intent] 分享入口已注册");
    }
}

/// Kotlin 复制完分享文件后回调，`paths` 是已落到 cache 的真实路径数组
#[no_mangle]
pub extern "system" fn Java_com_invoice_1reimbursement_app_ShareIntent_nativeDeliverShared(
    mut env: JNIEnv,
    _class: JObject,
    paths: JObjectArray,
) {
    let mut received: Vec<String> = Vec::new();
    match env.get_array_length(&paths) {
        Ok(len) => {
            for i in 0..len {
                match env.get_object_array_element(&paths, i) {
                    Ok(elem) => {
                        let js = JString::from(elem);
                        // 先把 JavaStr 拷成 owned String 再 match —— 直接 match get_string()
                        // 会让它的临时 Result（借用 js）活到块尾，js 生命周期不够（E0597）。
                        let got = env
                            .get_string(&js)
                            .map(|s| s.to_str().unwrap_or("").to_string());
                        match got {
                            Ok(s) => received.push(s),
                            Err(e) => eprintln!("[share-intent] 读取第 {i} 个路径失败: {e}"),
                        }
                    }
                    Err(e) => {
                        eprintln!("[share-intent] 取第 {i} 个元素失败: {e}");
                        clear_pending_exception(&mut env);
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("[share-intent] 数组长度读取失败: {e}");
            clear_pending_exception(&mut env);
        }
    }

    if received.is_empty() {
        return;
    }
    let count = received.len();
    if let Ok(mut q) = SHARED_QUEUE.lock() {
        q.extend(received);
    }
    eprintln!("[share-intent] 收到 {count} 个分享文件，等待前端取走");

    // 应用已在前台时直接通知前端；冷启动时前端还没 listen，靠队列兜底
    if let Some(app) = APP.get() {
        let _ = app.emit(SHARED_EVENT, count);
    }
}

/// 取走待处理的分享文件（原子：取完即清空，两条通道不会重复处理）
pub fn take_shared() -> Vec<String> {
    SHARED_QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// 桥是否就绪（调试/诊断用）
pub fn is_ready() -> bool {
    BRIDGE.get().is_some()
}
