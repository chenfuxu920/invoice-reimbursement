# 内嵌中文字体

`wqy-microhei-regular.ttf` —— 文泉驿微米黑（WenQuanYi Micro Hei）的单字体 TrueType，
由 `src/pdf/font_source.rs` 用 `include_bytes!` 编进 Rust 库（**仅 Android 目标**）。

## 为什么 Android 必须内嵌

手机上导出 PDF 会用到三条链路，它们都只能吃 **TrueType `glyf` 轮廓**：

| 链路 | 字体消费者 | 限制 |
| --- | --- | --- |
| 报销单 PDF / 对照单 PDF | genpdf 0.2 → rusttype 0.8 | `Font::from_bytes` 只解析 TrueType；多字体 TTC 会报错 |
| 对照 PDF（发票图片 + 文字） | allsorts 0.16 `subset` | 只支持 TrueType `glyf` |

而 Android 系统自带的中文是 Noto Sans CJK，轮廓是 **CFF/OTF**，以上两家都解析不了。
桌面端继续用系统字体（`C:/Windows/Fonts/simhei.ttf` 等），不增加安装包体积。

## 字体信息与许可

- 字体名：WenQuanYi Micro Hei（文泉驿微米黑）0.2.0-beta
- 上游：<https://github.com/anthonyfok/fonts-wqy-microhei>
- 官网：<https://wenq.org/wqy2/index.cgi?MicroHei(en)>
- 版权：Copyright (c) 2007 Google Corp.; Copyright (c) 2008,2009 WenQuanYi Board of Trustees and Qianqian Fang
- 许可：**Apache License 2.0** 或 GPL-3+ with font embedding exception（双许可，本项目选择 Apache-2.0）
  - 完整文本：<https://www.apache.org/licenses/LICENSE-2.0>
  - 上游许可说明：<https://wenq.org/legacy/index.cgi/wqy2/index.cgi?action=browse&id=MicroHei%28en%29&revision=1>

选 Apache-2.0 而不是 GPL：本项目只是把字体嵌入应用分发，Apache-2.0 的署名 + 保留声明要求
已经足够，也不给下游使用者增加 GPL 传染性约束。

## 为什么要拆成单字体

上游以 TTC（TrueType Collection）形式发布，里面含 **Micro Hei** 与 **Micro Hei Mono** 两个字体。
`rusttype::Font::from_bytes` 内部走 `FontCollection::into_font()`，**多字体集合会直接报错**
（`Collection contains more than one font`），所以必须先把索引 0 拆出来：

```powershell
Invoke-WebRequest \
  https://github.com/anthonyfok/fonts-wqy-microhei/raw/master/wqy-microhei.ttc \
  -OutFile wqy-microhei.ttc
python scripts/extract-ttc-font.py wqy-microhei.ttc src-tauri/fonts/wqy-microhei-regular.ttf 0
```

`scripts/extract-ttc-font.py` 会：
1. 校验 sfnt 版本是 `0x00010000`（TrueType），CFF/OTF 直接报错退出；
2. 按 tag 排序重建表目录、4 字节对齐、重算每张表校验和与 `head.checkSumAdjustment`。

当前文件：4,626,376 字节，20 张表（含 `glyf` / `loca` / `cmap` / `GSUB` / `GPOS`）。

## 回归测试

```powershell
cargo test --lib --no-default-features --features pdfplumber font_source
```

覆盖四件事，换字体时必须全绿：

- 首 4 字节是 `00 01 00 00` 且存在 `glyf` 表（否则 rusttype / allsorts 都用不了）
- 常用汉字、标点、ASCII 都有字形（否则导出的 PDF 出现空白）
- `genpdf::fonts::FontData::new` 能解析（报销单 / 对照单链路）
- `cjk_font::embed_with_font` 能完成子集化 + Type0 字体构建（对照 PDF 链路）
