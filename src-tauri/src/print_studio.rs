use crate::models::{
    PrintBatchExportRequest, PrintBatchExportResult, PrintPhotoCandidate, PrintTrayItem,
};
use crate::organizer::sanitize_segment;
use chrono::Utc;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageBuffer, Rgb};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use walkdir::WalkDir;

const PHOTO_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];
const PRINT_SHORT_PX: u32 = 1200; // 4 in @ 300 DPI
const PRINT_LONG_PX: u32 = 1800; // 6 in @ 300 DPI
const NEAR_DUP_HAMMING_THRESHOLD: u32 = 6;

pub fn is_printable_photo_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|ext| PHOTO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Pure-Rust JPEG EXIF Orientation (tag 0x0112) reader.
/// Returns 1..=8 (defaults to 1 for PNG/WebP or JPEGs without EXIF orientation).
pub fn read_exif_orientation(path: &Path) -> u16 {
    let Ok(mut f) = File::open(path) else {
        return 1;
    };
    let mut buf = vec![0u8; 262_144];
    let n = f.read(&mut buf).unwrap_or(0);
    if n < 16 {
        return 1;
    }
    parse_jpeg_exif_orientation(&buf[..n])
}

pub fn parse_jpeg_exif_orientation(data: &[u8]) -> u16 {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return 1;
    }
    let mut pos = 2usize;
    while pos + 4 <= data.len() {
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos + 2 >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;
        // SOS or EOI — no more header segments
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            break;
        }
        if marker == 0xE1 {
            let seg = &data[pos + 2..pos + seg_len];
            if seg.len() > 14 && &seg[0..6] == b"Exif\0\0" {
                let tiff = &seg[6..];
                let little_endian = match &tiff[0..2] {
                    b"II" => true,
                    b"MM" => false,
                    _ => return 1,
                };
                let read_u16 = |off: usize| -> Option<u16> {
                    if off + 2 > tiff.len() {
                        return None;
                    }
                    Some(if little_endian {
                        u16::from_le_bytes([tiff[off], tiff[off + 1]])
                    } else {
                        u16::from_be_bytes([tiff[off], tiff[off + 1]])
                    })
                };
                let read_u32 = |off: usize| -> Option<u32> {
                    if off + 4 > tiff.len() {
                        return None;
                    }
                    Some(if little_endian {
                        u32::from_le_bytes([tiff[off], tiff[off + 1], tiff[off + 2], tiff[off + 3]])
                    } else {
                        u32::from_be_bytes([tiff[off], tiff[off + 1], tiff[off + 2], tiff[off + 3]])
                    })
                };
                let Some(ifd_off) = read_u32(4).map(|v| v as usize) else {
                    return 1;
                };
                let Some(count) = read_u16(ifd_off).map(|v| v as usize) else {
                    return 1;
                };
                for i in 0..count {
                    let entry = ifd_off + 2 + i * 12;
                    let Some(tag) = read_u16(entry) else {
                        break;
                    };
                    if tag == 0x0112 {
                        let val = read_u16(entry + 8).unwrap_or(1);
                        return if (1..=8).contains(&val) { val } else { 1 };
                    }
                }
            }
        }
        pos += seg_len;
    }
    1
}

/// Applies standard EXIF orientation (1..=8) to a decoded image.
pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Returns display dimensions after EXIF orientation and user rotation.
pub fn oriented_dimensions(
    width: u32,
    height: u32,
    exif_orientation: u16,
    rotation_deg: i32,
) -> (u32, u32) {
    let (mut w, mut h) = if matches!(exif_orientation, 5..=8) {
        (height, width)
    } else {
        (width, height)
    };
    if rotation_deg.rem_euclid(180) == 90 {
        std::mem::swap(&mut w, &mut h);
    }
    (w, h)
}

/// Computes exact effective print DPI for a 4x6 borderless fill (or fit) from source pixel dimensions.
pub fn compute_effective_dpi(
    width: u32,
    height: u32,
    exif_orientation: u16,
    rotation_deg: i32,
    fit_mode: &str,
) -> u32 {
    let (w, h) = oriented_dimensions(width, height, exif_orientation, rotation_deg);
    if w == 0 || h == 0 {
        return 0;
    }
    let is_landscape = w >= h;
    let (in_w, in_h) = if is_landscape { (6.0_f64, 4.0_f64) } else { (4.0_f64, 6.0_f64) };
    let target_aspect = in_w / in_h;
    let src_aspect = w as f64 / h as f64;

    if fit_mode == "fit" {
        let dpi_w = w as f64 / in_w;
        let dpi_h = h as f64 / in_h;
        return dpi_w.min(dpi_h).round() as u32;
    }

    // Full-bleed fill: crop excess along the wider/taller axis
    let (crop_w, crop_h) = if src_aspect > target_aspect {
        ((h as f64) * target_aspect, h as f64)
    } else {
        (w as f64, (w as f64) / target_aspect)
    };
    let dpi_x = crop_w / in_w;
    let dpi_y = crop_h / in_h;
    dpi_x.min(dpi_y).round() as u32
}

/// Computes a fast 64-bit perceptual difference hash (dHash) on a 9×8 grayscale thumbnail.
pub fn compute_dhash_from_image(img: &DynamicImage) -> u64 {
    let gray = img.resize_exact(9, 8, FilterType::Triangle).to_luma8();
    let mut hash = 0u64;
    let mut bit = 0u32;
    for y in 0..8u32 {
        for x in 0..8u32 {
            let left = gray.get_pixel(x, y)[0];
            let right = gray.get_pixel(x + 1, y)[0];
            if left > right {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

pub fn dhash_to_hex(hash: u64) -> String {
    format!("{:016x}", hash)
}

pub fn dhash_hamming(hex_a: &str, hex_b: &str) -> Option<u32> {
    if hex_a.is_empty() || hex_b.is_empty() {
        return None;
    }
    let a = u64::from_str_radix(hex_a, 16).ok()?;
    let b = u64::from_str_radix(hex_b, 16).ok()?;
    Some((a ^ b).count_ones())
}

/// Probes a single edited JPEG/PNG photo (dimensions, EXIF orientation, dHash, effective DPI).
pub fn probe_photo(path: &Path) -> Result<PrintPhotoCandidate, String> {
    if !path.is_file() {
        return Err(format!("Photo does not exist: {}", path.display()));
    }
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("photo.jpg")
        .to_string();
    let file_size = fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
    let exif_orientation = read_exif_orientation(path);

    let (raw_w, raw_h, dhash_hex) = match image::open(path) {
        Ok(img) => {
            let (w, h) = img.dimensions();
            let oriented = apply_exif_orientation(img, exif_orientation);
            let dh = dhash_to_hex(compute_dhash_from_image(&oriented));
            (w, h, dh)
        }
        Err(e) => return Err(format!("Failed to decode {}: {}", filename, e)),
    };

    let (disp_w, disp_h) = oriented_dimensions(raw_w, raw_h, exif_orientation, 0);
    let effective_dpi = compute_effective_dpi(raw_w, raw_h, exif_orientation, 0, "fill");

    Ok(PrintPhotoCandidate {
        file_path: path.to_string_lossy().to_string(),
        filename,
        width: disp_w,
        height: disp_h,
        exif_orientation,
        dhash: dhash_hex,
        file_size,
        effective_dpi,
    })
}

/// Fast 4-thread folder scan for printable JPEG/PNG/WebP photos.
pub fn scan_photo_folder(folder_path: &Path) -> Result<Vec<PrintPhotoCandidate>, String> {
    if !folder_path.exists() || !folder_path.is_dir() {
        return Err(format!(
            "Photo folder does not exist: {}",
            folder_path.display()
        ));
    }
    let mut paths: Vec<PathBuf> = WalkDir::new(folder_path)
        .max_depth(3)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && is_printable_photo_path(e.path()))
        .map(|e| e.path().to_path_buf())
        .collect();
    paths.sort();

    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let mut results = if paths.len() < 4 {
        paths
            .iter()
            .filter_map(|p| probe_photo(p).ok())
            .collect::<Vec<_>>()
    } else {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 4);
        let chunk_size = paths.len().div_ceil(workers);
        let mut combined = Vec::with_capacity(paths.len());
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in paths.chunks(chunk_size) {
                handles.push(scope.spawn(move || {
                    chunk
                        .iter()
                        .filter_map(|p| probe_photo(p).ok())
                        .collect::<Vec<_>>()
                }));
            }
            for h in handles {
                if let Ok(part) = h.join() {
                    combined.extend(part);
                }
            }
        });
        combined
    };

    results.sort_by(|a, b| a.filename.cmp(&b.filename));
    Ok(results)
}

/// Converts probed photo paths into initial `PrintTrayItem` records ready for SQLite insertion.
pub fn build_tray_items_from_paths(file_paths: &[String]) -> Vec<PrintTrayItem> {
    let now = Utc::now().to_rfc3339();
    file_paths
        .iter()
        .filter_map(|p_str| {
            let p = Path::new(p_str);
            if !is_printable_photo_path(p) {
                return None;
            }
            let cand = probe_photo(p).ok()?;
            // Store pre-EXIF raw dimensions so `oriented_dimensions` applies EXIF once cleanly,
            // OR store oriented dims with exif_orientation=1? Better: store exact raw dimensions!
            let (raw_w, raw_h) = image::image_dimensions(p).unwrap_or((cand.width, cand.height));
            Some(PrintTrayItem {
                id: Uuid::new_v4().to_string(),
                file_path: cand.file_path,
                filename: cand.filename,
                width: raw_w,
                height: raw_h,
                exif_orientation: cand.exif_orientation,
                dhash: cand.dhash,
                focal_x: 0.5,
                focal_y: 0.5,
                rotation_deg: 0,
                fit_mode: "fill".to_string(),
                copies: 1,
                sort_order: 0,
                added_at: now.clone(),
                effective_dpi: cand.effective_dpi,
                near_duplicate_names: Vec::new(),
            })
        })
        .collect()
}

/// Enriches persisted tray items with exact cropped effective DPI and quiet burst near-duplicate flags.
pub fn enrich_tray_items(items: &mut [PrintTrayItem]) {
    for item in items.iter_mut() {
        item.effective_dpi = compute_effective_dpi(
            item.width,
            item.height,
            item.exif_orientation,
            item.rotation_deg,
            &item.fit_mode,
        );
        item.near_duplicate_names.clear();
    }

    let snapshot: Vec<(String, String, String)> = items
        .iter()
        .map(|it| (it.id.clone(), it.filename.clone(), it.dhash.clone()))
        .collect();

    for item in items.iter_mut() {
        for (other_id, other_name, other_hash) in &snapshot {
            if other_id == &item.id {
                continue;
            }
            if let Some(dist) = dhash_hamming(&item.dhash, other_hash) {
                if dist <= NEAR_DUP_HAMMING_THRESHOLD {
                    item.near_duplicate_names.push(other_name.clone());
                }
            }
        }
    }
}

/// Injects/replaces a standard JFIF APP0 300×300 DPI density marker right after the JPEG SOI (`FF D8`).
pub fn inject_jfif_300dpi(jpeg_bytes: &[u8]) -> Vec<u8> {
    if jpeg_bytes.len() < 4 || jpeg_bytes[0] != 0xFF || jpeg_bytes[1] != 0xD8 {
        return jpeg_bytes.to_vec();
    }
    // Standard 18-byte JFIF APP0 header: units=1 (DPI), Xdensity=300 (0x012C), Ydensity=300 (0x012C)
    const JFIF_300: [u8; 18] = [
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x01, 0x01, 0x2C, 0x01,
        0x2C, 0x00, 0x00,
    ];

    let mut out = Vec::with_capacity(jpeg_bytes.len() + 18);
    out.extend_from_slice(&[0xFF, 0xD8]);
    out.extend_from_slice(&JFIF_300);

    // Skip an existing APP0 JFIF segment if encoder emitted one at offset 2
    let mut body_start = 2usize;
    if jpeg_bytes.len() >= 11
        && jpeg_bytes[2] == 0xFF
        && jpeg_bytes[3] == 0xE0
        && &jpeg_bytes[6..11] == b"JFIF\0"
    {
        let seg_len = u16::from_be_bytes([jpeg_bytes[4], jpeg_bytes[5]]) as usize;
        if 4 + seg_len <= jpeg_bytes.len() {
            body_start = 4 + seg_len;
        }
    }
    out.extend_from_slice(&jpeg_bytes[body_start..]);
    out
}

/// Renders one staged photo to an exact 300 DPI 4×6 `RgbImage` (`1200×1800` or `1800×1200`).
/// Shared by JPEG/PDF export and native Win32 GDI direct printing.
pub fn render_4x6_rgb(
    item: &PrintTrayItem,
    auto_rotate_for_tray: bool,
) -> Result<image::RgbImage, String> {
    let raw = image::open(&item.file_path)
        .map_err(|e| format!("Failed to open {}: {}", item.filename, e))?;
    let mut img = apply_exif_orientation(raw, item.exif_orientation);
    img = match item.rotation_deg.rem_euclid(360) {
        90 => img.rotate90(),
        180 => img.rotate180(),
        270 => img.rotate270(),
        _ => img,
    };

    let (src_w, src_h) = img.dimensions();
    if src_w == 0 || src_h == 0 {
        return Err(format!("Invalid image dimensions for {}", item.filename));
    }

    let is_landscape = src_w >= src_h;
    let (dst_w, dst_h) = if is_landscape {
        (PRINT_LONG_PX, PRINT_SHORT_PX) // 1800 x 1200
    } else {
        (PRINT_SHORT_PX, PRINT_LONG_PX) // 1200 x 1800
    };

    let rendered: DynamicImage = if item.fit_mode == "fit" {
        // Fit entirely inside 4x6 on clean white paper
        let scale = (dst_w as f64 / src_w as f64).min(dst_h as f64 / src_h as f64);
        let new_w = ((src_w as f64 * scale).round() as u32).clamp(1, dst_w);
        let new_h = ((src_h as f64 * scale).round() as u32).clamp(1, dst_h);
        let resized = img
            .resize_exact(new_w, new_h, FilterType::CatmullRom)
            .to_rgb8();
        let mut canvas = ImageBuffer::from_pixel(dst_w, dst_h, Rgb([255u8, 255u8, 255u8]));
        let ox = (dst_w - new_w) / 2;
        let oy = (dst_h - new_h) / 2;
        image::imageops::overlay(&mut canvas, &resized, ox as i64, oy as i64);
        DynamicImage::ImageRgb8(canvas)
    } else {
        // Full-bleed 4x6 borderless fill centered on user's (focal_x, focal_y)
        let target_aspect = dst_w as f64 / dst_h as f64;
        let src_aspect = src_w as f64 / src_h as f64;
        let (crop_w, crop_h) = if src_aspect > target_aspect {
            let cw = ((src_h as f64) * target_aspect).round() as u32;
            (cw.clamp(1, src_w), src_h)
        } else {
            let ch = ((src_w as f64) / target_aspect).round() as u32;
            (src_w, ch.clamp(1, src_h))
        };

        let fx = item.focal_x.clamp(0.0, 1.0);
        let fy = item.focal_y.clamp(0.0, 1.0);
        let max_x = src_w.saturating_sub(crop_w);
        let max_y = src_h.saturating_sub(crop_h);
        let crop_x = ((fx * src_w as f64 - crop_w as f64 / 2.0).round() as i64)
            .clamp(0, max_x as i64) as u32;
        let crop_y = ((fy * src_h as f64 - crop_h as f64 / 2.0).round() as i64)
            .clamp(0, max_y as i64) as u32;

        let cropped = img.crop_imm(crop_x, crop_y, crop_w, crop_h);
        cropped.resize_exact(dst_w, dst_h, FilterType::CatmullRom)
    };

    let final_img = if auto_rotate_for_tray && rendered.width() > rendered.height() {
        rendered.rotate90()
    } else {
        rendered
    };

    Ok(final_img.to_rgb8())
}

/// Renders one staged photo to an exact 300 DPI 4×6 JPEG (`1200×1800` or `1800×1200`).
/// When `auto_rotate_for_tray` is true, landscape shots are rotated 90° CW into `1200×1800`
/// so every sheet feeds uniformly into a 4×6 home photo printer tray.
pub fn render_4x6_jpeg(
    item: &PrintTrayItem,
    auto_rotate_for_tray: bool,
) -> Result<(Vec<u8>, u32, u32), String> {
    let rgb = render_4x6_rgb(item, auto_rotate_for_tray)?;
    let (out_w, out_h) = rgb.dimensions();
    let mut raw_jpeg = Vec::with_capacity(512 * 1024);
    let mut encoder = JpegEncoder::new_with_quality(&mut raw_jpeg, 95);
    encoder
        .encode(rgb.as_raw(), out_w, out_h, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("JPEG encode failed for {}: {}", item.filename, e))?;

    Ok((inject_jfif_300dpi(&raw_jpeg), out_w, out_h))
}

/// Pure-Rust PDF 1.4 writer embedding 300 DPI JPEGs losslessly (`/Filter /DCTDecode`)
/// onto exact 4×6 inch (`288 × 432 pt` portrait or `432 × 288 pt` landscape) pages.
pub fn write_4x6_pdf(pages: &[(Vec<u8>, u32, u32)], output_path: &Path) -> Result<(), String> {
    if pages.is_empty() {
        return Err("No pages to write to PDF.".to_string());
    }
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut pdf: Vec<u8> = Vec::with_capacity(pages.len() * 600_000);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = Vec::new();
    // Object 1: Catalog, Object 2: Pages
    // Per page i (0..n):
    //   img_obj     = 3 + i * 3
    //   content_obj = 4 + i * 3
    //   page_obj    = 5 + i * 3
    let page_obj_ids: Vec<usize> = (0..pages.len()).map(|i| 5 + i * 3).collect();

    // Obj 1: Catalog
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // Obj 2: Pages
    offsets.push(pdf.len());
    let kids: String = page_obj_ids
        .iter()
        .map(|id| format!("{} 0 R", id))
        .collect::<Vec<_>>()
        .join(" ");
    pdf.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids,
            pages.len()
        )
        .as_bytes(),
    );

    for (i, (jpeg_bytes, px_w, px_h)) in pages.iter().enumerate() {
        let img_id = 3 + i * 3;
        let content_id = 4 + i * 3;
        let page_id = 5 + i * 3;

        // Exact 4x6 inch physical points (72 pt/in)
        let (pt_w, pt_h) = if px_w >= px_h {
            (432.0_f64, 288.0_f64)
        } else {
            (288.0_f64, 432.0_f64)
        };

        // Image XObject (DCTDecode raw JPEG)
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{img_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {px_w} /Height {px_h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                jpeg_bytes.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(jpeg_bytes);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");

        // Content stream drawing image full-bleed onto the 4x6 MediaBox
        let stream_cmd = format!("q\n{pt_w:.2} 0 0 {pt_h:.2} 0 0 cm\n/Im0 Do\nQ\n");
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream_cmd}endstream\nendobj\n",
                stream_cmd.len()
            )
            .as_bytes(),
        );

        // Page object
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pt_w:.2} {pt_h:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
            )
            .as_bytes(),
        );
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {total_objs}\n0000000000 65535 f \n").as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );

    let mut file = File::create(output_path).map_err(|e| format!("Failed to create PDF: {}", e))?;
    file.write_all(&pdf)
        .map_err(|e| format!("Failed to write PDF: {}", e))?;
    Ok(())
}

fn sheet_cache_key(item: &PrintTrayItem, auto_rotate_for_tray: bool) -> String {
    let file_size = fs::metadata(&item.file_path).map(|m| m.len()).unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(item.file_path.as_bytes());
    hasher.update(file_size.to_le_bytes());
    hasher.update(((item.focal_x * 1000.0).round() as i32).to_le_bytes());
    hasher.update(((item.focal_y * 1000.0).round() as i32).to_le_bytes());
    hasher.update(item.rotation_deg.to_le_bytes());
    hasher.update(item.fit_mode.as_bytes());
    hasher.update([auto_rotate_for_tray as u8]);
    let digest = format!("{:x}", hasher.finalize());
    format!("sheet_{}.jpg", &digest[..16])
}

/// Renders unique tray items in parallel (up to 4 threads) preserving exact tray order.
pub fn render_tray_rgb_parallel(
    items: &[PrintTrayItem],
    auto_rotate_for_tray: bool,
) -> Result<Vec<(image::RgbImage, usize)>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    if items.len() == 1 {
        let rgb = render_4x6_rgb(&items[0], auto_rotate_for_tray)?;
        return Ok(vec![(rgb, items[0].copies.clamp(1, 99) as usize)]);
    }

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 4)
        .min(items.len());
    let chunk_size = items.len().div_ceil(workers);
    let mut ordered: Vec<(image::RgbImage, usize)> = Vec::with_capacity(items.len());

    std::thread::scope(|scope| -> Result<(), String> {
        let mut handles = Vec::new();
        for chunk in items.chunks(chunk_size) {
            handles.push(scope.spawn(move || -> Result<Vec<(image::RgbImage, usize)>, String> {
                let mut part = Vec::with_capacity(chunk.len());
                for item in chunk {
                    let rgb = render_4x6_rgb(item, auto_rotate_for_tray)?;
                    part.push((rgb, item.copies.clamp(1, 99) as usize));
                }
                Ok(part)
            }));
        }
        for h in handles {
            let part = h
                .join()
                .map_err(|_| "Worker thread panicked while rendering 4×6 print pages".to_string())??;
            ordered.extend(part);
        }
        Ok(())
    })?;

    Ok(ordered)
}

/// Renders exact 300 DPI borderless print sheets in parallel with content-hashed caching
/// into `cache_dir/print_sheets/` for instant native Windows 4×6 print preview.
pub fn prepare_direct_print_sheets(
    items: &[PrintTrayItem],
    cache_dir: &Path,
    auto_rotate_for_tray: bool,
) -> Result<Vec<String>, String> {
    if items.is_empty() {
        return Err("Your 4×6 Print Tray is empty.".to_string());
    }
    let sheets_dir = cache_dir.join("print_sheets");
    fs::create_dir_all(&sheets_dir).map_err(|e| e.to_string())?;

    // Determine target cache path for every unique item; only render cache misses in parallel!
    let targets: Vec<(usize, &PrintTrayItem, PathBuf)> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (i, item, sheets_dir.join(sheet_cache_key(item, auto_rotate_for_tray))))
        .collect();

    let misses: Vec<(&PrintTrayItem, &PathBuf)> = targets
        .iter()
        .filter(|(_, _, p)| !p.is_file())
        .map(|(_, item, p)| (*item, p))
        .collect();

    if !misses.is_empty() {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 4)
            .min(misses.len());
        let chunk_size = misses.len().div_ceil(workers);
        std::thread::scope(|scope| -> Result<(), String> {
            let mut handles = Vec::new();
            for chunk in misses.chunks(chunk_size) {
                handles.push(scope.spawn(move || -> Result<(), String> {
                    for &(item, path) in chunk {
                        let (jpeg, _, _) = render_4x6_jpeg(item, auto_rotate_for_tray)?;
                        fs::write(path, &jpeg)
                            .map_err(|e| format!("Failed writing print sheet: {}", e))?;
                    }
                    Ok(())
                }));
            }
            for h in handles {
                h.join()
                    .map_err(|_| "Worker thread panicked while preparing print sheets".to_string())??;
            }
            Ok(())
        })?;
    }

    // Expand copies by reusing the exact same cached 300 DPI sheet path (zero redundant disk/decode work)
    let mut sheet_paths: Vec<String> = Vec::new();
    for (_, item, path) in targets {
        let path_str = path.to_string_lossy().to_string();
        let copies = item.copies.clamp(1, 99) as usize;
        for _ in 0..copies {
            sheet_paths.push(path_str.clone());
        }
    }
    Ok(sheet_paths)
}

/// Exports the staged 4×6 print batch in parallel as a 300 DPI multi-page PDF and/or cropped 300 DPI JPEGs folder.
pub fn export_print_batch(
    items: &[PrintTrayItem],
    req: &PrintBatchExportRequest,
) -> Result<PrintBatchExportResult, String> {
    if items.is_empty() {
        return Err("Your 4×6 Print Tray is empty.".to_string());
    }
    if !req.export_pdf && !req.export_jpegs {
        return Err("Enable at least one output format (4×6 PDF or 300 DPI JPEGs).".to_string());
    }
    let out_root = Path::new(req.output_dir.trim());
    if req.output_dir.trim().is_empty() {
        return Err("Select an export destination folder first.".to_string());
    }
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create export folder: {}", e))?;

    let batch_slug = sanitize_segment(&req.batch_name, "4x6_Print_Batch");
    let batch_dir = out_root.join(&batch_slug);
    fs::create_dir_all(&batch_dir).map_err(|e| e.to_string())?;

    // Render all unique 300 DPI JPEGs in parallel (up to 4 threads) preserving exact tray order
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 4)
        .min(items.len());
    let chunk_size = items.len().div_ceil(workers);
    let mut rendered_jpegs: Vec<(Vec<u8>, u32, u32)> = Vec::with_capacity(items.len());

    std::thread::scope(|scope| -> Result<(), String> {
        let mut handles = Vec::new();
        for chunk in items.chunks(chunk_size) {
            let auto_rot = req.auto_rotate_for_tray;
            handles.push(scope.spawn(move || -> Result<Vec<(Vec<u8>, u32, u32)>, String> {
                let mut part = Vec::with_capacity(chunk.len());
                for item in chunk {
                    part.push(render_4x6_jpeg(item, auto_rot)?);
                }
                Ok(part)
            }));
        }
        for h in handles {
            let part = h
                .join()
                .map_err(|_| "Worker thread panicked during 4×6 batch export".to_string())??;
            rendered_jpegs.extend(part);
        }
        Ok(())
    })?;

    let mut pdf_pages: Vec<(Vec<u8>, u32, u32)> = Vec::new();
    let jpegs_dir = if req.export_jpegs {
        let d = batch_dir.join("4x6_300DPI_JPEGs");
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Some(d)
    } else {
        None
    };

    let mut jpeg_files_written = 0usize;
    let mut total_pages = 0usize;

    for (idx, (item, (jpeg, w, h))) in items.iter().zip(rendered_jpegs).enumerate() {
        let copies = item.copies.clamp(1, 99) as usize;
        total_pages += copies;

        if req.export_pdf {
            for _ in 0..copies {
                pdf_pages.push((jpeg.clone(), w, h));
            }
        }

        if let Some(ref jdir) = jpegs_dir {
            let stem = Path::new(&item.filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("photo");
            let safe_stem = sanitize_segment(stem, "photo");

            if req.duplicate_jpeg_copies && copies > 1 {
                for c in 1..=copies {
                    let fname = format!("{:03}_{}_copy{}.jpg", idx + 1, safe_stem, c);
                    fs::write(jdir.join(fname), &jpeg).map_err(|e| e.to_string())?;
                    jpeg_files_written += 1;
                }
            } else {
                let fname = if copies > 1 {
                    format!("{:03}_{}_x{}.jpg", idx + 1, safe_stem, copies)
                } else {
                    format!("{:03}_{}.jpg", idx + 1, safe_stem)
                };
                fs::write(jdir.join(fname), &jpeg).map_err(|e| e.to_string())?;
                jpeg_files_written += 1;
            }
        }
    }

    let pdf_path = if req.export_pdf {
        let p = batch_dir.join(format!("{}_4x6_300DPI.pdf", batch_slug));
        write_4x6_pdf(&pdf_pages, &p)?;
        Some(p.to_string_lossy().to_string())
    } else {
        None
    };

    Ok(PrintBatchExportResult {
        pdf_path,
        jpegs_dir: jpegs_dir.map(|d| d.to_string_lossy().to_string()),
        total_pages,
        unique_photos: items.len(),
        jpeg_files_written,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    fn make_test_photo(path: &Path, w: u32, h: u32, left_color: [u8; 3], right_color: [u8; 3]) {
        let mut img = ImageBuffer::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let px = if x < w / 2 { left_color } else { right_color };
                img.put_pixel(x, y, Rgb(px));
            }
        }
        img.save(path).unwrap();
    }

    #[test]
    fn parses_jpeg_exif_orientation_tag_accurately() {
        // Minimal synthetic JPEG with EXIF APP1 (little-endian II, 1 IFD0 entry: tag 0x0112 = 6 -> 90 CW)
        let mut data = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let mut payload = Vec::new();
        payload.extend_from_slice(b"Exif\0\0");
        payload.extend_from_slice(b"II"); // little endian
        payload.extend_from_slice(&42u16.to_le_bytes());
        payload.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset = 8
        payload.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        payload.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        payload.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        payload.extend_from_slice(&1u32.to_le_bytes()); // count
        payload.extend_from_slice(&6u16.to_le_bytes()); // value = 6 (Rotate 90 CW)
        payload.extend_from_slice(&0u16.to_le_bytes()); // padding
        let len = (payload.len() + 2) as u16;
        data.extend_from_slice(&len.to_be_bytes());
        data.extend_from_slice(&payload);
        data.extend_from_slice(&[0xFF, 0xD9]);

        assert_eq!(parse_jpeg_exif_orientation(&data), 6);
        assert_eq!(oriented_dimensions(4000, 3000, 6, 0), (3000, 4000));
    }

    #[test]
    fn renders_exact_4x6_300dpi_jpeg_respecting_focal_point_and_tray_rotation() {
        let base = std::env::temp_dir().join(format!("qs_print_{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let photo_path = base.join("wide_shot.png");
        // 2400x1200 (2:1 wide) -> left half bright red, right half bright blue
        make_test_photo(&photo_path, 2400, 1200, [220, 20, 20], [20, 40, 220]);

        let mut item = build_tray_items_from_paths(&[photo_path.to_string_lossy().to_string()])
            .pop()
            .unwrap();
        assert_eq!(item.effective_dpi, 300);

        // Focal point all the way left -> cropped 1800x1200 should be predominantly red
        item.focal_x = 0.0;
        let (jpeg_land, w, h) = render_4x6_jpeg(&item, false).unwrap();
        assert_eq!((w, h), (1800, 1200));
        // Verify JFIF 300 DPI marker injected right after SOI
        assert_eq!(&jpeg_land[0..4], &[0xFF, 0xD8, 0xFF, 0xE0]);
        assert_eq!(&jpeg_land[13..18], &[0x01, 0x01, 0x2C, 0x01, 0x2C]);

        let decoded = image::load_from_memory(&jpeg_land).unwrap().to_rgb8();
        let left_px = decoded.get_pixel(200, 600);
        assert!(left_px[0] > 180 && left_px[2] < 60, "Left focal crop should preserve red half");

        // Auto-rotate landscape for 4x6 tray -> outputs 1200x1800 portrait
        let (_jpeg_tray, tw, th) = render_4x6_jpeg(&item, true).unwrap();
        assert_eq!((tw, th), (1200, 1800));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn dhash_flags_burst_near_duplicates_and_ignores_distinct_photos() {
        let base = std::env::temp_dir().join(format!("qs_dhash_{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();

        let p1 = base.join("burst_1.png");
        let p2 = base.join("burst_2.png");
        let p3 = base.join("other.png");

        // Two nearly identical 2D wave scenes vs a distinct inverted pattern
        let mut img1 = ImageBuffer::new(160, 120);
        let mut img2 = ImageBuffer::new(160, 120);
        let mut img3 = ImageBuffer::new(160, 120);
        for y in 0..120u32 {
            for x in 0..160u32 {
                let wave = (((x as f32 * 0.08).sin() + (y as f32 * 0.09).cos()) * 0.25 + 0.5) * 255.0;
                let v = wave.clamp(0.0, 255.0) as u8;
                img1.put_pixel(x, y, Rgb([v, v, v]));
                img2.put_pixel(x, y, Rgb([v.saturating_add(4), v, v]));
                let inv = 255u8.saturating_sub(v);
                img3.put_pixel(x, y, Rgb([inv, inv, inv]));
            }
        }
        img1.save(&p1).unwrap();
        img2.save(&p2).unwrap();
        img3.save(&p3).unwrap();

        let mut items = build_tray_items_from_paths(&[
            p1.to_string_lossy().to_string(),
            p2.to_string_lossy().to_string(),
            p3.to_string_lossy().to_string(),
        ]);
        enrich_tray_items(&mut items);

        assert!(items[0].near_duplicate_names.contains(&"burst_2.png".to_string()));
        assert!(!items[0].near_duplicate_names.contains(&"other.png".to_string()));
        assert!(items[2].near_duplicate_names.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn exports_valid_multipage_4x6_pdf_and_cropped_jpegs_matching_copy_counts() {
        let base = std::env::temp_dir().join(format!("qs_pdf_{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let photo_path = base.join("portrait.png");
        make_test_photo(&photo_path, 1200, 1800, [40, 120, 200], [200, 120, 40]);

        let db = Database::open(&base.join("tray.db")).unwrap();
        let init_items = build_tray_items_from_paths(&[photo_path.to_string_lossy().to_string()]);
        let saved = db.upsert_print_tray_items(&init_items).unwrap();
        let updated = db
            .update_print_tray_item(
                &saved[0].id,
                &crate::models::PrintTrayPatch {
                    copies: Some(3),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.copies, 3);

        let tray = db.list_print_tray().unwrap();
        let export_dir = base.join("out");
        let res = export_print_batch(
            &tray,
            &PrintBatchExportRequest {
                output_dir: export_dir.to_string_lossy().to_string(),
                batch_name: "Tokyo Trip".to_string(),
                export_pdf: true,
                export_jpegs: true,
                duplicate_jpeg_copies: true,
                auto_rotate_for_tray: true,
            },
        )
        .unwrap();

        assert_eq!(res.total_pages, 3);
        assert_eq!(res.unique_photos, 1);
        assert_eq!(res.jpeg_files_written, 3);

        let pdf_bytes = fs::read(res.pdf_path.unwrap()).unwrap();
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_text.contains("/Count 3"));
        assert!(pdf_text.contains("/MediaBox [0 0 288.00 432.00]"));
        assert!(pdf_text.contains("/Filter /DCTDecode"));
        assert!(pdf_text.trim_end().ends_with("%%EOF"));

        let _ = fs::remove_dir_all(&base);
    }
}
