//! A várakozó kép (amikor nincs élő kép a telefonról): üveges háttér, kamera ikon és felirat.
//! Egyszer rajzoljuk meg 1920×1080-ban (GDI szöveg), utána csak méretezzük.
use crate::conv;
use std::sync::OnceLock;

pub const W: usize = 1920;
pub const H: usize = 1080;

#[derive(Clone, Copy)]
pub enum Kind {
    NoApp,
    Waiting,
    Paused,
}

static IMGS: [OnceLock<Vec<u8>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

pub fn get(k: Kind) -> &'static [u8] {
    let i = k as usize;
    IMGS[i].get_or_init(|| render(k))
}

fn blend(p: &mut [u8], c: [f32; 3], a: f32) {
    for i in 0..3 {
        p[i] = (p[i] as f32 + (c[i] - p[i] as f32) * a).clamp(0.0, 255.0) as u8;
    }
}

/// lekerekített téglalap előjeles távolsága
fn sd_round(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn render(k: Kind) -> Vec<u8> {
    let mut px = conv::background(W, H);
    let (cx, cy) = (W as f32 / 2.0, H as f32 / 2.0 - 20.0);
    // üvegkártya
    let (chw, chh, cr) = (520.0, 270.0, 44.0);
    // ikon geometria (kamera test + lencse + kis "dudor")
    let (icx, icy) = (cx, cy - 92.0);
    for y in (cy - chh - 4.0) as usize..(cy + chh + 4.0) as usize {
        for x in (cx - chw - 4.0) as usize..(cx + chw + 4.0) as usize {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let p = &mut px[(y * W + x) * 4..][..4];
            let d = sd_round(fx, fy, cx, cy, chw, chh, cr);
            if d < 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                // enyhe felső fény
                let t = ((fy - (cy - chh)) / (2.0 * chh)).clamp(0.0, 1.0);
                blend(p, [255.0, 255.0, 255.0], (0.085 - 0.04 * t) * cov);
                // keret
                let edge = (1.6 - d.abs()).clamp(0.0, 1.0);
                if d > -2.0 {
                    blend(p, [255.0, 255.0, 255.0], 0.22 * edge);
                }
            }
            // kamera ikon (körvonal, 7 px vonal)
            let body = sd_round(fx, fy, icx, icy + 6.0, 86.0, 58.0, 18.0).abs() - 3.5;
            let lens = (((fx - icx).powi(2) + (fy - icy - 6.0).powi(2)).sqrt() - 30.0).abs() - 3.5;
            let bump = sd_round(fx, fy, icx - 30.0, icy - 58.0, 26.0, 9.0, 6.0) - 0.0;
            let dot = ((fx - icx - 58.0).powi(2) + (fy - icy - 24.0).powi(2)).sqrt() - 6.0;
            let ds = body.min(lens).min(bump).min(dot);
            let a = (0.5 - ds).clamp(0.0, 1.0);
            if a > 0.0 {
                // lila → türkiz átmenet az ikonon
                let t = ((fx - (icx - 90.0)) / 180.0).clamp(0.0, 1.0);
                // BGRA sorrend: lila (167,139,250) → türkiz (103,232,249)
                blend(p, [250.0 + (249.0 - 250.0) * t, 139.0 + (232.0 - 139.0) * t, 167.0 + (103.0 - 167.0) * t], a);
            }
        }
    }
    let (title, sub) = match k {
        Kind::NoApp => ("GlassCam", "Indítsd el a GlassCam alkalmazást a számítógépen"),
        Kind::Waiting => ("GlassCam", "Olvasd be a QR-kódot a telefonoddal"),
        Kind::Paused => ("GlassCam", "A telefon kamerája szünetel"),
    };
    #[cfg(windows)]
    unsafe {
        draw_text(&mut px, title, sub, cy as i32);
    }
    let _ = (title, sub);
    conv::bgra_to_nv12(&px, W, H)
}

#[cfg(windows)]
unsafe fn draw_text(px: &mut [u8], title: &str, sub: &str, cy: i32) {
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = W as i32;
    bmi.bmiHeader.biHeight = -(H as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(dc);
        return;
    };
    let dib = std::slice::from_raw_parts_mut(bits as *mut u8, W * H * 4);
    dib.copy_from_slice(px);
    let old = SelectObject(dc, bmp.into());
    SetBkMode(dc, TRANSPARENT);
    let font = |h: i32, wt: i32| CreateFontW(h, 0, 0, 0, wt, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
    let f1 = font(-84, 700);
    let f2 = font(-36, 400);
    let mut t: Vec<u16> = title.encode_utf16().collect();
    let mut s: Vec<u16> = sub.encode_utf16().collect();
    let o1 = SelectObject(dc, f1.into());
    SetTextColor(dc, COLORREF(0x00FFFFFF));
    let mut r = RECT { left: 0, top: cy + 10, right: W as i32, bottom: cy + 120 };
    DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(dc, f2.into());
    SetTextColor(dc, COLORREF(0x00E6D2C8));
    let mut r = RECT { left: 0, top: cy + 130, right: W as i32, bottom: cy + 190 };
    DrawTextW(dc, &mut s, &mut r, DT_CENTER | DT_SINGLELINE | DT_NOPREFIX);
    let _ = GdiFlush();
    px.copy_from_slice(dib);
    SelectObject(dc, o1);
    SelectObject(dc, old);
    let _ = DeleteObject(f1.into());
    let _ = DeleteObject(f2.into());
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(dc);
}
