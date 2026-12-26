//! The moment a program hands a picture to Windows, for any program that draws with Direct3D, without a change to it.
//!
//! Beside the program lie this library as `dxgi.dll` and Windows' own as `dxgi_real.dll`. The program finds this one
//! first. It passes everything on, and takes note of each `Present`: when it was called, when it came back, and which
//! number the strip of page.html says in that picture. What this computer's screen then makes of it is Windows' part and
//! the same for every window; on a slow screen it hides how one window differs from another.
//!
//! One line for each picture goes into the file that OADX_PS_SPEED_LOG names: called, back, the number or "-".
#![cfg(windows)]
#![allow(non_snake_case)]

mod strip;

use std::ffi::c_void;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::Mutex;
use strip::{Part, Strip};
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// The real one's function of that name.
fn real(name: PCSTR) -> usize {
    unsafe { LoadLibraryW(w!("dxgi_real.dll")).ok().and_then(|m| GetProcAddress(m, name)).map_or(0, |f| f as usize) }
}

#[no_mangle]
unsafe extern "system" fn CreateDXGIFactory(id: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let f: unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(real(s!("CreateDXGIFactory")));
    let r = f(id, out);
    listen(r, out);
    r
}

#[no_mangle]
unsafe extern "system" fn CreateDXGIFactory1(id: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let f: unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(real(s!("CreateDXGIFactory1")));
    let r = f(id, out);
    listen(r, out);
    r
}

#[no_mangle]
unsafe extern "system" fn CreateDXGIFactory2(flags: u32, id: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let f: unsafe extern "system" fn(u32, *const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(real(s!("CreateDXGIFactory2")));
    let r = f(flags, id, out);
    listen(r, out);
    r
}

// Nobody who draws with Direct3D 11 asks for more than these of it.
#[no_mangle]
unsafe extern "system" fn DXGIGetDebugInterface1(flags: u32, id: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let f: unsafe extern "system" fn(u32, *const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(real(s!("DXGIGetDebugInterface1")));
    f(flags, id, out)
}

#[no_mangle]
unsafe extern "system" fn DXGIDeclareAdapterRemovalSupport() -> HRESULT {
    let f: unsafe extern "system" fn() -> HRESULT = std::mem::transmute(real(s!("DXGIDeclareAdapterRemovalSupport")));
    f()
}

/// Puts `to` in the place of one function of an object, for all objects of its kind, and says what was there.
unsafe fn instead(object: *mut c_void, place: usize, to: usize, was: &AtomicUsize) {
    let slot = (*(object as *mut *mut usize)).add(place);
    if *slot == to {
        return;
    }
    let mut old = Default::default();
    if VirtualProtect(slot as _, 8, PAGE_EXECUTE_READWRITE, &mut old).is_ok() {
        was.store(*slot, SeqCst);
        *slot = to;
        _ = VirtualProtect(slot as _, 8, old, &mut old);
    }
}

static FOR_HWND: AtomicUsize = AtomicUsize::new(0);
static FOR_COMPOSITION: AtomicUsize = AtomicUsize::new(0);
static PRESENT: AtomicUsize = AtomicUsize::new(0);
static PRESENT1: AtomicUsize = AtomicUsize::new(0);

/// From now on every chain of pictures that is made passes by here.
unsafe fn listen(r: HRESULT, out: *mut *mut c_void) {
    if r.is_err() {
        return;
    }
    if let Some(f) = IUnknown::from_raw_borrowed(&*out).and_then(|f| f.cast::<IDXGIFactory2>().ok()) {
        instead(f.as_raw(), 15, for_hwnd as *const () as usize, &FOR_HWND);
        instead(f.as_raw(), 24, for_composition as *const () as usize, &FOR_COMPOSITION);
    }
}

type ForHwnd = unsafe extern "system" fn(*mut c_void, *mut c_void, HWND, *const DXGI_SWAP_CHAIN_DESC1, *const c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
unsafe extern "system" fn for_hwnd(this: *mut c_void, device: *mut c_void, h: HWND, d: *const DXGI_SWAP_CHAIN_DESC1, full: *const c_void, to: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let r = std::mem::transmute::<usize, ForHwnd>(FOR_HWND.load(SeqCst))(this, device, h, d, full, to, out);
    chain(r, d, out);
    r
}

type ForComposition = unsafe extern "system" fn(*mut c_void, *mut c_void, *const DXGI_SWAP_CHAIN_DESC1, *mut c_void, *mut *mut c_void) -> HRESULT;
unsafe extern "system" fn for_composition(this: *mut c_void, device: *mut c_void, d: *const DXGI_SWAP_CHAIN_DESC1, to: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let r = std::mem::transmute::<usize, ForComposition>(FOR_COMPOSITION.load(SeqCst))(this, device, d, to, out);
    chain(r, d, out);
    r
}

unsafe fn chain(r: HRESULT, d: *const DXGI_SWAP_CHAIN_DESC1, out: *mut *mut c_void) {
    if r.is_ok() {
        instead(*out, 8, present as *const () as usize, &PRESENT);
        instead(*out, 22, present1 as *const () as usize, &PRESENT1);
        let d = &*d;
        note(&format!("# {}x{} effect {} buffers {} flags {:x} latency 0\n", d.Width, d.Height, d.SwapEffect.0, d.BufferCount, d.Flags));
    }
}

unsafe extern "system" fn present(this: *mut c_void, wait: u32, flags: DXGI_PRESENT) -> HRESULT {
    let f: unsafe extern "system" fn(*mut c_void, u32, DXGI_PRESENT) -> HRESULT = std::mem::transmute(PRESENT.load(SeqCst));
    timed(this, wait, flags, || f(this, wait, flags))
}

unsafe extern "system" fn present1(this: *mut c_void, wait: u32, flags: DXGI_PRESENT, p: *const c_void) -> HRESULT {
    let f: unsafe extern "system" fn(*mut c_void, u32, DXGI_PRESENT, *const c_void) -> HRESULT = std::mem::transmute(PRESENT1.load(SeqCst));
    timed(this, wait, flags, || f(this, wait, flags, p))
}

/// What is kept from one picture to the next.
struct Kept {
    strip: Option<Strip>,
    /// How large the picture was that it was found in: the window is another one once the phone was turned.
    size: (u32, u32),
    misses: u32,
    /// Where the row of the strip lands for the processor, and for what size of it.
    row: Option<(ID3D11Texture2D, u32)>,
    said: u32,
}
// Its texture is used by one thread at a time, the one that presents.
unsafe impl Send for Kept {}
static KEPT: Mutex<Kept> = Mutex::new(Kept { strip: None, size: (0, 0), misses: 0, row: None, said: u32::MAX });

unsafe fn timed(this: *mut c_void, wait: u32, flags: DXGI_PRESENT, go: impl FnOnce() -> HRESULT) -> HRESULT {
    if flags.contains(DXGI_PRESENT_TEST) {
        return go();
    }
    let Ok(mut kept) = KEPT.lock() else { return go() };
    if std::mem::replace(&mut kept.said, wait) != wait {
        note(&format!("# waits for {wait} refreshes\n"));
    }
    _ = IDXGISwapChain::from_raw_borrowed(&this).map(|s| shoot(s));
    // Copied by the graphics card before the picture goes, and read when it has gone: its time is taken in between.
    let row = IDXGISwapChain::from_raw_borrowed(&this).and_then(|s| copy(s, &mut kept).ok());
    let called = now();
    let r = go();
    let back = now();
    let number = row.and_then(|(context, strip)| read(&context, &mut kept, strip));
    note(&format!("{called:.3} {back:.3} {}\n", number.map_or("-".into(), |n| n.to_string())));
    r
}

/// Two rows of pixels out of the strip's middle. Where the strip is not known, the whole picture is looked at first.
unsafe fn copy(s: &IDXGISwapChain, kept: &mut Kept) -> Result<(ID3D11DeviceContext, Strip)> {
    let device: ID3D11Device = s.GetDevice()?;
    let context = device.GetImmediateContext()?;
    let picture: ID3D11Texture2D = s.GetBuffer(0)?;
    let mut d = D3D11_TEXTURE2D_DESC::default();
    picture.GetDesc(&mut d);
    let size = (d.Width, d.Height);
    if kept.strip.is_none() || kept.misses > 3 || kept.size != size {
        let before = kept.strip.filter(|_| kept.size == size);
        (kept.misses, kept.size) = (0, size);
        let whole = staging(&device, d.Width, d.Height, d.Format)?;
        context.CopyResource(&whole, &picture);
        let p = pixels(&context, &whole, d.Width, d.Height)?;
        let strip = Strip::find(&p).filter(|s| s.number(&p, 0, 0).is_some());
        if let Some(s) = strip.filter(|s| before != Some(*s)) {
            note(&format!("# strip {} {} {} {} in {} {}\n", s.left, s.top, s.wide, s.high, d.Width, d.Height));
        }
        kept.strip = strip.or(before);
    }
    let strip = kept.strip.ok_or(Error::empty())?;
    if kept.row.as_ref().is_none_or(|r| r.1 != strip.wide as u32) {
        kept.row = Some((staging(&device, strip.wide as u32, 2, d.Format)?, strip.wide as u32));
    }
    let (row, _) = kept.row.as_ref().ok_or(Error::empty())?;
    let (left, top) = (strip.left as u32, (strip.top + strip.high / 2) as u32 - 1);
    let from = D3D11_BOX { left, top, front: 0, right: left + strip.wide as u32, bottom: top + 2, back: 1 };
    context.CopySubresourceRegion(row, 0, 0, 0, 0, &picture, 0, Some(&from));
    Ok((context, strip))
}

/// The whole picture into a file beside the notes, whenever somebody has laid down one that asks for it (`sharp`).
unsafe fn shoot(s: &IDXGISwapChain) -> Result<()> {
    static ASKED: std::sync::OnceLock<Option<(String, String)>> = std::sync::OnceLock::new();
    let Some((want, shot)) = ASKED.get_or_init(|| std::env::var("OADX_PS_SPEED_SHOT").ok().map(|f| (format!("{f}.want"), f))) else { return Ok(()) };
    if !std::path::Path::new(want).exists() {
        return Ok(());
    }
    let device: ID3D11Device = s.GetDevice()?;
    let (context, picture) = (device.GetImmediateContext()?, s.GetBuffer::<ID3D11Texture2D>(0)?);
    let mut d = D3D11_TEXTURE2D_DESC::default();
    picture.GetDesc(&mut d);
    let whole = staging(&device, d.Width, d.Height, d.Format)?;
    context.CopyResource(&whole, &picture);
    let p = pixels(&context, &whole, d.Width, d.Height)?;
    if let Some((s, n)) = Strip::find(&p).and_then(|s| s.number(&p, 0, 0).map(|n| (s, n))) {
        _ = std::fs::write(shot, &p.px);
        note(&format!("# shot {} {} {} {} {} {} {n}\n", d.Width, d.Height, s.left, s.top, s.wide, s.high));
        _ = std::fs::remove_file(want);
    }
    Ok(())
}

unsafe fn read(context: &ID3D11DeviceContext, kept: &mut Kept, s: Strip) -> Option<u16> {
    let row = kept.row.as_ref()?.0.clone();
    let p = pixels(context, &row, s.wide as u32, 2).ok()?;
    let n = s.number(&p, s.left, s.top + s.high / 2 - 1);
    kept.misses = if n.is_some() { 0 } else { kept.misses + 1 };
    n
}

unsafe fn staging(device: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default()
    };
    let mut t = None;
    device.CreateTexture2D(&d, None, Some(&mut t))?;
    t.ok_or(Error::empty())
}

unsafe fn pixels(context: &ID3D11DeviceContext, t: &ID3D11Texture2D, w: u32, h: u32) -> Result<Part> {
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    context.Map(t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        px.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4));
    }
    context.Unmap(t, 0);
    Ok(Part { w: w as usize, h: h as usize, px })
}

fn now() -> f64 {
    static EACH: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let mut t = 0;
    unsafe { _ = QueryPerformanceCounter(&mut t) };
    t as f64
        * EACH.get_or_init(|| {
            let mut f = 1;
            unsafe { _ = QueryPerformanceFrequency(&mut f) };
            1000.0 / f as f64
        })
}

fn note(line: &str) {
    static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
    let Ok(mut f) = FILE.lock() else { return };
    if f.is_none() {
        *f = std::env::var_os("OADX_PS_SPEED_LOG").and_then(|p| std::fs::File::create(p).ok());
    }
    if let Some(f) = f.as_mut() {
        _ = f.write_all(line.as_bytes());
    }
}
