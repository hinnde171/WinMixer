use std::collections::HashMap;
use std::path::Path;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICBitmapSource,
    IWICImagingFactory, WICBitmapCacheOnDemand, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICBitmapUseAlpha,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

#[derive(Clone)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub pbgra: Vec<u8>,
}

pub struct IconCache {
    wic: Option<IWICImagingFactory>,
    cache: HashMap<String, Option<IconImage>>,
}

impl IconCache {
    pub fn new() -> Self {
        let wic = unsafe {
            CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
        };
        Self {
            wic,
            cache: HashMap::new(),
        }
    }

    pub fn get_or_resolve(
        &mut self,
        cache_key: &str,
        pid: u32,
        exe_path: Option<&str>,
        icon_path: Option<&str>,
        is_system_sounds: bool,
    ) -> Option<&IconImage> {
        if is_system_sounds || pid == 0 {
            return None;
        }
        if !self.cache.contains_key(cache_key) {
            let resolved = self
                .wic
                .as_ref()
                .and_then(|wic| extract_best_icon(wic, pid, exe_path, icon_path));
            self.cache.insert(cache_key.to_string(), resolved);
        }
        self.cache.get(cache_key).and_then(|v| v.as_ref())
    }
}

pub fn query_process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn query_app_user_model_id(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len: u32 = 0;
        let rc = GetApplicationUserModelId(handle, &mut len, windows::core::PWSTR::null());
        if len == 0 || rc.0 == 15703 /* APPMODEL_ERROR_NO_APPLICATION */ {
            let _ = CloseHandle(handle);
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let rc = GetApplicationUserModelId(handle, &mut len, windows::core::PWSTR(buf.as_mut_ptr()));
        let _ = CloseHandle(handle);
        if rc.0 == 0 && len > 1 {
            Some(String::from_utf16_lossy(&buf[..(len as usize - 1)]))
        } else {
            None
        }
    }
}

fn extract_best_icon(
    wic: &IWICImagingFactory,
    pid: u32,
    exe_path: Option<&str>,
    icon_path: Option<&str>,
) -> Option<IconImage> {
    const TARGET: u32 = 40;

    // 1. Session IconPath ("path,-resId")
    if let Some(ip) = icon_path {
        if !ip.trim().is_empty() && !ip.to_ascii_lowercase().contains("audiosrv.dll") {
            if let Some(img) = try_extract_from_icon_path(wic, ip, TARGET) {
                return Some(img);
            }
        }
    }

    // 2. Packaged / UWP app via shell:AppsFolder\<AUMID>
    if let Some(aumid) = query_app_user_model_id(pid) {
        if let Some(img) = try_extract_uwp_icon(wic, &aumid, TARGET) {
            return Some(img);
        }
    }

    // 3. Executable icon
    let fallback_exe;
    let exe = match exe_path {
        Some(p) if !p.is_empty() => p,
        _ => {
            fallback_exe = query_process_exe_path(pid)?;
            &fallback_exe
        }
    };
    if Path::new(exe).exists() {
        return try_extract_shell_icon(wic, exe, TARGET);
    }

    None
}

fn try_extract_from_icon_path(
    wic: &IWICImagingFactory,
    icon_path: &str,
    target: u32,
) -> Option<IconImage> {
    let mut cleaned = icon_path.trim().trim_matches('"').to_string();
    if let Some(stripped) = cleaned.strip_prefix('@') {
        cleaned = stripped.to_string();
    }
    let mut index: i32 = 0;
    if let Some(comma) = cleaned.rfind(',') {
        if let Ok(parsed) = cleaned[comma + 1..].trim().parse::<i32>() {
            index = parsed;
            cleaned = cleaned[..comma].trim().trim_matches('"').to_string();
        }
    }
    let expanded = expand_env_vars(&cleaned);
    if !Path::new(&expanded).exists() {
        return None;
    }

    unsafe {
        let wide: Vec<u16> = expanded.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hicon_large = HICON::default();
        let count = ExtractIconExW(PCWSTR(wide.as_ptr()), index, Some(&mut hicon_large), None, 1);
        if count > 0 && !hicon_large.is_invalid() {
            let result = hicon_to_pbgra(wic, hicon_large, target);
            let _ = DestroyIcon(hicon_large);
            return result;
        }
    }
    None
}

fn try_extract_shell_icon(wic: &IWICImagingFactory, exe_path: &str, target: u32) -> Option<IconImage> {
    unsafe {
        let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut info = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !info.hIcon.is_invalid() {
            let result = hicon_to_pbgra(wic, info.hIcon, target);
            let _ = DestroyIcon(info.hIcon);
            return result;
        }
    }
    None
}

fn try_extract_uwp_icon(wic: &IWICImagingFactory, aumid: &str, target: u32) -> Option<IconImage> {
    unsafe {
        let parsing = format!("shell:AppsFolder\\{aumid}");
        let wide: Vec<u16> = parsing.encode_utf16().chain(std::iter::once(0)).collect();
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(
                SIZE {
                    cx: target as i32,
                    cy: target as i32,
                },
                SIIGBF_ICONONLY,
            )
            .ok()?;
        if hbmp.is_invalid() {
            return None;
        }
        let result = hbitmap_to_pbgra(wic, hbmp, target);
        let _ = DeleteObject(hbmp);
        result
    }
}

unsafe fn hicon_to_pbgra(wic: &IWICImagingFactory, hicon: HICON, target: u32) -> Option<IconImage> {
    let bmp = wic.CreateBitmapFromHICON(hicon).ok()?;
    let src: IWICBitmapSource = bmp.cast().ok()?;
    scale_and_convert(wic, &src, target)
}

unsafe fn hbitmap_to_pbgra(
    wic: &IWICImagingFactory,
    hbmp: HBITMAP,
    target: u32,
) -> Option<IconImage> {
    let bmp = wic
        .CreateBitmapFromHBITMAP(hbmp, None, WICBitmapUseAlpha)
        .ok()?;
    let src: IWICBitmapSource = bmp.cast().ok()?;
    scale_and_convert(wic, &src, target)
}

unsafe fn scale_and_convert(
    wic: &IWICImagingFactory,
    source: &IWICBitmapSource,
    target: u32,
) -> Option<IconImage> {
    let scaler = wic.CreateBitmapScaler().ok()?;
    scaler
        .Initialize(source, target, target, WICBitmapInterpolationModeFant)
        .ok()?;
    let converter = wic.CreateFormatConverter().ok()?;
    let scaler_src: IWICBitmapSource = scaler.cast().ok()?;
    converter
        .Initialize(
            &scaler_src,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

    let stride = target * 4;
    let mut pixels = vec![0u8; (stride * target) as usize];
    converter
        .CopyPixels(std::ptr::null(), stride, &mut pixels)
        .ok()?;

    Some(IconImage {
        width: target,
        height: target,
        pbgra: pixels,
    })
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut var = String::new();
            let mut closed = false;
            for next in chars.by_ref() {
                if next == '%' {
                    closed = true;
                    break;
                }
                var.push(next);
            }
            if closed && !var.is_empty() {
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                } else {
                    out.push('%');
                    out.push_str(&var);
                    out.push('%');
                }
            } else {
                out.push('%');
                out.push_str(&var);
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn render_tray_speaker_icon(volume: f32, muted: bool, taskbar_dark: bool, size: u32) -> Option<HICON> {
    let size = size.clamp(16, 48);
    let glyph = if muted || volume <= 0.005 {
        "\u{E74F}"
    } else if volume < 0.34 {
        "\u{E993}"
    } else if volume < 0.67 {
        "\u{E994}"
    } else {
        "\u{E995}"
    };

    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wic_bmp: IWICBitmap = wic
            .CreateBitmap(size, size, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)
            .ok()?;

        let d2d: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&wic_bmp, &rt_props).ok()?;

        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let fmt = dwrite
            .CreateTextFormat(
                w!("Segoe Fluent Icons"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size as f32 * 0.78,
                w!(""),
            )
            .or_else(|_| {
                dwrite.CreateTextFormat(
                    w!("Segoe MDL2 Assets"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size as f32 * 0.78,
                    w!(""),
                )
            })
            .ok()?;
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

        let color = if taskbar_dark {
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            }
        } else {
            D2D1_COLOR_F {
                r: 0.1,
                g: 0.1,
                b: 0.1,
                a: 1.0,
            }
        };
        let brush = rt.CreateSolidColorBrush(&color, None).ok()?;
        let rect = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size as f32,
            bottom: size as f32,
        };
        let wide: Vec<u16> = glyph.encode_utf16().collect();

        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));
        rt.DrawText(
            &wide,
            &fmt,
            &rect,
            &brush,
            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
        rt.EndDraw(None, None).ok()?;

        let stride = size * 4;
        let mut pixels = vec![0u8; (stride * size) as usize];
        wic_bmp
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;

        // GDI 32bpp DIB expects top-down with negative height or flipped rows.
        let mut flipped = vec![0u8; pixels.len()];
        for y in 0..size as usize {
            let src_start = y * stride as usize;
            let dst_start = (size as usize - 1 - y) * stride as usize;
            flipped[dst_start..dst_start + stride as usize]
                .copy_from_slice(&pixels[src_start..src_start + stride as usize]);
        }

        let mask_bytes = vec![0u8; ((size + 7) / 8 * size) as usize];
        let h_color = CreateBitmap(
            size as i32,
            size as i32,
            1,
            32,
            Some(flipped.as_ptr() as *const _),
        );
        let h_mask = CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const _),
        );
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: h_mask,
            hbmColor: h_color,
        };
        let hicon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(h_color);
        let _ = DeleteObject(h_mask);
        hicon
    }
}
