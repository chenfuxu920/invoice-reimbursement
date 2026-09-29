//! 水单页：把用户补充的水单文件（图片）嵌入对照单。
//!
//! 水单与发票不同——它没有 PDF 页面可拷贝，只有图片（JPG/PNG/BMP/TIFF 等）。
//! 这里把它做成一张独立的 A4 横版页面上的图像 XObject：
//! JPEG 的 8bit 灰度/彩色原样内嵌（DCTDecode，不解码不重编码，体积最小），
//! 其余格式解码为 8bit RGB 后 FlateDecode 压缩，带 alpha 的合成为白底。
//!
//! 对照单是 A4 横版，水单却多是手机竖拍/截图，方向要先摆正：
//! 1. 拍照原图的 EXIF 方向折算进绘制矩阵（像素数据不动，JPEG 仍原样内嵌）；
//! 2. 摆正后仍是竖版的，整体逆时针转 90°：长边转到水平方向（长边在上），
//!    水单头部朝左、尾部朝右——与横版页面同向，打印后顺着读即可。

use std::error::Error;
use std::io::Cursor;

use image::metadata::Orientation;
use lopdf::content::Operation;
use lopdf::{Object, Stream};

/// 仿射矩阵 (a,b,c,d,e,f)：x' = a*x + c*y + e，y' = b*x + d*y + f
type Matrix = (f32, f32, f32, f32, f32, f32);

/// 矩阵复合 `outer ∘ inner`（内容流中 outer 写在外层 cm、inner 写在内层 cm）。
fn combine(outer: Matrix, inner: Matrix) -> Matrix {
    let (a1, b1, c1, d1, e1, f1) = outer;
    let (a2, b2, c2, d2, e2, f2) = inner;
    (
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    )
}

/// EXIF 方向在图像单位方块 [0,1]² 上的变换（第 0 行像素位于 v=1 顶边）。
/// 各值与 EXIF Orientation 1..8 一一对应：矩阵把「存储方向」映到「视觉方向」。
fn orientation_matrix(o: Orientation) -> Matrix {
    use Orientation::*;
    match o {
        NoTransforms => (1.0, 0.0, 0.0, 1.0, 0.0, 0.0),      // 1：原样
        FlipHorizontal => (-1.0, 0.0, 0.0, 1.0, 1.0, 0.0),   // 2：左右镜像
        Rotate180 => (-1.0, 0.0, 0.0, -1.0, 1.0, 1.0),       // 3：掉头
        FlipVertical => (1.0, 0.0, 0.0, -1.0, 0.0, 1.0),     // 4：上下镜像
        Rotate90FlipH => (0.0, -1.0, -1.0, 0.0, 1.0, 1.0),   // 5：沿主对角线转置
        Rotate90 => (0.0, -1.0, 1.0, 0.0, 0.0, 1.0),         // 6：顺时针 90°
        Rotate270FlipH => (0.0, 1.0, 1.0, 0.0, 0.0, 0.0),    // 7：沿副对角线转置
        Rotate270 => (0.0, 1.0, -1.0, 0.0, 1.0, 0.0),        // 8：逆时针 90°
    }
}

/// 该方向是否带 90°/270° 旋转：视觉宽高与像素宽高互换。
fn orientation_swaps_size(o: Orientation) -> bool {
    use Orientation::*;
    matches!(o, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)
}

/// 水单该转多少度（顺时针）才能在对照单里「长边在上、头在左」。
///
/// - `storage_portrait`：水单原图是否竖版（高 > 宽）
/// - `upright_cw`：把图顺时针转多少度后文字正立（0/90/180/270，OCR 判定）
///
/// 长边在上优先：竖版只能转 ±90°，横版只能转 0/180°。
/// 在此前提下优先「头在左、尾在右」；头没法落到左边时回退成「文字正立」。
pub fn layout_rotation_cw(storage_portrait: bool, upright_cw: u16) -> u16 {
    match (storage_portrait, upright_cw % 360) {
        // 竖版：正立图转 270°（= 逆 90°）头部落到左边；头部本来在左/在下时转 90°（头部到左 / 文字正立）
        (true, 0) => 270,
        (true, 90) => 90,
        (true, 180) => 90,
        (true, 270) => 270,
        // 横版：长边已水平，只需在 0/180° 中选——头在左则保持不动，其余转到头在左（或正立）
        (false, 0) => 0,
        (false, 90) => 0,
        (false, 180) => 180,
        (false, 270) => 180,
        _ => 0,
    }
}

/// 顺时针转 `deg` 度的矩阵，作用在左上角为原点、尺寸 w×h 的矩形上（旋转后占 0..h × 0..w）。
fn rotation_cw_matrix(deg: u16, w: f32, h: f32) -> Matrix {
    match deg % 360 {
        90 => (0.0, -1.0, 1.0, 0.0, 0.0, w),
        180 => (-1.0, 0.0, 0.0, -1.0, w, h),
        270 => (0.0, 1.0, -1.0, 0.0, h, 0.0),
        _ => (1.0, 0.0, 0.0, 1.0, 0.0, 0.0),
    }
}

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

/// 读图片头（不解码像素），返回 (宽, 高, 颜色类型, EXIF 方向)
fn header_info(
    bytes: &[u8],
) -> Result<(u32, u32, image::ColorType, Orientation), Box<dyn Error>> {
    use image::{ImageDecoder, ImageReader};
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((w, h, decoder.color_type(), orientation))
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

/// 由图片文件构造 PDF 图像 XObject 流，连同 EXIF 方向一并返回
fn image_xobject(path: &str) -> Result<(Stream, u32, u32, Orientation), Box<dyn Error>> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取水单图片失败 {}: {}", path, e))?;
    if bytes.is_empty() {
        return Err(format!("水单图片为空: {}", path).into());
    }
    let format = image::guess_format(&bytes)
        .map_err(|_| format!("无法识别的图片格式: {}", path))?;
    let (w, h, color_type, orientation) =
        header_info(&bytes).map_err(|e| format!("解析水单图片失败 {}: {}", path, e))?;

    let mut dict = lopdf::dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => w,
        "Height" => h,
        "BitsPerComponent" => 8
    };

    // JPEG 直接原样内嵌：不重编码，文件多大 PDF 里就多大。
    // EXIF 方向不随像素走，由绘制矩阵补偿（PDF 查看器不会读图像的 EXIF）。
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
        return Ok((Stream::new(dict, bytes), w, h, orientation));
    }

    let rgb = to_rgb_bytes(&bytes).map_err(|e| format!("解码水单图片失败 {}: {}", path, e))?;
    dict.set("ColorSpace", "DeviceRGB");
    let mut stream = Stream::new(dict, rgb);
    // Stream::compress 自己判断压缩收益并写入 /FlateDecode
    stream.compress()?;
    Ok((stream, w, h, orientation))
}

/// 在页面上等比缩放并居中嵌入一张水单图片，方向自动摆正：
/// - `upright_cw` 为 OCR 判定的文字朝向（把图顺时针转多少度后文字正立），
///   按「长边在上优先、头在左次之、文字正立兜底」摆放；
/// - 未给（None，如 OCR 模型缺失/判不出）时回退到 EXIF 方向 + 竖版转 90° 的几何规则。
/// `avail` 为可用区域宽高，`center` 为该区域中心点。返回图片像素尺寸。
pub fn place_image_on_page(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    image_path: &str,
    avail: (f32, f32),
    center: (f32, f32),
    upright_cw: Option<u16>,
) -> Result<(u32, u32), Box<dyn Error>> {
    let (stream, w, h, orientation) = image_xobject(image_path)?;
    // OCR 判定了文字朝向时按它摆放：θ 相对原始像素（含 EXIF 语义），无需再套 EXIF 矩阵
    if let Some(upright_cw) = upright_cw {
        let deg = layout_rotation_cw(h > w, upright_cw);
        let swapped = deg == 90 || deg == 270;
        let (pre_w, pre_h) = if swapped { (h, w) } else { (w, h) };
        let s = (avail.0 / pre_w as f32).min(avail.1 / pre_h as f32);
        let (rect_w, rect_h) = if swapped {
            (s * h as f32, s * w as f32)
        } else {
            (s * w as f32, s * h as f32)
        };
        let x = center.0 - rect_w / 2.0;
        let y = center.1 - rect_h / 2.0;
        let matrix = combine(
            (1.0, 0.0, 0.0, 1.0, x, y),
            rotation_cw_matrix(deg, s * w as f32, s * h as f32),
        );
        draw_image(doc, page_id, stream, matrix)?;
        return Ok((w, h));
    }
    // 视觉方向的宽高：EXIF 里转了 90°/270° 的原图，横竖与像素尺寸相反
    let (vw, vh) = if orientation_swaps_size(orientation) {
        (h, w)
    } else {
        (w, h)
    };
    // 摆正后仍是竖版 → 转横放；缩放按转过之后的占位（视觉高变页面宽）计算
    let rotate = vh > vw;
    let s = if rotate {
        (avail.0 / vh as f32).min(avail.1 / vw as f32)
    } else {
        (avail.0 / vw as f32).min(avail.1 / vh as f32)
    };
    let svw = s * vw as f32; // 视觉方向缩放后的宽
    let svh = s * vh as f32; // 视觉方向缩放后的高
    let (rect_w, rect_h) = if rotate { (svh, svw) } else { (svw, svh) };
    let x = center.0 - rect_w / 2.0;
    let y = center.1 - rect_h / 2.0;

    // 变换链（外层先作用）：落到页面 → 竖版逆时针转 90° → 视觉方向缩放 → EXIF 方向
    let mut matrix: Matrix = (1.0, 0.0, 0.0, 1.0, x, y);
    if rotate {
        // 逆时针 90°：视觉顶边(v=1) → 页面左，视觉底边 → 页面右（头左尾右）
        matrix = combine(matrix, (0.0, 1.0, -1.0, 0.0, svh, 0.0));
    }
    matrix = combine(matrix, (svw, 0.0, 0.0, svh, 0.0, 0.0));
    matrix = combine(matrix, orientation_matrix(orientation));

    draw_image(doc, page_id, stream, matrix)?;
    Ok((w, h))
}

/// 按给定矩阵把图像画到页面上：注册 XObject 并追加 `q / cm / Do / Q` 内容流。
fn draw_image(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    stream: Stream,
    matrix: Matrix,
) -> Result<(), Box<dyn Error>> {
    let img_id = doc.add_object(stream);
    let img_name = format!("X{}", img_id.0);
    doc.add_xobject(page_id, img_name.as_bytes(), img_id)?;

    let (a, b, c, d, e, f) = matrix;
    let mut content = doc.get_and_decode_page_content(page_id)?;
    content.operations.push(Operation::new("q", vec![]));
    content.operations.push(Operation::new(
        "cm",
        vec![
            a.into(),
            b.into(),
            c.into(),
            d.into(),
            e.into(),
            f.into(),
        ],
    ));
    content.operations.push(Operation::new(
        "Do",
        vec![Object::Name(img_name.as_bytes().to_vec())],
    ));
    content.operations.push(Operation::new("Q", vec![]));
    doc.change_page_content(page_id, content.encode()?)?;
    Ok(())
}
