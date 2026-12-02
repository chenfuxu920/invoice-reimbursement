//! 生成 PDF 时使用的中文 TrueType 字体来源。
//!
//! ## 为什么统一到一个地方
//!
//! [`cjk_font`](super::cjk_font)（对照 PDF：发票图片 + 文字，allsorts 子集化 + lopdf 手写）
//! 原先硬编码了系统字体路径，只有 Windows（`C:/Windows/Fonts/*`）和 Linux
//! （`/usr/share/fonts/*`）分支，**Android 上必然落空**，用户导出时直接看到
//! 「未找到系统 CJK 字体」。
//!
//! ## 为什么 Android 必须内嵌字体，不能读系统字体
//!
//! Android 自带中文是 Noto Sans CJK，轮廓是 CFF/OTF；而 `cjk_font` 用 allsorts 做子集化，
//! 其 `subset` 只支持 TrueType `glyf`，吃不下 CFF 字体。所以 APK 里带一份 TrueType
//! 中文字体。桌面端继续用系统字体，不增加安装包体积（内嵌字体用
//! `#[cfg(target_os = "android")]` 限定参与编译）。
//!
//! ## 字体选择与许可
//!
//! 文泉驿微米黑（WenQuanYi Micro Hei），TrueType glyf 轮廓，覆盖 GB2312 与常用扩展汉字，
//! 许可为 Apache License 2.0 / GPL v3 with font embedding exception，可随应用分发。
//! 上游以 TTC 形式发布（含 Micro Hei / Mono 两个字体），本项目拆成单字体提交以简化
//! 字体索引处理：见 `scripts/extract-ttc-font.py` 与 `fonts/README.md`。

use std::borrow::Cow;
// Android 用内嵌字体，不碰文件系统，这个 import 在那边会变成 unused
#[cfg(not(target_os = "android"))]
use std::path::Path;

/// 一份可用于生成 PDF 的中文 TrueType 字体。
pub struct CjkFontSource {
    /// 字体字节。Android 上是内嵌的静态数据，桌面是系统字体文件的副本。
    pub bytes: Cow<'static, [u8]>,
    /// TTC 内的字体索引（单字体文件恒为 0）。
    pub index: u32,
    /// 来源描述，出现在错误信息与日志里。
    pub origin: &'static str,
}

/// 随 APK 内嵌的字体。测试也编译进来，这样桌面跑测试就能验证它确实能被解析/子集化。
#[cfg(any(target_os = "android", test))]
static EMBEDDED: &[u8] = include_bytes!("../../fonts/wqy-microhei-regular.ttf");

/// 桌面系统的候选字体（按优先级）。
///
/// 顺序有讲究：排在前面的必须是**单字体 TrueType**，多字体 TTC 在子集化/嵌入时需要
/// 额外的集合处理，优先避开；`simhei.ttf` 因此排在 `simsun.ttc` 之前。
#[cfg(not(target_os = "android"))]
fn system_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &[
            "C:/Windows/Fonts/simhei.ttf",
            "C:/Windows/Fonts/simsun.ttc",
            "C:/Windows/Fonts/msyh.ttc",
            "C:/Windows/Fonts/simfang.ttf",
            "C:/Windows/Fonts/simkai.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/noto-cjk/NotoSansSC-Regular.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
        ]
    }
}

/// 取一份当前平台可用的中文 TrueType 字体。
///
/// - **Android**：内嵌字体（系统字体是 CFF，用不了）；
/// - **桌面**：按 [`system_candidates`] 顺序找第一个存在且可读的。
pub fn load() -> Result<CjkFontSource, String> {
    #[cfg(target_os = "android")]
    {
        Ok(CjkFontSource {
            bytes: Cow::Borrowed(EMBEDDED),
            index: 0,
            origin: "内嵌字体 WenQuanYi Micro Hei",
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        for path in system_candidates() {
            if !Path::new(path).exists() {
                continue;
            }
            match std::fs::read(path) {
                Ok(bytes) => {
                    return Ok(CjkFontSource {
                        bytes: Cow::Owned(bytes),
                        index: 0,
                        origin: path,
                    })
                }
                Err(e) => eprintln!("[font] 读取系统字体失败 {path}: {e}"),
            }
        }
        Err(format!(
            "未找到可用的中文 TrueType 字体，已尝试: {}",
            system_candidates().join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttf_parser::Face;

    /// 内嵌字体必须真的是 TrueType glyf 轮廓 —— 这是 rusttype 与 allsorts subset
    /// 都能吃下的唯一形态，换字体时最先要守住的就是这条。
    #[test]
    fn embedded_font_is_truetype_glyf() {
        assert!(EMBEDDED.len() > 1_000_000, "内嵌字体不该是占位文件");
        assert_eq!(
            &EMBEDDED[0..4],
            &[0x00, 0x01, 0x00, 0x00],
            "sfnt 版本必须是 1.0（TrueType），否则 rusttype 与 allsorts subset 都用不了"
        );
        let face = Face::parse(EMBEDDED, 0).expect("内嵌字体应能被 ttf-parser 解析");
        assert!(face.tables().glyf.is_some(), "必须有 glyf 表（TrueType 轮廓）");
    }

    /// 常用汉字与标点都要有字形，否则导出的 PDF 会出现空白。
    #[test]
    fn embedded_font_covers_common_chinese() {
        let face = Face::parse(EMBEDDED, 0).expect("解析内嵌字体");
        for ch in [
            '中', '文', '报', '销', '发', '票', '金', '额', '备', '注', '合', '计', '元', '¥',
            '，', '。', '：', '（', '）', '0', 'A', 'z',
        ] {
            let gid = face.glyph_index(ch).map(|g| g.0).unwrap_or(0);
            assert_ne!(gid, 0, "内嵌字体缺少字形: {ch:?}");
        }
    }

    /// 桌面端候选里至少要有一个真能读到的字体，否则本地导出的 PDF 会先崩在字体上。
    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_finds_a_font() {
        match load() {
            Ok(src) => {
                assert!(!src.bytes.is_empty());
                assert!(Face::parse(&src.bytes, src.index).is_ok());
            }
            // Linux CI 可能真的没装中文字体，不算失败
            Err(e) => eprintln!("跳过：{e}"),
        }
    }

    /// 对照 PDF（发票图片 + 文字）走 allsorts 子集化，同样只支持 TrueType glyf。
    /// 这里跑真实的子集化 + Type0 字体构建，确认整条链路对嵌字体成立。
    #[test]
    fn embedded_font_can_be_subsetted_for_pdf() {
        use std::collections::BTreeSet;
        let chars: BTreeSet<char> = "中文报销发票金额¥1234.56：，。（）".chars().collect();
        let mut doc = lopdf::Document::new();
        let font = super::super::cjk_font::embed_with_font(&mut doc, &chars, EMBEDDED, 0)
            .expect("allsorts 子集化内嵌字体失败");
        assert!(font.cid.contains_key(&'中'), "子集里应有「中」的字形");
        assert!(doc.objects.len() >= 4, "应写入字体流、FontDescriptor、CIDFont、ToUnicode");
    }
}
