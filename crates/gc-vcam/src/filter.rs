//! DirectShow forrásszűrő ("GlassCam" kamera): egy kimeneti tű (Capture), push modell.
//! A képet a GlassCam app közös memóriájából vesszük; ha nincs élő kép, a várakozó képet adjuk.
use crate::conv::Scaler;
use crate::fmt::{self, Fmt};
use crate::shm::{Reader, Status};
use crate::{dec_obj, inc_obj, CLSID_GLASSCAM, NAME};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::IReferenceClock;
use windows::Win32::Media::KernelStreaming::{IKsPropertySet, IKsPropertySet_Impl};
use windows::Win32::Media::MediaFoundation::{AMPROPSETID_Pin, AM_MEDIA_TYPE, CLSID_MemoryAllocator, PIN_CATEGORY_CAPTURE};
use windows::Win32::System::Com::*;

const PIN_NAME: &str = "Capture";
const E_PROP_SET_UNSUPPORTED: HRESULT = HRESULT(0x80070492u32 as i32);
const E_PROP_ID_UNSUPPORTED: HRESULT = HRESULT(0x80070490u32 as i32);

/// COM mutatók szálak közötti átadásához (a DirectShow allokátorok/tűk szabad szálúak)
struct SendBox<T>(T);
unsafe impl<T> Send for SendBox<T> {}
unsafe impl<T> Sync for SendBox<T> {}

struct Inner {
    state: FILTER_STATE,
    start: i64,
    clock: Option<SendBox<IReferenceClock>>,
    /// a gráf (nem tartunk rá hivatkozást, ahogy a DirectShow előírja)
    graph: usize,
    name: [u16; 128],
    connected: Option<SendBox<IPin>>,
    input: Option<SendBox<IMemInputPin>>,
    alloc: Option<SendBox<IMemAllocator>>,
    mt: Option<Fmt>,
    preferred: Option<Fmt>,
    thread: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

pub struct Shared {
    m: Mutex<Inner>,
    /// a szűrő IBaseFilter mutatója (nem birtokolt; a szűrő törlésekor nullázzuk)
    filter: AtomicPtr<c_void>,
}

fn wname(s: &str) -> [u16; 128] {
    let mut a = [0u16; 128];
    for (i, c) in s.encode_utf16().take(127).enumerate() {
        a[i] = c;
    }
    a
}

fn co_wstr(s: &str) -> PWSTR {
    let v: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let p = CoTaskMemAlloc(v.len() * 2) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
        }
        PWSTR(p)
    }
}

impl Shared {
    fn formats(&self) -> Vec<Fmt> {
        let pref = self.m.lock().unwrap().preferred;
        let mut v = fmt::all();
        if let Some(p) = pref {
            v.retain(|f| !(f.sub == p.sub && f.w == p.w && f.h == p.h));
            v.insert(0, p);
        }
        v
    }
    fn filter_ref(&self) -> Option<IBaseFilter> {
        let p = self.filter.load(Ordering::Acquire);
        if p.is_null() {
            None
        } else {
            unsafe { IBaseFilter::from_raw_borrowed(&p).cloned() }
        }
    }
}

/* ------------------------------------------------------------------ szűrő */

#[implement(IBaseFilter, IAMFilterMiscFlags)]
pub struct Filter {
    sh: Arc<Shared>,
    pin: IPin,
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.sh.filter.store(std::ptr::null_mut(), Ordering::Release);
        stop_streaming(&self.sh);
        dec_obj();
    }
}

/// a gráfkezelő GetState hívására szüneteltetett állapotban VFW_S_CANT_CUE-t kell adnunk (élő forrás).
/// A windows-rs ezt nem tudja visszaadni, ezért a vtáblában az eredeti GetState köré tekerünk.
type GetStateFn = unsafe extern "system" fn(*mut c_void, u32, *mut FILTER_STATE) -> HRESULT;
static ORIG_GETSTATE: OnceLock<usize> = OnceLock::new();
static PATCHED_VTBL: OnceLock<usize> = OnceLock::new();
unsafe extern "system" fn get_state_patch(this: *mut c_void, ms: u32, st: *mut FILTER_STATE) -> HRESULT {
    let orig: GetStateFn = std::mem::transmute(*ORIG_GETSTATE.get().unwrap());
    let hr = orig(this, ms, st);
    if hr == S_OK && !st.is_null() && *st == State_Paused {
        return VFW_S_CANT_CUE;
    }
    hr
}
unsafe fn patch_vtable(f: &IBaseFilter) {
    let raw = f.as_raw() as *mut *const IBaseFilter_Vtbl;
    let orig_vt = *raw;
    let vt = *PATCHED_VTBL.get_or_init(|| {
        let mut copy: IBaseFilter_Vtbl = std::ptr::read(orig_vt);
        let _ = ORIG_GETSTATE.set(copy.base__.GetState as usize);
        copy.base__.GetState = std::mem::transmute::<GetStateFn, _>(get_state_patch);
        Box::into_raw(Box::new(copy)) as usize
    });
    *raw = vt as *const IBaseFilter_Vtbl;
}

pub fn create() -> IBaseFilter {
    let sh = Arc::new(Shared {
        m: Mutex::new(Inner {
            state: State_Stopped,
            start: 0,
            clock: None,
            graph: 0,
            name: wname(NAME),
            connected: None,
            input: None,
            alloc: None,
            mt: None,
            preferred: None,
            thread: None,
            stop: Arc::new(AtomicBool::new(false)),
        }),
        filter: AtomicPtr::new(std::ptr::null_mut()),
    });
    inc_obj();
    inc_obj();
    let pin: IPin = Pin { sh: sh.clone() }.into();
    let f: IBaseFilter = Filter { sh: sh.clone(), pin }.into();
    unsafe { patch_vtable(&f) };
    sh.filter.store(f.as_raw(), Ordering::Release);
    f
}

impl IPersist_Impl for Filter_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Ok(CLSID_GLASSCAM)
    }
}

impl IMediaFilter_Impl for Filter_Impl {
    fn Stop(&self) -> Result<()> {
        stop_streaming(&self.sh);
        self.sh.m.lock().unwrap().state = State_Stopped;
        Ok(())
    }
    fn Pause(&self) -> Result<()> {
        let mut g = self.sh.m.lock().unwrap();
        if g.state == State_Stopped {
            g.state = State_Paused;
            drop(g);
            start_streaming(&self.sh);
        } else {
            g.state = State_Paused;
        }
        Ok(())
    }
    fn Run(&self, tstart: i64) -> Result<()> {
        let mut g = self.sh.m.lock().unwrap();
        let was = g.state;
        g.start = tstart;
        g.state = State_Running;
        drop(g);
        if was == State_Stopped {
            start_streaming(&self.sh);
        }
        Ok(())
    }
    fn GetState(&self, _ms: u32) -> Result<FILTER_STATE> {
        Ok(self.sh.m.lock().unwrap().state)
    }
    fn SetSyncSource(&self, pclock: Ref<IReferenceClock>) -> Result<()> {
        self.sh.m.lock().unwrap().clock = pclock.as_ref().cloned().map(SendBox);
        Ok(())
    }
    fn GetSyncSource(&self) -> Result<IReferenceClock> {
        match &self.sh.m.lock().unwrap().clock {
            Some(c) => Ok(c.0.clone()),
            // S_OK + NULL: nincs óra
            None => Err(Error::from_hresult(S_FALSE)),
        }
    }
}

impl IBaseFilter_Impl for Filter_Impl {
    fn EnumPins(&self) -> Result<IEnumPins> {
        Ok(PinEnum { pins: vec![self.pin.clone()], pos: Mutex::new(0) }.into())
    }
    fn FindPin(&self, id: &PCWSTR) -> Result<IPin> {
        if id.is_null() {
            return Err(E_POINTER.into());
        }
        let s = unsafe { id.to_string().unwrap_or_default() };
        if s.eq_ignore_ascii_case(PIN_NAME) || s == "0" || s == "1" {
            Ok(self.pin.clone())
        } else {
            Err(VFW_E_NOT_FOUND.into())
        }
    }
    fn QueryFilterInfo(&self, pinfo: *mut FILTER_INFO) -> Result<()> {
        if pinfo.is_null() {
            return Err(E_POINTER.into());
        }
        let g = self.sh.m.lock().unwrap();
        let graph = if g.graph == 0 { None } else { unsafe { IFilterGraph::from_raw_borrowed(&(g.graph as *mut c_void)).cloned() } };
        unsafe {
            pinfo.write(FILTER_INFO { achName: g.name, pGraph: std::mem::ManuallyDrop::new(graph) });
        }
        Ok(())
    }
    fn JoinFilterGraph(&self, pgraph: Ref<IFilterGraph>, pname: &PCWSTR) -> Result<()> {
        let mut g = self.sh.m.lock().unwrap();
        g.graph = pgraph.as_ref().map(|x| x.as_raw() as usize).unwrap_or(0);
        g.name = if pname.is_null() { wname(NAME) } else { wname(&unsafe { pname.to_string().unwrap_or_default() }) };
        Ok(())
    }
    fn QueryVendorInfo(&self) -> Result<PWSTR> {
        Ok(co_wstr("GlassCam"))
    }
}

impl IAMFilterMiscFlags_Impl for Filter_Impl {
    fn GetMiscFlags(&self) -> u32 {
        AM_FILTER_MISC_FLAGS_IS_SOURCE.0 as u32
    }
}

/* ------------------------------------------------------------------ tű */

#[implement(IPin, IAMStreamConfig, IKsPropertySet)]
pub struct Pin {
    sh: Arc<Shared>,
}
impl Drop for Pin {
    fn drop(&mut self) {
        dec_obj();
    }
}

impl Pin_Impl {
    fn me(&self) -> IPin {
        self.to_object().to_interface::<IPin>()
    }

    /// kapcsolódás egy adott formátummal + allokátor egyeztetés
    fn try_connect(&self, recv: &IPin, f: &Fmt) -> Result<()> {
        let mut mt = AM_MEDIA_TYPE::default();
        unsafe { f.fill(&mut mt) };
        let r = unsafe { recv.ReceiveConnection(&self.me(), &mt) };
        unsafe { fmt::free_mt_content(&mut mt) };
        r?;
        match decide_allocator(recv, f) {
            Ok((input, alloc)) => {
                let mut g = self.sh.m.lock().unwrap();
                g.connected = Some(SendBox(recv.clone()));
                g.input = Some(SendBox(input));
                g.alloc = Some(SendBox(alloc));
                g.mt = Some(*f);
                Ok(())
            }
            Err(e) => {
                unsafe {
                    let _ = recv.Disconnect();
                }
                Err(e)
            }
        }
    }
}

fn decide_allocator(recv: &IPin, f: &Fmt) -> Result<(IMemInputPin, IMemAllocator)> {
    let input: IMemInputPin = recv.cast()?;
    let req = unsafe { input.GetAllocatorRequirements() }.unwrap_or_default();
    let props = ALLOCATOR_PROPERTIES { cBuffers: req.cBuffers.max(3), cbBuffer: f.size() as i32, cbAlign: req.cbAlign.max(1), cbPrefix: req.cbPrefix.max(0) };
    let try_alloc = |a: IMemAllocator| -> Result<IMemAllocator> {
        let act = unsafe { a.SetProperties(&props)? };
        if act.cbBuffer < props.cbBuffer {
            return Err(E_FAIL.into());
        }
        unsafe { input.NotifyAllocator(&a, false)? };
        Ok(a)
    };
    if let Ok(a) = unsafe { input.GetAllocator() } {
        if let Ok(a) = try_alloc(a) {
            return Ok((input, a));
        }
    }
    let a: IMemAllocator = unsafe { CoCreateInstance(&CLSID_MemoryAllocator, None, CLSCTX_INPROC_SERVER)? };
    let a = try_alloc(a)?;
    Ok((input, a))
}

impl IPin_Impl for Pin_Impl {
    fn Connect(&self, preceivepin: Ref<IPin>, pmt: *const AM_MEDIA_TYPE) -> Result<()> {
        let recv = preceivepin.ok()?.clone();
        {
            let g = self.sh.m.lock().unwrap();
            if g.connected.is_some() {
                return Err(VFW_E_ALREADY_CONNECTED.into());
            }
            if g.state != State_Stopped {
                return Err(VFW_E_NOT_STOPPED.into());
            }
        }
        // ha a hívó teljes formátumot ad, csak azt próbáljuk; ha részlegeset, a listából szűrünk
        let mut cands: Vec<Fmt> = Vec::new();
        if let Some(f) = unsafe { Fmt::from_mt(pmt) } {
            cands.push(f);
        } else {
            let list = self.sh.formats();
            if pmt.is_null() {
                cands = list;
            } else {
                let m = unsafe { &*pmt };
                cands = list.into_iter().filter(|f| m.subtype == GUID::zeroed() || m.subtype == f.sub.guid()).collect();
                if m.majortype != GUID::zeroed() && m.majortype != windows::Win32::Media::MediaFoundation::MEDIATYPE_Video {
                    cands.clear();
                }
            }
        }
        for f in cands {
            if self.try_connect(&recv, &f).is_ok() {
                return Ok(());
            }
        }
        Err(VFW_E_NO_ACCEPTABLE_TYPES.into())
    }
    fn ReceiveConnection(&self, _c: Ref<IPin>, _pmt: *const AM_MEDIA_TYPE) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn Disconnect(&self) -> Result<()> {
        let mut g = self.sh.m.lock().unwrap();
        if g.state != State_Stopped {
            return Err(VFW_E_NOT_STOPPED.into());
        }
        if g.connected.is_none() {
            return Err(Error::from_hresult(S_FALSE));
        }
        g.connected = None;
        g.input = None;
        g.alloc = None;
        g.mt = None;
        Ok(())
    }
    fn ConnectedTo(&self) -> Result<IPin> {
        match &self.sh.m.lock().unwrap().connected {
            Some(p) => Ok(p.0.clone()),
            None => Err(VFW_E_NOT_CONNECTED.into()),
        }
    }
    fn ConnectionMediaType(&self, pmt: *mut AM_MEDIA_TYPE) -> Result<()> {
        if pmt.is_null() {
            return Err(E_POINTER.into());
        }
        let g = self.sh.m.lock().unwrap();
        match (&g.connected, g.mt) {
            (Some(_), Some(f)) => {
                unsafe { f.fill(pmt) };
                Ok(())
            }
            _ => {
                unsafe { pmt.write(AM_MEDIA_TYPE::default()) };
                Err(VFW_E_NOT_CONNECTED.into())
            }
        }
    }
    fn QueryPinInfo(&self, pinfo: *mut PIN_INFO) -> Result<()> {
        if pinfo.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { pinfo.write(PIN_INFO { pFilter: std::mem::ManuallyDrop::new(self.sh.filter_ref()), dir: PINDIR_OUTPUT, achName: wname(PIN_NAME) }) };
        Ok(())
    }
    fn QueryDirection(&self) -> Result<PIN_DIRECTION> {
        Ok(PINDIR_OUTPUT)
    }
    fn QueryId(&self) -> Result<PWSTR> {
        Ok(co_wstr(PIN_NAME))
    }
    fn QueryAccept(&self, pmt: *const AM_MEDIA_TYPE) -> HRESULT {
        if unsafe { Fmt::from_mt(pmt) }.is_some() {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn EnumMediaTypes(&self) -> Result<IEnumMediaTypes> {
        Ok(TypeEnum { list: self.sh.formats(), pos: Mutex::new(0) }.into())
    }
    fn QueryInternalConnections(&self, _a: OutRef<IPin>, _n: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EndOfStream(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn BeginFlush(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn EndFlush(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn NewSegment(&self, _s: i64, _e: i64, _r: f64) -> Result<()> {
        Ok(())
    }
}

impl IAMStreamConfig_Impl for Pin_Impl {
    fn SetFormat(&self, pmt: *const AM_MEDIA_TYPE) -> Result<()> {
        let f = if pmt.is_null() { None } else { Some(unsafe { Fmt::from_mt(pmt) }.ok_or(Error::from(VFW_E_INVALIDMEDIATYPE))?) };
        let (connected, graph, state, cur) = {
            let mut g = self.sh.m.lock().unwrap();
            g.preferred = f;
            (g.connected.as_ref().map(|c| c.0.clone()), g.graph, g.state, g.mt)
        };
        // már kapcsolódva és más formátum: újrakapcsolás (csak leállított gráfban)
        if let (Some(_), Some(f)) = (connected, f) {
            if cur != Some(f) {
                if state != State_Stopped {
                    return Err(VFW_E_NOT_STOPPED.into());
                }
                if graph != 0 {
                    unsafe {
                        if let Some(gr) = IFilterGraph::from_raw_borrowed(&(graph as *mut c_void)) {
                            gr.Reconnect(&self.me())?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn GetFormat(&self) -> Result<*mut AM_MEDIA_TYPE> {
        let g = self.sh.m.lock().unwrap();
        let f = g.mt.or(g.preferred).unwrap_or(fmt::all()[0]);
        let p = unsafe { f.alloc_mt() };
        if p.is_null() {
            Err(E_OUTOFMEMORY.into())
        } else {
            Ok(p)
        }
    }
    fn GetNumberOfCapabilities(&self, picount: *mut i32, pisize: *mut i32) -> Result<()> {
        if picount.is_null() || pisize.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *picount = fmt::all().len() as i32;
            *pisize = std::mem::size_of::<VIDEO_STREAM_CONFIG_CAPS>() as i32;
        }
        Ok(())
    }
    fn GetStreamCaps(&self, iindex: i32, ppmt: *mut *mut AM_MEDIA_TYPE, pscc: *mut u8) -> Result<()> {
        let list = fmt::all();
        if iindex < 0 || iindex as usize >= list.len() {
            return Err(Error::from_hresult(S_FALSE));
        }
        if ppmt.is_null() || pscc.is_null() {
            return Err(E_POINTER.into());
        }
        let f = list[iindex as usize];
        unsafe {
            *ppmt = f.alloc_mt();
            (pscc as *mut VIDEO_STREAM_CONFIG_CAPS).write_unaligned(f.caps());
        }
        Ok(())
    }
}

impl IKsPropertySet_Impl for Pin_Impl {
    fn Set(&self, _g: *const GUID, _id: u32, _i: *const c_void, _ic: u32, _d: *const c_void, _dc: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Get(&self, g: *const GUID, id: u32, _i: *const c_void, _ic: u32, data: *mut c_void, cb: u32, ret: *mut u32) -> Result<()> {
        if g.is_null() || unsafe { *g } != AMPROPSETID_Pin {
            return Err(E_PROP_SET_UNSUPPORTED.into());
        }
        if id != 0 {
            // AMPROPERTY_PIN_CATEGORY
            return Err(E_PROP_ID_UNSUPPORTED.into());
        }
        if !ret.is_null() {
            unsafe { *ret = 16 };
        }
        if data.is_null() {
            return Ok(());
        }
        if cb < 16 {
            return Err(E_UNEXPECTED.into());
        }
        unsafe { (data as *mut GUID).write_unaligned(PIN_CATEGORY_CAPTURE) };
        Ok(())
    }
    fn QuerySupported(&self, g: *const GUID, id: u32) -> Result<u32> {
        if g.is_null() || unsafe { *g } != AMPROPSETID_Pin {
            return Err(E_PROP_SET_UNSUPPORTED.into());
        }
        if id != 0 {
            return Err(E_PROP_ID_UNSUPPORTED.into());
        }
        Ok(1) // KSPROPERTY_SUPPORT_GET
    }
}

/* ------------------------------------------------------------------ felsorolók */

#[implement(IEnumPins)]
struct PinEnum {
    pins: Vec<IPin>,
    pos: Mutex<usize>,
}
impl IEnumPins_Impl for PinEnum_Impl {
    fn Next(&self, c: u32, out: *mut Option<IPin>, fetched: *mut u32) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        let mut pos = self.pos.lock().unwrap();
        let mut n = 0u32;
        while n < c && *pos < self.pins.len() {
            unsafe { out.add(n as usize).write(Some(self.pins[*pos].clone())) };
            *pos += 1;
            n += 1;
        }
        if !fetched.is_null() {
            unsafe { *fetched = n };
        }
        if n == c { S_OK } else { S_FALSE }
    }
    fn Skip(&self, c: u32) -> Result<()> {
        let mut pos = self.pos.lock().unwrap();
        *pos += c as usize;
        if *pos <= self.pins.len() { Ok(()) } else { Err(Error::from_hresult(S_FALSE)) }
    }
    fn Reset(&self) -> Result<()> {
        *self.pos.lock().unwrap() = 0;
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumPins> {
        Ok(PinEnum { pins: self.pins.clone(), pos: Mutex::new(*self.pos.lock().unwrap()) }.into())
    }
}

#[implement(IEnumMediaTypes)]
struct TypeEnum {
    list: Vec<Fmt>,
    pos: Mutex<usize>,
}
impl IEnumMediaTypes_Impl for TypeEnum_Impl {
    fn Next(&self, c: u32, out: *mut *mut AM_MEDIA_TYPE, fetched: *mut u32) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        let mut pos = self.pos.lock().unwrap();
        let mut n = 0u32;
        while n < c && *pos < self.list.len() {
            unsafe { *out.add(n as usize) = self.list[*pos].alloc_mt() };
            *pos += 1;
            n += 1;
        }
        if !fetched.is_null() {
            unsafe { *fetched = n };
        }
        if n == c { S_OK } else { S_FALSE }
    }
    fn Skip(&self, c: u32) -> Result<()> {
        let mut pos = self.pos.lock().unwrap();
        *pos += c as usize;
        if *pos <= self.list.len() { Ok(()) } else { Err(Error::from_hresult(S_FALSE)) }
    }
    fn Reset(&self) -> Result<()> {
        *self.pos.lock().unwrap() = 0;
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumMediaTypes> {
        Ok(TypeEnum { list: self.list.clone(), pos: Mutex::new(*self.pos.lock().unwrap()) }.into())
    }
}

/* ------------------------------------------------------------------ küldő szál */

fn start_streaming(sh: &Arc<Shared>) {
    let mut g = sh.m.lock().unwrap();
    if g.thread.is_some() {
        return;
    }
    let (Some(input), Some(alloc), Some(f)) = (g.input.as_ref().map(|x| x.0.clone()), g.alloc.as_ref().map(|x| x.0.clone()), g.mt) else { return };
    if unsafe { alloc.Commit() }.is_err() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    g.stop = stop.clone();
    let ctx = SendBox((input, alloc, sh.clone(), stop));
    g.thread = std::thread::Builder::new()
        .name("glasscam-push".into())
        .spawn(move || {
            let ctx = ctx;
            let (input, alloc, sh, stop) = ctx.0;
            push_loop(input, alloc, f, sh, stop);
        })
        .ok();
}

fn stop_streaming(sh: &Arc<Shared>) {
    let (t, alloc) = {
        let mut g = sh.m.lock().unwrap();
        g.stop.store(true, Ordering::Release);
        (g.thread.take(), g.alloc.as_ref().map(|a| a.0.clone()))
    };
    // a Decommit felszabadítja a GetBuffer-ben várakozó szálat
    if let Some(a) = &alloc {
        unsafe {
            let _ = a.Decommit();
        }
    }
    if let Some(t) = t {
        let _ = t.join();
    }
}

fn push_loop(input: IMemInputPin, alloc: IMemAllocator, f: Fmt, sh: Arc<Shared>, stop: Arc<AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        windows::Win32::Media::timeBeginPeriod(1);
    }
    let mut reader = Reader::new();
    reader.add_reader(1);
    let mut sc = Scaler::new();
    let interval = Duration::from_nanos(f.interval as u64 * 100);
    let t0 = Instant::now();
    let mut last_push: Option<Instant> = None;
    let mut last_frame = u64::MAX;
    let mut first = true;
    let mut cur = f;
    while !stop.load(Ordering::Acquire) {
        let (state, clock, start) = {
            let g = sh.m.lock().unwrap();
            (g.state, g.clock.as_ref().map(|c| c.0.clone()), g.start)
        };
        if state != State_Running {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let st = reader.status();
        let since = last_push.map(|t| t.elapsed());
        let new_frame = matches!(st, Status::Live(n) if n != last_frame);
        let due = match since {
            None => true,
            Some(d) => (new_frame && d >= interval.mul_f32(0.8)) || d >= interval,
        };
        if !due {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let mut sample: Option<IMediaSample> = None;
        if unsafe { alloc.GetBuffer(&mut sample, None, None, 0) }.is_err() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let Some(sample) = sample else { continue };
        unsafe {
            // a fogadó dinamikusan formátumot válthat (pl. más sor-lépés)
            if let Ok(pmt) = sample.GetMediaType() {
                if !pmt.is_null() {
                    if let Some(nf) = Fmt::from_mt(pmt) {
                        cur = Fmt { interval: f.interval, ..nf };
                    }
                    fmt::delete_mt(pmt);
                }
            }
            let Ok(ptr) = sample.GetPointer() else { continue };
            let size = sample.GetSize().max(0) as usize;
            if size < cur.size() {
                continue;
            }
            let out = std::slice::from_raw_parts_mut(ptr, size);
            let got = reader.fill(&mut sc, &cur, out);
            if let Status::Live(n) = got {
                last_frame = n;
            }
            let _ = sample.SetActualDataLength(cur.size() as i32);
            let now = match &clock {
                Some(c) => c.GetTime().map(|t| t - start).unwrap_or(0),
                None => (t0.elapsed().as_nanos() / 100) as i64,
            }
            .max(0);
            let end = now + f.interval;
            let _ = sample.SetTime(Some(&now), Some(&end));
            let _ = sample.SetSyncPoint(true);
            let _ = sample.SetDiscontinuity(first);
            first = false;
            last_push = Some(Instant::now());
            // a nyers HRESULT kell: S_FALSE = a fogadó nem kér több képet
            let hr = (Interface::vtable(&input).Receive)(input.as_raw(), sample.as_raw());
            drop(sample);
            reader.beat();
            if hr == S_FALSE {
                break;
            }
            if hr.is_err() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    reader.add_reader(-1);
    unsafe {
        windows::Win32::Media::timeEndPeriod(1);
    }
}
