//! Dynamic DPI- and taskbar-theme-aware battery percentage tray icon renderer.

use std::{mem::size_of, ptr};

use windows_sys::{
    Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
            CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET,
            DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_SINGLELINE, DT_VCENTER,
            DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_BOLD, FW_SEMIBOLD,
            MONITOR_DEFAULTTONEAREST, MonitorFromRect, OUT_TT_PRECIS, SelectObject, SetBkColor,
            SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForSystem, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                CreateIconIndirect, HICON, ICONINFO, IDI_APPLICATION, LoadIconW, SM_CXSMICON,
            },
        },
    },
    core::w,
};

use crate::protocol::Battery;

pub(crate) fn taskbar_uses_light_theme() -> bool {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            ptr::from_mut(&mut value).cast(),
            &mut size,
        )
    };
    status == 0 && value != 0
}

pub(crate) fn tray_icon_size(icon_rect: Option<RECT>) -> i32 {
    unsafe {
        let mut dpi = GetDpiForSystem().max(96);
        if let Some(rect) = icon_rect {
            let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0
                && dpi_x >= 96
            {
                dpi = dpi_x;
            }
        }
        GetSystemMetricsForDpi(SM_CXSMICON, dpi).clamp(16, 64)
    }
}

pub(crate) fn render_icon(
    size: i32,
    connected: bool,
    battery: Option<Battery>,
    light_taskbar: bool,
) -> (HICON, bool) {
    let pixels = render_pixels(size, connected, battery, light_taskbar);
    let icon = create_hicon(size, &pixels);
    if !icon.is_null() {
        (icon, true)
    } else {
        (
            unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) },
            false,
        )
    }
}

fn premultiply(a: u8, r: u8, g: u8, b: u8) -> u32 {
    let alpha = u32::from(a);
    let r = (u32::from(r) * alpha + 127) / 255;
    let g = (u32::from(g) * alpha + 127) / 255;
    let b = (u32::from(b) * alpha + 127) / 255;
    (alpha << 24) | (r << 16) | (g << 8) | b
}

fn blend_over(dst: u32, src_a: u8, r: u8, g: u8, b: u8) -> u32 {
    if src_a == 0 {
        return dst;
    }
    if src_a == 255 {
        return premultiply(255, r, g, b);
    }
    let sa = u32::from(src_a);
    let inv = 255 - sa;
    let da = (dst >> 24) & 0xff;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;

    let sr = (u32::from(r) * sa + 127) / 255;
    let sg = (u32::from(g) * sa + 127) / 255;
    let sb = (u32::from(b) * sa + 127) / 255;

    let oa = sa + (da * inv + 127) / 255;
    let or = sr + (dr * inv + 127) / 255;
    let og = sg + (dg * inv + 127) / 255;
    let ob = sb + (db * inv + 127) / 255;
    (oa.min(255) << 24) | (or.min(255) << 16) | (og.min(255) << 8) | ob.min(255)
}

fn draw_rounded_rect(
    pixels: &mut [u32],
    size: i32,
    bounds: [f32; 4],
    radius: f32,
    color: (u8, u8, u8, u8),
) {
    let [x0, y0, x1, y1] = bounds;
    let min_x = (x0.floor() as i32).max(0);
    let max_x = (x1.ceil() as i32).min(size);
    let min_y = (y0.floor() as i32).max(0);
    let max_y = (y1.ceil() as i32).min(size);
    let (a, r, g, b) = color;
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = ((x1 - x0) * 0.5 - radius).max(0.0);
    let hy = ((y1 - y0) * 0.5 - radius).max(0.0);

    for py in min_y..max_y {
        for px in min_x..max_x {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = px as f32 + (sx as f32 + 0.5) * 0.25;
                    let fy = py as f32 + (sy as f32 + 0.5) * 0.25;
                    let dx = (fx - cx).abs() - hx;
                    let dy = (fy - cy).abs() - hy;
                    let dist = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - radius;
                    if dist <= 0.0 {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let cov = ((u32::from(a) * hits + 8) / 16) as u8;
                let idx = (py * size + px) as usize;
                pixels[idx] = blend_over(pixels[idx], cov, r, g, b);
            }
        }
    }
}

fn rasterize_text_mask(size: i32, text: &str, font_height: i32, bold: bool) -> Vec<u8> {
    let scale = 2;
    let w = size * scale;
    let h = size * scale;
    let mut mask = vec![0u8; (size * size) as usize];

    unsafe {
        let dc = CreateCompatibleDC(ptr::null_mut());
        if dc.is_null() {
            return mask;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(dc);
            return mask;
        }
        let old_bmp = SelectObject(dc, bitmap);
        ptr::write_bytes(bits.cast::<u8>(), 0, (w * h * 4) as usize);

        let font = CreateFontW(
            -(font_height * scale),
            0,
            0,
            0,
            if bold { FW_BOLD } else { FW_SEMIBOLD } as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_TT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_SWISS) as u32,
            w!("Segoe UI"),
        );
        let old_font = if !font.is_null() {
            SelectObject(dc, font)
        } else {
            ptr::null_mut()
        };

        SetBkMode(dc, TRANSPARENT as i32);
        SetBkColor(dc, 0x00000000);
        SetTextColor(dc, 0x00ffffff);

        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut rect = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        DrawTextW(
            dc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP,
        );

        let src = std::slice::from_raw_parts(bits.cast::<u32>(), (w * h) as usize);
        for y in 0..size {
            for x in 0..size {
                let mut sum = 0u32;
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = src[((y * scale + dy) * w + (x * scale + dx)) as usize];
                        // GDI writes RGB white on black; use green channel as coverage.
                        sum += (px >> 8) & 0xff;
                    }
                }
                mask[(y * size + x) as usize] = (sum / (scale * scale) as u32) as u8;
            }
        }

        if !old_font.is_null() {
            SelectObject(dc, old_font);
        }
        if !font.is_null() {
            DeleteObject(font);
        }
        SelectObject(dc, old_bmp);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
    mask
}

pub(crate) fn render_pixels(
    size: i32,
    connected: bool,
    battery: Option<Battery>,
    light_taskbar: bool,
) -> Vec<u32> {
    let mut pixels = vec![0u32; (size * size) as usize];
    let s = size as f32;

    let charging = battery.is_some_and(|b| matches!(b.charging, 1 | 3));
    let low = battery.is_some_and(|b| !charging && b.level <= 15);

    // Draw a subtle Windows 11 pill or low-battery alert badge, or clean transparent text + progress bar.
    if low {
        draw_rounded_rect(
            &mut pixels,
            size,
            [0.5, 1.0, s - 0.5, s - 1.0],
            (s * 0.24).max(3.0),
            (245, 196, 43, 28), // Windows 11 Critical Red (#C42B1C)
        );
    } else if charging {
        let bg = if light_taskbar {
            (235, 15, 123, 15) // Windows 11 Success Green (light)
        } else {
            (235, 22, 130, 58) // Crisp legible green (dark)
        };
        draw_rounded_rect(
            &mut pixels,
            size,
            [0.5, 1.0, s - 0.5, s - 1.0],
            (s * 0.24).max(3.0),
            bg,
        );
    } else if !connected && battery.is_none() {
        // Subtle muted outline badge for disconnected state
        let stroke = if light_taskbar {
            (72, 24, 24, 28)
        } else {
            (84, 255, 255, 255)
        };
        draw_rounded_rect(
            &mut pixels,
            size,
            [0.5, 1.5, s - 0.5, s - 1.5],
            (s * 0.24).max(3.0),
            stroke,
        );
    }

    let (fg_r, fg_g, fg_b) = if low || charging {
        (255u8, 255u8, 255u8)
    } else if light_taskbar {
        (24u8, 24u8, 28u8)
    } else {
        (255u8, 255u8, 255u8)
    };

    if let Some(battery) = battery {
        let label = battery.level.to_string();
        let font_height = match label.len() {
            3 => (s * 0.62).round() as i32,
            2 => (s * 0.76).round() as i32,
            _ => (s * 0.80).round() as i32,
        };
        let mask = rasterize_text_mask(size, &label, font_height.max(10), true);
        let y_shift = if !low && !charging {
            -(s * 0.08).round() as i32
        } else {
            0
        };
        for y in 0..size {
            let dst_y = y + y_shift;
            if !(0..size).contains(&dst_y) {
                continue;
            }
            for x in 0..size {
                let cov = mask[(y * size + x) as usize];
                if cov > 0 {
                    let idx = (dst_y * size + x) as usize;
                    pixels[idx] = blend_over(pixels[idx], cov, fg_r, fg_g, fg_b);
                }
            }
        }

        // For normal connected state, draw a slim high-contrast level bar along the bottom.
        if !low && !charging {
            let bar_h = (s * 0.12).clamp(2.0, 3.5);
            let margin = (s * 0.08).max(1.0);
            let y1 = s - 0.5;
            let y0 = y1 - bar_h;
            let track_color = if light_taskbar {
                (64, 24, 24, 28)
            } else {
                (72, 255, 255, 255)
            };
            draw_rounded_rect(
                &mut pixels,
                size,
                [margin, y0, s - margin, y1],
                bar_h * 0.5,
                track_color,
            );
            let fill_w = ((s - margin * 2.0) * (f32::from(battery.level) / 100.0)).max(bar_h);
            let fill_color = if light_taskbar {
                (235, 0, 103, 192) // Windows 11 Accent Blue (light)
            } else {
                (245, 96, 205, 255) // Windows 11 Accent Light Blue (dark)
            };
            draw_rounded_rect(
                &mut pixels,
                size,
                [margin, y0, (margin + fill_w).min(s - margin), y1],
                bar_h * 0.5,
                fill_color,
            );
        }
    } else {
        // Connected without battery reading yet, or disconnected.
        let glyph = if connected { "••" } else { "—" };
        let font_height = (s * 0.72).round() as i32;
        let mask = rasterize_text_mask(size, glyph, font_height.max(10), true);
        let alpha_scale = if connected { 235u32 } else { 190u32 };
        for i in 0..pixels.len() {
            let cov = ((u32::from(mask[i]) * alpha_scale) / 255) as u8;
            if cov > 0 {
                pixels[i] = blend_over(pixels[i], cov, fg_r, fg_g, fg_b);
            }
        }
    }

    pixels
}

fn create_hicon(size: i32, pixels: &[u32]) -> HICON {
    unsafe {
        let mut bits = ptr::null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(
            ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || bits.is_null() {
            return ptr::null_mut();
        }
        ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());

        let stride = ((size + 15) / 16) * 2;
        let mask_bytes = vec![0u8; (stride * size) as usize];
        let mask = CreateBitmap(size, size, 1, 1, mask_bytes.as_ptr().cast());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: bitmap,
            ..Default::default()
        });
        if !mask.is_null() {
            DeleteObject(mask);
        }
        DeleteObject(bitmap);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_visible_pixels_across_dpi_sizes_and_themes() {
        for size in [16, 20, 24, 32] {
            for light in [false, true] {
                for (connected, battery) in [
                    (false, None),
                    (true, None),
                    (
                        true,
                        Some(Battery {
                            level: 100,
                            charging: 0,
                        }),
                    ),
                    (
                        true,
                        Some(Battery {
                            level: 65,
                            charging: 1,
                        }),
                    ),
                    (
                        true,
                        Some(Battery {
                            level: 10,
                            charging: 0,
                        }),
                    ),
                ] {
                    let pixels = render_pixels(size, connected, battery, light);
                    assert_eq!(pixels.len(), (size * size) as usize);
                    assert!(
                        pixels.iter().any(|&p| (p >> 24) > 128),
                        "expected visible pixels for size={size} light={light} connected={connected} battery={battery:?}"
                    );
                }
            }
        }
    }
}
