use crate::probe::{MediaProbe, StreamKind};
use gpui::{Image, ImageFormat};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub enum Preview {
    /// Still image loaded from disk by GPUI's image element.
    ImageFile(PathBuf),
    /// Encoded thumbnail (video frame) kept in memory.
    Image(Arc<Image>),
    Unavailable,
}

pub fn build_preview(path: &Path, probe: &MediaProbe) -> Option<Preview> {
    if probe
        .streams
        .iter()
        .any(|s| s.stream_type == StreamKind::Image)
    {
        return Some(Preview::ImageFile(path.to_path_buf()));
    }

    if probe
        .streams
        .iter()
        .any(|s| s.stream_type == StreamKind::Video)
    {
        return Some(match video_thumbnail_png(path) {
            Ok(png) => Preview::Image(Arc::new(Image::from_bytes(ImageFormat::Png, png))),
            Err(_) => Preview::Unavailable,
        });
    }

    None
}

fn video_thumbnail_png(path: &Path) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        // The shell thumbnails every codec Windows knows about, not just H.264.
        if let Ok(png) = windows_thumbnail::thumbnail_png(path) {
            return Ok(png);
        }
    }
    h264_mp4_thumbnail_png(path)
}

/// Decodes the first frame of an H.264 track in an MP4/MOV container, in pure Rust.
fn h264_mp4_thumbnail_png(path: &Path) -> Result<Vec<u8>, String> {
    use mp4::Mp4Reader;
    use rust_h264::decoder::OrderedDecoder;
    use rust_h264::nal::parse_avcc;
    use std::fs::File;
    use std::io::BufReader;

    let file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut mp4 =
        Mp4Reader::read_header(BufReader::new(file), size).map_err(|e| e.to_string())?;

    let (track_id, avcc) = {
        let mut found = None;
        for (id, track) in mp4.tracks() {
            if let Some(avc1) = &track.trak.mdia.minf.stbl.stsd.avc1 {
                found = Some((*id, avc1.avcc.clone()));
                break;
            }
        }
        found.ok_or_else(|| "no H.264 video track".to_string())?
    };

    let length_size = (avcc.length_size_minus_one & 3) as usize + 1;
    let mut decoder = OrderedDecoder::new();

    // SPS/PPS live in the avcC box, not in the samples.
    let mut header = Vec::new();
    for sps in &avcc.sequence_parameter_sets {
        push_nal(&mut header, &sps.bytes, length_size);
    }
    for pps in &avcc.picture_parameter_sets {
        push_nal(&mut header, &pps.bytes, length_size);
    }
    for nal in parse_avcc(&header, length_size) {
        let _ = decoder.decode_nal(&nal);
    }

    // Decode order puts the first key frame first; 60 samples is plenty for a preview
    // and keeps pathological files cheap.
    let count = mp4.sample_count(track_id).map_err(|e| e.to_string())?;
    for i in 1..=count.min(60) {
        let sample = match mp4.read_sample(track_id, i) {
            Ok(Some(sample)) => sample,
            _ => continue,
        };
        for nal in parse_avcc(&sample.bytes, length_size) {
            if let Ok(frames) = decoder.decode_nal(&nal) {
                if let Some(frame) = frames.into_iter().next() {
                    return frame_png(frame);
                }
            }
        }
    }
    if let Some(frame) = decoder.flush().into_iter().next() {
        return frame_png(frame);
    }
    Err("could not decode a video frame".to_string())
}

fn push_nal(buf: &mut Vec<u8>, nal: &[u8], length_size: usize) {
    let len = nal.len();
    for shift in (0..length_size).rev() {
        buf.push((len >> (8 * shift)) as u8);
    }
    buf.extend_from_slice(nal);
}

fn frame_png(frame: rust_h264::decoder::Frame) -> Result<Vec<u8>, String> {
    let (rgba, w, h) = frame_rgba(&frame);
    encode_png(&rgba, w, h)
}

fn frame_rgba(frame: &rust_h264::decoder::Frame) -> (Vec<u8>, u32, u32) {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (cw, ch) = (frame.chroma_width() as usize, frame.chroma_height() as usize);
    let max = if frame.bit_depth > 8 { 1023.0 } else { 255.0 };
    let mut rgba = vec![0u8; w * h * 4];

    for y in 0..h {
        let cy = (y * ch / h).min(ch.saturating_sub(1));
        for x in 0..w {
            let cx = (x * cw / w).min(cw.saturating_sub(1));
            let yy = frame.sample(&frame.y, y * w + x) as f32 / max * 255.0;
            let u = (frame.sample(&frame.u, cy * cw + cx) as f32 / max - 0.5) * 255.0;
            let v = (frame.sample(&frame.v, cy * cw + cx) as f32 / max - 0.5) * 255.0;

            // H.264 is usually limited (TV) range: expand to full range, then BT.601.
            let yl = ((yy - 16.0) * 255.0 / 219.0).clamp(0.0, 255.0);
            let u = u * 255.0 / 224.0;
            let v = v * 255.0 / 224.0;

            let i = (y * w + x) * 4;
            rgba[i] = (yl + 1.402 * v).clamp(0.0, 255.0) as u8;
            rgba[i + 1] = (yl - 0.344136 * u - 0.714136 * v).clamp(0.0, 255.0) as u8;
            rgba[i + 2] = (yl + 1.772 * u).clamp(0.0, 255.0) as u8;
            rgba[i + 3] = 255;
        }
    }
    (rgba, w as u32, h as u32)
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "invalid image buffer".to_string())?;
    let mut out = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::frame_rgba;
    use rust_h264::decoder::{ChromaFormat, Frame};

    fn gray_frame(luma: u8) -> Frame {
        Frame {
            width: 2,
            height: 2,
            y: vec![luma; 4],
            u: vec![128],
            v: vec![128],
            pic_order_cnt: 0,
            chroma_format: ChromaFormat::Yuv420,
            bit_depth: 8,
        }
    }

    #[test]
    fn limited_range_gray_to_rgba() {
        let (white, w, h) = frame_rgba(&gray_frame(235));
        assert_eq!((w, h), (2, 2));
        assert!(white.chunks_exact(4).all(|p| p[0] > 250 && p[1] > 250 && p[2] > 250));

        let (black, _, _) = frame_rgba(&gray_frame(16));
        assert!(black.chunks_exact(4).all(|p| p[0] < 5 && p[1] < 5 && p[2] < 5));
    }
}

#[cfg(windows)]
mod windows_thumbnail {
    use super::encode_png;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::path::Path;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HGDIOBJ, HBITMAP, ReleaseDC,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
        SIIGBF_THUMBNAILONLY,
    };

    struct BitmapGuard(HBITMAP);

    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }

    pub fn thumbnail_png(path: &Path) -> Result<Vec<u8>, String> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = hr.ok().is_ok();
            let result = extract(path);
            if should_uninit {
                CoUninitialize();
            }
            result
        }
    }

    unsafe fn extract(path: &Path) -> Result<Vec<u8>, String> {
        let hpath = HSTRING::from(path.as_os_str());
        let factory: IShellItemImageFactory = unsafe {
            SHCreateItemFromParsingName(&hpath, None).map_err(|e| format!("shell item: {e}"))?
        };
        let hbm = unsafe {
            factory
                .GetImage(
                    SIZE { cx: 800, cy: 450 },
                    SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
                )
                .map_err(|e| format!("thumbnail: {e}"))?
        };
        let guard = BitmapGuard(hbm);

        let mut bmp = BITMAP::default();
        let got = unsafe {
            GetObjectW(
                HGDIOBJ(guard.0.0),
                size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut _ as *mut c_void),
            )
        };
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return Err("invalid thumbnail bitmap".to_string());
        }

        let width = bmp.bmWidth as usize;
        let height = bmp.bmHeight as usize;
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bmp.bmWidth,
            biHeight: -bmp.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        let mut pixels = vec![0u8; width * height * 4];
        let hdc = unsafe { GetDC(None) };
        if hdc.is_invalid() {
            return Err("could not acquire device context".to_string());
        }
        let lines = unsafe {
            GetDIBits(
                hdc,
                guard.0,
                0,
                height as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            ReleaseDC(None, hdc);
        }
        if lines == 0 {
            return Err("could not read thumbnail pixels".to_string());
        }

        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        encode_png(&pixels, width as u32, height as u32)
    }
}
