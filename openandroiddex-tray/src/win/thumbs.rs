//! `--thumbs`: the pictures Explorer shows for files that are still on the phone.
//!
//! Windows starts this by itself when a window needs one, as it is told to
//! (shell.rs, `register`). Without it Explorer would fetch every photo of a
//! folder whole, 5 MB each over the cable, to make each one small. The phone
//! makes them small instead, from the preview inside a photo or one frame of
//! a video, and 20 KB come over.
//!
//! It ends itself once nothing has been asked for a while.

use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

use super::{reg, shell};
use crate::phone;

/// shell.rs has it as text.
const CLASS: GUID = GUID::from_u128(0x6f4d2f0a_9b1c_4c52_8a57_0d1c5f0e7a11);
/// Nothing asked for this long: the window was closed, or every picture is there.
const IDLE: Duration = Duration::from_secs(12);

static ASKED: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicU32 = AtomicU32::new(0);

#[implement(IInitializeWithItem, IThumbnailProvider)]
struct Thumbnail {
    path: Mutex<String>,
}

impl IInitializeWithItem_Impl for Thumbnail_Impl {
    fn Initialize(&self, item: Ref<'_, IShellItem>, _mode: u32) -> Result<()> {
        // SAFETY: the text is Windows', read and given back.
        unsafe {
            let p = item.ok()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = p.to_string();
            CoTaskMemFree(Some(p.0 as _));
            *self.path.lock().unwrap_or_else(PoisonError::into_inner) = path?;
        }
        Ok(())
    }
}

impl IThumbnailProvider_Impl for Thumbnail_Impl {
    fn GetThumbnail(&self, px: u32, bitmap: *mut HBITMAP, alpha: *mut WTS_ALPHATYPE) -> Result<()> {
        ASKED.fetch_add(1, Ordering::Relaxed);
        BUSY.fetch_add(1, Ordering::Relaxed);
        let path = self.path.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let jpeg = from_phone(&path, px);
        let made = jpeg.ok_or_else(|| Error::from(E_FAIL)).and_then(|j| to_bitmap(&j));
        BUSY.fetch_sub(1, Ordering::Relaxed);
        // SAFETY: both are Explorer's to be filled in.
        unsafe {
            *bitmap = made?;
            *alpha = WTSAT_RGB;
        }
        Ok(())
    }
}

/// The phone's own small picture of a file, by the file's path here.
fn from_phone(path: &str, px: u32) -> Option<Vec<u8>> {
    let mine = reg::keys(false, shell::PHONES).into_iter().find_map(|phone| {
        let key = format!(r"{}\{phone}", shell::PHONES);
        let root = reg::get(&key, "Root")?;
        let front = path.get(..root.len())?;
        let rest = path.get(root.len()..)?;
        (front.to_lowercase() == root.to_lowercase() && rest.starts_with('\\'))
            .then(|| Some((reg::get(&key, "Serial")?, reg::get(&key, "Socket")?, rest.replace('\\', "/"))))?
    });
    let (serial, socket, there) = mine?;
    // Explorer asks for a folder's pictures several at once: each has a
    // connection to itself while it is asked, and the next takes it over.
    static OPEN: Mutex<Vec<(String, TcpStream)>> = Mutex::new(Vec::new());
    let take = |socket: &str| {
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.iter().position(|(s, _)| s == socket).map(|i| open.swap_remove(i).1)
    };
    for kept in [true, false] {
        let s = if kept { take(&socket) } else { phone::connect_to(&serial, &socket).ok() };
        let Some(mut s) = s else { continue };
        match phone::thumb_over(&mut s, &there, px) {
            Err(phone::Fail::Gone(_)) => continue,
            r => {
                OPEN.lock().unwrap_or_else(PoisonError::into_inner).push((socket, s));
                return r.ok();
            }
        }
    }
    None
}

fn to_bitmap(jpeg: &[u8]) -> Result<HBITMAP> {
    // SAFETY: the bytes live through the call, and the bitmap is as large as is copied into it.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(jpeg)?;
        let image = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let rgb = wic.CreateFormatConverter()?;
        rgb.Initialize(&image, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        rgb.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(E_FAIL.into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                // Negative: from the top down, as the picture is.
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let b = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let r = rgb.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize));
        if let Err(e) = r {
            let _ = DeleteObject(b.into());
            return Err(e);
        }
        Ok(b)
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, iid: *const GUID, object: *mut *mut core::ffi::c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        ASKED.fetch_add(1, Ordering::Relaxed);
        let t: IUnknown = Thumbnail { path: Mutex::new(String::new()) }.into();
        // SAFETY: both pointers are the caller's, for this.
        unsafe { t.query(iid, object).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        LOCKED.store(lock.as_bool(), Ordering::Relaxed);
        Ok(())
    }
}

static LOCKED: AtomicBool = AtomicBool::new(false);

/// Answers Explorer until it has asked nothing for a while.
pub fn serve() -> Result<()> {
    // Windows started this, so the adb server's port is what the tray wrote down.
    let port = reg::keys(false, shell::PHONES).into_iter().find_map(|p| reg::get(&format!(r"{}\{p}", shell::PHONES), "Port"));
    if let Some(port) = port {
        std::env::set_var("ANDROID_ADB_SERVER_PORT", port);
    }
    // SAFETY: COM for the whole process, with any number of questions at once.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let factory: IClassFactory = Factory.into();
        let key = CoRegisterClassObject(&CLASS, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)?;
        let mut before = u32::MAX;
        loop {
            std::thread::sleep(IDLE);
            let now = ASKED.load(Ordering::Relaxed);
            if now == before && BUSY.load(Ordering::Relaxed) == 0 && !LOCKED.load(Ordering::Relaxed) {
                break;
            }
            before = now;
        }
        CoRevokeClassObject(key)
    }
}
