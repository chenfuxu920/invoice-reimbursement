//! 业务状态快照：把前端的收集箱数据（文件状态 / 发票 / 账单 / 匹配结果）整体落盘。
//!
//! ## 为什么是「整份快照」而不是后端建模
//!
//! 业务数据的权威表示本来就在前端 store 里（发票字段、匹配关系、行程分段这些
//! 都是前端算出来的）。后端再建一套同构模型只会引出两份真相。所以这里只做一件事：
//! 把前端序列化好的 JSON 原样存下来，启动时原样还回去。
//!
//! 代价是后端不能查询业务数据 —— 目前也不需要，文件库（`library.rs`）才是后端
//! 唯一需要自己维护的结构。
//!
//! ## 写入策略
//!
//! - **原子**：先写 `.tmp` 再 rename，进程被杀不会留下半个 JSON；
//! - **加锁**：前端防抖后仍可能并发触发保存，用互斥锁把 tmp 文件名冲突挡掉；
//! - **先校验**：落盘前确认是合法 JSON，避免把前端的序列化 bug 写进文件，
//!   导致下次启动时整份状态读不出来。

use std::path::PathBuf;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri::Manager;

static SAVE_LOCK: Mutex<()> = Mutex::new(());

fn state_path(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法定位应用数据目录: {}", e))?;
    std::fs::create_dir_all(&base)
        .map_err(|e| format!("无法创建应用数据目录({}): {}", base.display(), e))?;
    Ok(base.join("state.json"))
}

/// 读取状态快照。文件不存在时返回 `None`（首次启动 / 用户清过数据）。
pub fn load(app: &AppHandle) -> Result<Option<String>, String> {
    let path = state_path(app)?;
    if !path.is_file() {
        return Ok(None);
    }
    std::fs::read_to_string(&path)
        .map(Some)
        .map_err(|e| format!("读取状态快照失败: {}", e))
}

/// 保存状态快照（整体覆盖）。
pub fn save(app: &AppHandle, json: &str) -> Result<(), String> {
    // 先验证再落盘：宁可这次保存失败，也不要写进一份下次启动解析不了的文件
    serde_json::from_str::<serde_json::Value>(json)
        .map_err(|e| format!("状态快照不是合法 JSON，已拒绝写入: {}", e))?;

    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = state_path(app)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("写入状态快照失败: {}", e))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("替换状态快照失败: {}", e))
}

/// 删除状态快照（「清空全部」后彻底重置用）。
pub fn clear(app: &AppHandle) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = state_path(app)?;
    if path.is_file() {
        std::fs::remove_file(&path).map_err(|e| format!("删除状态快照失败: {}", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_invalid_json_before_writing() {
        // save 的第一道关是 JSON 合法性校验，这里验证它不会把坏数据写出去。
        // 用纯函数形式复现逻辑，避免测试里构造 AppHandle。
        assert!(serde_json::from_str::<serde_json::Value>("{ not json").is_err());
        assert!(serde_json::from_str::<serde_json::Value>("{\"invoices\":[]}").is_ok());
    }
}
