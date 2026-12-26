//! This computer's screen as Windows puts it together: each new picture of it, when it was made, and what is in it.
//! Desktop Duplication, the only thing that says so for ANY program's window, without a word from that program.

use crate::strip::Part;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{E_FAIL, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::*;

pub struct Desk {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    copy: IDXGIOutputDuplication,
    pub bounds: RECT,
    /// Where the parts that are read land, for the processor to look at: one for each size.
    parts: Vec<(ID3D11Texture2D, u32, u32)>,
    held: bool,
    first: bool,
}

/// One picture of the screen.
pub struct Seen {
    /// When Windows made it (QueryPerformanceCounter). 0: that is not known, it was there before anybody looked.
    pub at: i64,
    image: ID3D11Texture2D,
}

impl Desk {
    /// The screen that a point is on.
    pub fn at(x: i32, y: i32) -> Result<Desk> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let bounds = output.GetDesc()?.DesktopCoordinates;
                    if x < bounds.left || x >= bounds.right || y < bounds.top || y >= bounds.bottom {
                        continue;
                    }
                    let (mut device, mut context) = (None, None);
                    D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
                    let (Some(device), Some(context)) = (device, context) else { return Err(E_FAIL.into()) };
                    let copy = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                    return Ok(Desk { device, context, copy, bounds, parts: vec![], held: false, first: true });
                }
            }
        }
        Err(E_FAIL.into())
    }

    /// The next picture that differs from the one before, or none within `ms`. A pointer that moved is no new picture.
    pub fn next(&mut self, ms: u32) -> Result<Option<Seen>> {
        unsafe {
            if std::mem::take(&mut self.held) {
                self.copy.ReleaseFrame()?;
            }
            let (mut info, mut image) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.copy.AcquireNextFrame(ms, &mut info, &mut image) {
                Ok(()) => self.held = true,
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                Err(e) => return Err(e),
            }
            // Only the pointer moved. The very first one is the screen as it was, and says no time either.
            if info.LastPresentTime == 0 && !std::mem::take(&mut self.first) {
                return Ok(None);
            }
            self.first = false;
            let Some(image) = image else { return Ok(None) };
            Ok(Some(Seen { at: info.LastPresentTime, image: image.cast()? }))
        }
    }

    /// The pixels of a part of it, given in the desktop's own coordinates.
    pub fn read(&mut self, seen: &Seen, r: RECT) -> Result<Part> {
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        unsafe {
            if !self.parts.iter().any(|p| (p.1, p.2) == (w, h)) {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                seen.image.GetDesc(&mut d);
                (d.Width, d.Height, d.MipLevels, d.ArraySize) = (w, h, 1, 1);
                d.Format = if d.Format.0 == 0 { DXGI_FORMAT_B8G8R8A8_UNORM } else { d.Format };
                (d.Usage, d.BindFlags, d.MiscFlags) = (D3D11_USAGE_STAGING, 0, 0);
                d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                let mut t = None;
                self.device.CreateTexture2D(&d, None, Some(&mut t))?;
                self.parts.extend(t.map(|t| (t, w, h)));
            }
            let Some((to, ..)) = self.parts.iter().find(|p| (p.1, p.2) == (w, h)) else { return Err(E_FAIL.into()) };
            let (left, top) = ((r.left - self.bounds.left) as u32, (r.top - self.bounds.top) as u32);
            let from = D3D11_BOX { left, top, front: 0, right: left + w, bottom: top + h, back: 1 };
            self.context.CopySubresourceRegion(to, 0, 0, 0, 0, &seen.image, 0, Some(&from));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(to, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row = w as usize * 4;
            let mut px = Vec::with_capacity(row * h as usize);
            for y in 0..h as usize {
                px.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), row));
            }
            self.context.Unmap(to, 0);
            Ok(Part { w: w as usize, h: h as usize, px })
        }
    }
}
