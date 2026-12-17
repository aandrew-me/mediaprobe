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
        if let Ok(png) = windows_thumbnail::thumbnail_png(path) {
            return Ok(png);
        }
    }
    ffmpeg_thumbnail_png(path)
}

fn ffmpeg_thumbnail_png(path: &Path) -> Result<Vec<u8>, String> {
    use std::process::Command;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-ss", "0", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let output = cmd.output().map_err(|e| format!("ffmpeg error: {e}"))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(format!(
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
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

