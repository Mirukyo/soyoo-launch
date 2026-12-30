use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use std::ffi::OsStr;
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{S_FALSE, S_OK};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX,
    SHIL_EXTRALARGE, SHIL_LARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// RAII guard for apartment-threaded COM initialization on the current thread.
pub struct ComGuard(bool);

impl ComGuard {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ComGuard(hr == S_OK || hr == S_FALSE)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn icon_cache_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        // Use icons_v2 so previously cached icons with shortcut overlay arrows are replaced automatically
        let dir = dirs::data_local_dir()?.join("SoyooLaunch").join("icons_v2");
        let _ = fs::create_dir_all(&dir);
        Some(dir)
    })
    .as_ref()
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Reusable per-scan icon extractor holding one COM initialization and cached system image lists.
pub struct IconExtractor {
    _com: ComGuard,
    image_lists: Vec<IImageList>,
}

impl IconExtractor {
    pub fn new() -> Self {
        let com = ComGuard::new();
        let mut image_lists = Vec::with_capacity(2);
        unsafe {
            for shil in [SHIL_EXTRALARGE, SHIL_LARGE] {
                if let Ok(list) = SHGetImageList::<IImageList>(shil as i32) {
                    image_lists.push(list);
                }
            }
        }
        Self {
            _com: com,
            image_lists,
        }
    }

    pub fn extract_icon_data_url(&self, file_path: &str) -> Option<String> {
        if file_path.is_empty() {
            return None;
        }

        let cache_path =
            icon_cache_dir().map(|d| d.join(format!("{:016x}.png", fnv1a_hash(file_path))));
        if let Some(ref cp) = cache_path {
            if let Ok(bytes) = fs::read(cp) {
                if !bytes.is_empty() {
                    return Some(format!("data:image/png;base64,{}", BASE64.encode(&bytes)));
                }
            }
        }

        let png_bytes = unsafe { self.extract_icon_png(file_path) }?;
        if let Some(ref cp) = cache_path {
            let _ = fs::write(cp, &png_bytes);
        }
        Some(format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)))
    }

    unsafe fn extract_icon_png(&self, file_path: &str) -> Option<Vec<u8>> {
        let wide: Vec<u16> = OsStr::new(file_path).encode_wide().chain(Some(0)).collect();

        // Primary path: fetch pure base icon index from system image list (48x48 HD, ZERO shortcut arrow overlay!)
        let mut info = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );

        let mut hicon: Option<HICON> = None;
        if res != 0 {
            for image_list in &self.image_lists {
                if let Ok(icon) = image_list.GetIcon(info.iIcon, ILD_TRANSPARENT.0) {
                    if !icon.0.is_null() {
                        hicon = Some(icon);
                        break;
                    }
                }
            }
        }

        // Fallback for non-.lnk targets only if image list lookup fails
        let is_lnk = file_path.to_lowercase().ends_with(".lnk");
        if hicon.is_none() && !is_lnk {
            let mut fallback_info = SHFILEINFOW::default();
            let fres = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut fallback_info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if fres != 0 && !fallback_info.hIcon.0.is_null() {
                hicon = Some(fallback_info.hIcon);
            }
        }

        let hicon = hicon?;

        let mut icon_info = ICONINFO::default();
        if GetIconInfo(hicon, &mut icon_info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        let result = read_icon_bitmap(&icon_info);

        if !icon_info.hbmColor.0.is_null() {
            let _ = DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.0.is_null() {
            let _ = DeleteObject(icon_info.hbmMask);
        }
        let _ = DestroyIcon(hicon);

        result
    }
}

unsafe fn read_icon_bitmap(icon_info: &ICONINFO) -> Option<Vec<u8>> {
    let hbm: HBITMAP = if !icon_info.hbmColor.0.is_null() {
        icon_info.hbmColor
    } else {
        return None;
    };

    let mut bm = BITMAP::default();
    if GetObjectW(
        hbm,
        size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut BITMAP as *mut _),
    ) == 0
    {
        return None;
    }

    let width = bm.bmWidth;
    let height = bm.bmHeight;
    if width <= 0 || height <= 0 || width > 512 || height > 512 {
        return None;
    }

    let hdc = CreateCompatibleDC(None);
    if hdc.0.is_null() {
        return None;
    }

    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let lines = GetDIBits(
        hdc,
        hbm,
        0,
        height as u32,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bi,
        DIB_RGB_COLORS,
    );

    if lines == 0 {
        let _ = DeleteDC(hdc);
        return None;
    }

    let mut has_alpha = false;
    for chunk in pixels.chunks_exact(4) {
        if chunk[3] != 0 {
            has_alpha = true;
            break;
        }
    }

    let mut mask_pixels = None;
    if !has_alpha && !icon_info.hbmMask.0.is_null() {
        let mut mbi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut mp = vec![0u8; (width * height * 4) as usize];
        let ml = GetDIBits(
            hdc,
            icon_info.hbmMask,
            0,
            height as u32,
            Some(mp.as_mut_ptr() as *mut _),
            &mut mbi,
            DIB_RGB_COLORS,
        );
        if ml > 0 {
            mask_pixels = Some(mp);
        }
    }

    let _ = DeleteDC(hdc);

    // Convert BGRA -> RGBA
    for i in (0..pixels.len()).step_by(4) {
        let b = pixels[i];
        let g = pixels[i + 1];
        let r = pixels[i + 2];
        let mut a = pixels[i + 3];
        if !has_alpha {
            if let Some(ref mp) = mask_pixels {
                a = if mp[i] > 127 { 0 } else { 255 };
            } else {
                a = 255;
            }
        }
        pixels[i] = r;
        pixels[i + 1] = g;
        pixels[i + 2] = b;
        pixels[i + 3] = a;
    }

    encode_png(width as u32, height as u32, &pixels)
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}
