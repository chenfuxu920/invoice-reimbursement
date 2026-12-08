use std::path::PathBuf;

fn main() {
    // ── OCR 可用性门控 ────────────────────────────────────
    // ocr-rs 依赖 MNN 推理库，其 build.rs 会用 cmake 下载/编译 MNN 静态库。
    // 上游只发布 android-arm64-v8a / android-armeabi-v7a 的预编译包，**没有 x86_64**，
    // 但 x86_64 可以从源码编译（已验证可行，见 docs/ANDROID.md「恢复 OCR」）。
    //
    // 是否真的可用要同时满足「feature 打开」与「目标是桌面」：
    //   - `ocr` 在 Cargo.toml 的 default features 里，默认就会打开；
    //     但 ocr-rs 只在非 Android 目标的依赖表里声明，Android 上根本不会被编译。
    //     若只判断 feature，Android 构建会去引用不存在的 `ocr_rs::`，编译直接失败。
    //   - 真正带 OCR 的 Android 构建需要额外满足 MNN_SOURCE_DIR、ninja、NDK sysroot
    //     等条件（见 docs/ANDROID.md 的「恢复 OCR」），那是另一条待验证的路径。
    let ocr_feature = std::env::var("CARGO_FEATURE_OCR").is_ok();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // Rust 1.80+ 要求显式声明自定义 cfg，否则 unexpected_cfgs lint 报警
    println!("cargo:rustc-check-cfg=cfg(ocr_available)");
    let ocr_available = ocr_feature && target_os != "android";
    if ocr_available {
        println!("cargo:rustc-cfg=ocr_available");
    }
    println!(
        "cargo:warning=OCR 编译开关: feature.ocr={}, target_os={}, ocr_available={}",
        ocr_feature, target_os, ocr_available
    );

    // 复制模型文件到输出目录（开发调试时需要）
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // OUT_DIR 是 target/debug/build/*/out，需要回退到 target/debug
    let target_debug = out_dir
        .ancestors()
        .find(|p| p.join("build").exists() && p.file_name().map_or(false, |n| n == "debug"))
        .unwrap_or(&out_dir)
        .to_path_buf();

    let models_src = PathBuf::from("models");
    let models_dst = target_debug.join("models");

    if models_src.exists() {
        // 创建目标目录
        std::fs::create_dir_all(&models_dst).ok();

        // 复制所有模型文件
        if let Ok(entries) = std::fs::read_dir(&models_src) {
            for entry in entries.flatten() {
                let src = entry.path();
                let dst = models_dst.join(entry.file_name());
                // 只在源文件更新时复制（避免每次编译都复制大文件）
                let should_copy = if dst.exists() {
                    let src_meta = std::fs::metadata(&src).ok();
                    let dst_meta = std::fs::metadata(&dst).ok();
                    match (src_meta, dst_meta) {
                        (Some(s), Some(d)) => {
                            s.len() != d.len() || s.modified().ok() != d.modified().ok()
                        }
                        _ => true,
                    }
                } else {
                    true
                };
                if should_copy {
                    println!("cargo:warning=Copying model: {:?} -> {:?}", src, dst);
                    std::fs::copy(&src, &dst).ok();
                }
            }
        }
    }

    tauri_build::build()
}
