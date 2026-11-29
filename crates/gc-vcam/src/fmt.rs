//! Kimeneti formátumok (NV12, YUY2, I420, RGB24) és DirectShow médiatípusok
use std::mem::size_of;
use windows::core::GUID;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sub {
    Nv12,
    Yuy2,
    I420,
    Rgb24,
}

pub const DEFAULT_INTERVAL: i64 = 333_333; // 30 fps
pub const MIN_INTERVAL: i64 = 166_666; // 60 fps
pub const MAX_INTERVAL: i64 = 10_000_000; // 1 fps

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fmt {
    pub sub: Sub,
    pub w: u32,
    pub h: u32,
    pub interval: i64,
    /// RGB24: alulról felfelé tárolt sorok (pozitív biHeight)
    pub bottom_up: bool,
}

const RES: [(u32, u32); 6] = [(1920, 1080), (1280, 720), (960, 540), (848, 480), (640, 360), (640, 480)];
const SUBS: [Sub; 4] = [Sub::Nv12, Sub::Yuy2, Sub::I420, Sub::Rgb24];

/// a felkínált formátumok listája (az első az alapértelmezett)
pub fn all() -> Vec<Fmt> {
    let mut v = Vec::new();
    for s in SUBS {
        for (w, h) in RES {
            v.push(Fmt { sub: s, w, h, interval: DEFAULT_INTERVAL, bottom_up: true });
        }
    }
    v
}

impl Sub {
    pub fn guid(self) -> GUID {
        match self {
            Sub::Nv12 => MEDIASUBTYPE_NV12,
            Sub::Yuy2 => MEDIASUBTYPE_YUY2,
            Sub::I420 => MEDIASUBTYPE_I420,
            Sub::Rgb24 => MEDIASUBTYPE_RGB24,
        }
    }
    fn bits(self) -> u16 {
        match self {
            Sub::Nv12 | Sub::I420 => 12,
            Sub::Yuy2 => 16,
            Sub::Rgb24 => 24,
        }
    }
    fn fourcc(self) -> u32 {
        match self {
            Sub::Nv12 => u32::from_le_bytes(*b"NV12"),
            Sub::Yuy2 => u32::from_le_bytes(*b"YUY2"),
            Sub::I420 => u32::from_le_bytes(*b"I420"),
            Sub::Rgb24 => 0, // BI_RGB
        }
    }
    fn from_guid(g: &GUID) -> Option<Sub> {
        if *g == MEDIASUBTYPE_NV12 {
            Some(Sub::Nv12)
        } else if *g == MEDIASUBTYPE_YUY2 {
            Some(Sub::Yuy2)
        } else if *g == MEDIASUBTYPE_I420 || *g == MEDIASUBTYPE_IYUV {
            Some(Sub::I420)
        } else if *g == MEDIASUBTYPE_RGB24 {
            Some(Sub::Rgb24)
        } else {
            None
        }
    }
}

impl Fmt {
    pub fn rgb_stride(&self) -> usize {
        ((self.w as usize * 3) + 3) & !3
    }
    pub fn size(&self) -> usize {
        let (w, h) = (self.w as usize, self.h as usize);
        match self.sub {
            Sub::Nv12 | Sub::I420 => w * h * 3 / 2,
            Sub::Yuy2 => w * h * 2,
            Sub::Rgb24 => self.rgb_stride() * h,
        }
    }
    pub fn fps(&self) -> f64 {
        10_000_000.0 / self.interval as f64
    }

    fn vih(&self) -> VIDEOINFOHEADER {
        VIDEOINFOHEADER {
            rcSource: RECT::default(),
            rcTarget: RECT::default(),
            dwBitRate: (self.size() as f64 * 8.0 * self.fps()) as u32,
            dwBitErrorRate: 0,
            AvgTimePerFrame: self.interval,
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.w as i32,
                biHeight: if self.sub == Sub::Rgb24 && !self.bottom_up { -(self.h as i32) } else { self.h as i32 },
                biPlanes: 1,
                biBitCount: self.sub.bits(),
                biCompression: self.sub.fourcc(),
                biSizeImage: self.size() as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
        }
    }

    /// kitölt egy hívó által foglalt AM_MEDIA_TYPE-ot (a formátumblokkot CoTaskMemAlloc-kal foglaljuk)
    pub unsafe fn fill(&self, mt: *mut AM_MEDIA_TYPE) {
        let fb = CoTaskMemAlloc(size_of::<VIDEOINFOHEADER>()) as *mut VIDEOINFOHEADER;
        if !fb.is_null() {
            fb.write(self.vih());
        }
        std::ptr::write(
            mt,
            AM_MEDIA_TYPE {
                majortype: MEDIATYPE_Video,
                subtype: self.sub.guid(),
                bFixedSizeSamples: true.into(),
                bTemporalCompression: false.into(),
                lSampleSize: self.size() as u32,
                formattype: FORMAT_VideoInfo,
                pUnk: std::mem::ManuallyDrop::new(None),
                cbFormat: if fb.is_null() { 0 } else { size_of::<VIDEOINFOHEADER>() as u32 },
                pbFormat: fb as *mut u8,
            },
        );
    }

    /// új, CoTaskMemAlloc-kal foglalt AM_MEDIA_TYPE (a hívó DeleteMediaType-pal szabadítja fel)
    pub unsafe fn alloc_mt(&self) -> *mut AM_MEDIA_TYPE {
        let mt = CoTaskMemAlloc(size_of::<AM_MEDIA_TYPE>()) as *mut AM_MEDIA_TYPE;
        if !mt.is_null() {
            self.fill(mt);
        }
        mt
    }

    pub unsafe fn from_mt(mt: *const AM_MEDIA_TYPE) -> Option<Fmt> {
        if mt.is_null() {
            return None;
        }
        let mt = &*mt;
        if mt.majortype != MEDIATYPE_Video || mt.formattype != FORMAT_VideoInfo || mt.pbFormat.is_null() || (mt.cbFormat as usize) < size_of::<VIDEOINFOHEADER>() {
            return None;
        }
        let sub = Sub::from_guid(&mt.subtype)?;
        let vih = &*(mt.pbFormat as *const VIDEOINFOHEADER);
        let w = vih.bmiHeader.biWidth;
        let h = vih.bmiHeader.biHeight;
        let (w, ah) = (w as i64, (h as i64).abs());
        if w < 160 || ah < 90 || w > 1920 || ah > 1080 || w % 2 != 0 || ah % 2 != 0 {
            return None;
        }
        let mut interval = vih.AvgTimePerFrame;
        if interval <= 0 {
            interval = DEFAULT_INTERVAL;
        }
        let interval = interval.clamp(MIN_INTERVAL, MAX_INTERVAL);
        Some(Fmt { sub, w: w as u32, h: ah as u32, interval, bottom_up: sub == Sub::Rgb24 && h > 0 })
    }

    pub fn caps(&self) -> VIDEO_STREAM_CONFIG_CAPS_ {
        let sz = windows::Win32::Foundation::SIZE { cx: self.w as i32, cy: self.h as i32 };
        VIDEO_STREAM_CONFIG_CAPS_ {
            guid: FORMAT_VideoInfo,
            VideoStandard: 0,
            InputSize: sz,
            MinCroppingSize: sz,
            MaxCroppingSize: sz,
            CropGranularityX: 1,
            CropGranularityY: 1,
            CropAlignX: 1,
            CropAlignY: 1,
            MinOutputSize: sz,
            MaxOutputSize: sz,
            OutputGranularityX: 1,
            OutputGranularityY: 1,
            StretchTapsX: 0,
            StretchTapsY: 0,
            ShrinkTapsX: 0,
            ShrinkTapsY: 0,
            MinFrameInterval: MIN_INTERVAL,
            MaxFrameInterval: MAX_INTERVAL,
            MinBitsPerSecond: (self.size() * 8) as i32,
            MaxBitsPerSecond: (self.size() as f64 * 8.0 * 60.0).min(i32::MAX as f64) as i32,
        }
    }
}

pub use windows::Win32::Media::DirectShow::VIDEO_STREAM_CONFIG_CAPS as VIDEO_STREAM_CONFIG_CAPS_;

/// egy hívó által birtokolt AM_MEDIA_TYPE tartalmának felszabadítása
pub unsafe fn free_mt_content(mt: *mut AM_MEDIA_TYPE) {
    if mt.is_null() {
        return;
    }
    let m = &mut *mt;
    if !m.pbFormat.is_null() {
        CoTaskMemFree(Some(m.pbFormat as *const _));
        m.pbFormat = std::ptr::null_mut();
        m.cbFormat = 0;
    }
    std::mem::ManuallyDrop::drop(&mut m.pUnk);
    m.pUnk = std::mem::ManuallyDrop::new(None);
}
pub unsafe fn delete_mt(mt: *mut AM_MEDIA_TYPE) {
    if mt.is_null() {
        return;
    }
    free_mt_content(mt);
    CoTaskMemFree(Some(mt as *const _));
}
