#!/usr/bin/env python3
"""从 TTC（TrueType Collection）里提取单个字体，输出独立的 TTF。

## 为什么需要它

Android 端要把中文字体嵌进 APK（系统自带的 Noto CJK 是 CFF/OTF 轮廓，而
genpdf 依赖的 rusttype 与 allsorts 的 subset 都只认 TrueType glyf 轮廓）。
选用的文泉驿微米黑以 TTC 形式分发，里面含 2 个字体（Micro Hei / Micro Hei Mono），
而 `rusttype::Font::from_bytes` 走的是 `FontCollection::into_font()`，
**多字体集合会直接报错**，所以必须先拆成单字体 TTF。

## TTC 结构

    "ttcf" | version(4) | numFonts(4) | offset[numFonts](4 each)
    每个 offset 指向一个子字体的 sfnt header：
        sfntVersion(4) | numTables(2) | searchRange(2) | entrySelector(2) | rangeShift(2)
        tableRecord[numTables] = { tag(4) | checkSum(4) | offset(4) | length(4) }
    注意：tableRecord 里的 offset 是**相对整个 TTC 文件**的绝对偏移，
    各子字体共享同一份表数据。

所以提取 = 收集该子字体的表 → 按 tag 排序重新组装成独立 sfnt →
重算 head.checkSumAdjustment（布局变了，这个值必须跟着变）。

用法：
    python scripts/extract-ttc-font.py <输入.ttc> <输出.ttf> [字体索引]
"""

import struct
import sys
from pathlib import Path


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from(">H", buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from(">I", buf, off)[0]


def table_checksum(data: bytes) -> int:
    """按 sfnt 规范对 4 字节对齐的整数求和（末尾不足补 0）。"""
    total = 0
    padded = data + b"\0" * (-len(data) % 4)
    for i in range(0, len(padded), 4):
        total = (total + struct.unpack_from(">I", padded, i)[0]) & 0xFFFFFFFF
    return total


def extract(ttc_path: Path, out_path: Path, index: int) -> None:
    data = ttc_path.read_bytes()
    if data[:4] != b"ttcf":
        raise SystemExit(f"{ttc_path} 不是 TTC（magic={data[:4]!r}）")

    num_fonts = u32(data, 8)
    if index >= num_fonts:
        raise SystemExit(f"字体索引 {index} 越界，文件里共 {num_fonts} 个字体")

    sfnt_off = u32(data, 12 + index * 4)
    sfnt_version = u32(data, sfnt_off)
    if sfnt_version != 0x00010000:
        raise SystemExit(
            f"索引 {index} 的字体不是 TrueType glyf 轮廓（sfntVersion=0x{sfnt_version:08X}）。"
            " CFF/OTF 字体无法被 rusttype / allsorts subset 使用，请换一个字体来源。"
        )

    num_tables = u16(data, sfnt_off + 4)
    tables = []
    for i in range(num_tables):
        rec = sfnt_off + 12 + i * 16
        tag = data[rec:rec + 4]
        off = u32(data, rec + 8)
        length = u32(data, rec + 12)
        tables.append([tag, data[off:off + length]])
    tables.sort(key=lambda t: t[0])  # sfnt 要求表目录按 tag 升序

    n = len(tables)
    entry_selector = max((n.bit_length() - 1), 0)
    search_range = 16 * (1 << entry_selector)
    range_shift = 16 * n - search_range

    dir_len = 12 + n * 16
    header = struct.pack(">IHHHH", 0x00010000, n, search_range, entry_selector, range_shift)

    payload = bytearray()
    records = bytearray()
    for tag, content in tables:
        if tag == b"head" and len(content) >= 12:
            content = bytearray(content)
            content[8:12] = b"\0\0\0\0"  # 先清零，最后统一算
            content = bytes(content)
        offset = dir_len + len(payload)
        records += struct.pack(">4sIII", tag, table_checksum(content), offset, len(content))
        payload += content
        payload += b"\0" * (-len(payload) % 4)  # 表数据 4 字节对齐

    out = bytearray(header + bytes(records) + bytes(payload))

    # head.checkSumAdjustment = 0xB1B0AFBA - 整文件校验和
    total = table_checksum(bytes(out))
    adj = (0xB1B0AFBA - total) & 0xFFFFFFFF
    for tag, content in tables:
        if tag != b"head":
            continue
        head_dir_off = 12 + [t[0] for t in tables].index(b"head") * 16
        head_off = u32(bytes(out), head_dir_off + 8)
        struct.pack_into(">I", out, head_off + 8, adj)
        break

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(bytes(out))
    tags = ",".join(t[0].decode("ascii", "replace") for t in tables)
    print(f"已写出 {out_path}（{len(out)} 字节，{n} 张表）")
    print(f"表目录: {tags}")


def main() -> None:
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    src = Path(sys.argv[1])
    dst = Path(sys.argv[2])
    idx = int(sys.argv[3]) if len(sys.argv) > 3 else 0
    extract(src, dst, idx)


if __name__ == "__main__":
    main()
