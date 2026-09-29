//! 水单页：把用户补充的水单文件（图片）嵌入对照单。
//!
//! 水单与发票不同——它没有 PDF 页面可拷贝，只有图片（JPG/PNG/BMP/TIFF 等）。
//! 这里把它做成一张独立的 A4 横版页面上的图像 XObject：
//! JPEG 的 8bit 灰度/彩色原样内嵌（DCTDecode，不解码不重编码，体积最小），
//! 其余格式解码为 8bit RGB 后 FlateDecode 压缩，带 alpha 的合成为白底。

use std::error::Error;
use std::io::Cursor;

use lopdf::Stream;

/// 是否是可嵌入的图片格式（与 image_embedder::is_supported_image 保持一致）
pub fn is_image_file(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tiff")
}

pub fn is_pdf_file(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    ext == "pdf"
}

/// 读图片头（不解码像素），返回 (宽, 高, 颜色类型)
fn header_info(bytes: &[u8]) -> Result<(u32, u32, image::ColorType), Box<dyn Error>> {
    use image::{ImageDecoder, ImageReader};
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    Ok((w, h, decoder.color_type()))
}

/// 解码为 8 位 RGB 字节；带 alpha 的像素合成到白底（水单上的透明区域应为白纸）
fn to_rgb_bytes(bytes: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    use image::ColorType;
    let img = image::load_from_memory(bytes)?;
    match img.color() {
        ColorType::Rgb8 => Ok(img.into_bytes()),
        ColorType::Rgba8 => {
            let rgba = img.into_rgba8();
            let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
            for px in rgba.chunks_exact(4) {
                let a = px[3] as u32;
                let inv = 255 - a;
                out.push(((px[0] as u32 * a + 255 * inv) / 255) as u8);
                out.push(((px[1] as u32 * a + 255 * inv) / 255) as u8);
                out.push(((px[2] as u32 * a + 255 * inv) / 255) as u8);
            }
            Ok(out)
        }
        _ => Ok(img.to_rgb8().into_raw()),
    }
}

/// 由图片文件构造 PDF 图像 XObject 流
fn image_xobject(path: &str) -> Result<(Stream, u32, u32), Box<dyn Error>> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取水单图片失败 {}: {}", path, e))?;
    if bytes.is_empty() {
        return Err(format!("水单图片为空: {}", path).into());
    }
    let format = image::guess_format(&bytes)
        .map_err(|_| format!("无法识别的图片格式: {}", path))?;
    let (w, h, color_type) = header_info(&bytes).map_err(|e| {
        format!("解析水单图片失败 {}: {}", path, e)
    })?;

    let mut dict = lopdf::dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => w,
        "Height" => h,
        "BitsPerComponent" => 8
    };

    // JPEG 直接原样内嵌：不重编码，文件多大 PDF 里就多大
    if format == image::ImageFormat::Jpeg
        && matches!(color_type, image::ColorType::L8 | image::ColorType::Rgb8)
    {
        dict.set(
            "ColorSpace",
            if color_type == image::ColorType::Rgb8 {
                "DeviceRGB"
            } else {
                "DeviceGray"
            },
        );
        dict.set("Filter", "DCTDecode");
        return Ok((Stream::new(dict, bytes), w, h));
    }

    let rgb = to_rgb_bytes(&bytes).map_err(|e| format!("解码水单图片失败 {}: {}", path, e))?;
    dict.set("ColorSpace", "DeviceRGB");
    let mut stream = Stream::new(dict, rgb);
    // Stream::compress 自己判断压缩收益并写入 /FlateDecode
    stream.compress()?;
    Ok((stream, w, h))
}

/// 在页面上等比缩放并居中嵌入一张水单图片。
/// `avail` 为可用区域宽高，`center` 为该区域中心点。返回图片像素尺寸。
pub fn place_image_on_page(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    image_path: &str,
    avail: (f32, f32),
    center: (f32, f32),
) -> Result<(u32, u32), Box<dyn Error>> {
    let (stream, w, h) = image_xobject(image_path)?;
    let s = (avail.0 / w as f32).min(avail.1 / h as f32);
    let dw = s * w as f32;
    let dh = s * h as f32;
    let x = center.0 - dw / 2.0;
    let y = center.1 - dh / 2.0;
    doc.insert_image(page_id, stream, (x, y), (dw, dh))?;
    Ok((w, h))
}
