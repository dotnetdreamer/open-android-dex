//! Which app on this computer opened a connection to the relay.
//!
//! On Windows the system's TCP table names the process at either end of a
//! connection, a normal user may read it, and the process's file says the
//! app's name (its version information, the name Task Manager shows). One
//! lookup per connection, after its request has arrived, so a new connection
//! is never held up by it.
//!
//! Elsewhere every connection is "Apps on this computer": the websites are
//! still listed and still blockable, the apps are not told apart.

use serde::Serialize;

/// Who a connection belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// What the app is known by across its processes: its file, lowercased.
    pub key: String,
    pub name: String,
    /// The program's file name, which a block names ("msedge.exe").
    pub exe: String,
    pub path: Option<String>,
}

impl Identity {
    pub fn unknown() -> Identity {
        Identity {
            key: "?".into(),
            name: if cfg!(windows) { "Unknown app".into() } else { "Apps on this computer".into() },
            exe: String::new(),
            path: None,
        }
    }

    /// Open Android DeX itself: its own requests, and the speed test's data.
    pub fn own() -> Identity {
        let path = std::env::current_exe().ok();
        Identity {
            key: "self".into(),
            name: "Open Android DeX".into(),
            exe: path
                .as_ref()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default(),
            path: path.map(|p| p.to_string_lossy().into_owned()),
        }
    }
}

/// The process at the other end of the connection from `client_port` to the
/// relay's `relay_port`, where the system says.
#[cfg(windows)]
pub fn client_pid(client_port: u16, relay_port: u16) -> Option<u32> {
    win::owner_pid(client_port, relay_port)
}

#[cfg(not(windows))]
pub fn client_pid(_client_port: u16, _relay_port: u16) -> Option<u32> {
    None
}

/// The app a process is.
#[cfg(windows)]
pub fn identity_of(pid: u32) -> Identity {
    win::identity(pid)
}

#[cfg(not(windows))]
pub fn identity_of(_pid: u32) -> Identity {
    Identity::unknown()
}

/// The icons asked for so far, by program file.
///
/// A picture is kept for good. An empty answer is not: the shell was seen to
/// give none for the first files asked after the app had started (curl.exe,
/// pwsh.exe, the WebView's program, on three starts on 2026-11-25) and a
/// picture for the same files a few seconds later, and an empty answer kept
/// for good left those apps a letter for the whole run. So an empty answer
/// is asked for again after a moment, a few times. Why a first asking fails
/// is not known.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Icons {
    asked: std::collections::HashMap<String, Asked>,
}

#[cfg_attr(not(windows), allow(dead_code))]
struct Asked {
    url: Option<String>,
    tries: u8,
    at: std::time::Instant,
}

/// How many times a file with no icon so far is asked about, and how long between.
#[cfg_attr(not(windows), allow(dead_code))]
const ICON_TRIES: u8 = 4;
#[cfg_attr(not(windows), allow(dead_code))]
const ICON_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg_attr(not(windows), allow(dead_code))]
impl Icons {
    /// What is known for `path`: the answer to give, or None when the shell is to be asked (again).
    fn known(&self, path: &str, now: std::time::Instant) -> Option<Option<String>> {
        let a = self.asked.get(path)?;
        if a.url.is_some() || a.tries >= ICON_TRIES || now.duration_since(a.at) < ICON_AGAIN {
            return Some(a.url.clone());
        }
        None
    }

    fn learn(&mut self, path: &str, url: Option<String>, now: std::time::Instant) {
        let tries = self.asked.get(path).map_or(0, |a| a.tries).saturating_add(1);
        self.asked.insert(path.to_string(), Asked { url, tries, at: now });
    }
}

/// The app's own icon, as the shell draws it for the program's file: a PNG
/// data URL for the page.
#[cfg(windows)]
pub fn icon(path: &str) -> Option<String> {
    use std::sync::{Mutex, OnceLock};
    static ICONS: OnceLock<Mutex<Icons>> = OnceLock::new();
    let icons = ICONS.get_or_init(Default::default);
    if let Some(known) = icons.lock().unwrap().known(path, std::time::Instant::now()) {
        return known;
    }
    // The shell's image factory wants a thread of its own kind (single-threaded COM).
    let p = path.to_string();
    let made = std::thread::spawn(move || shell_icon::png_of(&p, 48))
        .join()
        .ok()
        .flatten()
        .map(|png| {
            use base64::Engine as _;
            format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
        });
    if made.is_none() {
        log::info!("internet: no icon for {path} at this asking");
    }
    icons.lock().unwrap().learn(path, made.clone(), std::time::Instant::now());
    made
}

#[cfg(not(windows))]
pub fn icon(_path: &str) -> Option<String> {
    None
}

#[cfg(windows)]
mod shell_icon {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};

    /// The file's icon at `size` pixels, as a PNG.
    pub fn png_of(path: &str, size: i32) -> Option<Vec<u8>> {
        unsafe {
            let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let out = (|| {
                let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
                let bmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY).ok()?;
                let obj = HGDIOBJ(bmp.0);
                let mut info = BITMAP::default();
                let got = GetObjectW(obj, std::mem::size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast()));
                let (w, h) = (info.bmWidth, info.bmHeight.abs());
                let mut px = vec![0u8; (w.max(0) * h.max(0) * 4) as usize];
                let ok = got != 0 && w > 0 && h > 0 && {
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w,
                            biHeight: -h,
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let dc = GetDC(None);
                    let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
                    ReleaseDC(None, dc);
                    lines == h
                };
                let _ = DeleteObject(obj);
                if !ok {
                    return None;
                }
                // Premultiplied BGRA to straight RGBA; an image with no alpha at all is opaque.
                let any_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
                for p in px.chunks_exact_mut(4) {
                    let (b, g, r, a) = (p[0] as u32, p[1] as u32, p[2] as u32, p[3] as u32);
                    let a = if any_alpha { a } else { 255 };
                    let un = |c: u32| if a == 0 { 0 } else { (c * 255 / a).min(255) as u8 };
                    p[0] = un(r);
                    p[1] = un(g);
                    p[2] = un(b);
                    p[3] = a as u8;
                }
                Some(super::png::encode(w as u32, h as u32, &px))
            })();
            if inited {
                CoUninitialize();
            }
            out
        }
    }
}

/// The smallest PNG that is a PNG: the pixels as they are, stored, not
/// compressed. An icon is a few kilobytes either way.
#[cfg_attr(not(windows), allow(dead_code))]
mod png {
    fn crc32(parts: &[&[u8]]) -> u32 {
        let mut c: u32 = 0xffff_ffff;
        for part in parts {
            for &b in *part {
                c ^= b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
        }
        !c
    }

    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in data {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    }

    /// RGBA rows, top first, as a PNG file.
    pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let row = (width * 4) as usize;
        let mut raw = Vec::with_capacity((row + 1) * height as usize);
        for y in 0..height as usize {
            raw.push(0); // no filter
            raw.extend_from_slice(&rgba[y * row..(y + 1) * row]);
        }
        let mut z = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (i, block) in blocks.iter().enumerate() {
            z.push(if i + 1 == blocks.len() { 1 } else { 0 });
            let len = block.len() as u16;
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&(!len).to_le_bytes());
            z.extend_from_slice(block);
        }
        z.extend_from_slice(&adler32(&raw).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA, deflate, no filter, no interlace
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_checksums_are_the_standard_ones() {
            assert_eq!(super::crc32(&[b"IEND"]), 0xae42_6082);
            assert_eq!(super::adler32(b"Wikipedia"), 0x11e6_0398);
        }
    }
}

#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::Identity;

    /// A process's file, remembered briefly: a process id is reused once its process ends.
    const PID_FRESH: Duration = Duration::from_secs(20);

    /// Windows programs whose own description says little to most people.
    const KNOWN: &[(&str, &str)] = &[
        ("svchost.exe", "Windows services"),
        ("backgroundtaskhost.exe", "Windows background tasks"),
        ("taskhostw.exe", "Windows scheduled tasks"),
        ("runtimebroker.exe", "Windows app helper"),
        ("searchhost.exe", "Windows Search"),
        ("widgetservice.exe", "Windows Widgets"),
        ("msedgewebview2.exe", "Microsoft Edge WebView2"),
    ];

    fn port_of(raw: u32) -> u16 {
        // The low 16 bits, in network order.
        u16::from_be((raw & 0xffff) as u16)
    }

    /// The process whose end of a loopback connection is `client_port`, its far end `relay_port`.
    pub fn owner_pid(client_port: u16, relay_port: u16) -> Option<u32> {
        let mut size: u32 = 0;
        unsafe {
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0);
        }
        for _ in 0..4 {
            if size == 0 {
                return None;
            }
            // u32s, so the rows inside are aligned.
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
            let mut len = (buf.len() * 4) as u32;
            let rc = unsafe {
                GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut len, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
            };
            if rc == ERROR_INSUFFICIENT_BUFFER {
                size = len;
                continue;
            }
            if rc != NO_ERROR {
                return None;
            }
            let count = buf[0] as usize;
            let rows = unsafe {
                std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), count)
            };
            return rows
                .iter()
                .find(|r| port_of(r.dwLocalPort) == client_port && port_of(r.dwRemotePort) == relay_port)
                .map(|r| r.dwOwningPid);
        }
        None
    }

    fn pids() -> &'static Mutex<HashMap<u32, (Instant, Option<String>)>> {
        static PIDS: OnceLock<Mutex<HashMap<u32, (Instant, Option<String>)>>> = OnceLock::new();
        PIDS.get_or_init(Default::default)
    }

    fn names() -> &'static Mutex<HashMap<String, String>> {
        static NAMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
        NAMES.get_or_init(Default::default)
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn process_path(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            if ok == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// The name in the file's version information: its description, else its product.
    fn described(path: &str) -> Option<String> {
        unsafe {
            let wpath = wide(path);
            let mut handle = 0u32;
            let size = GetFileVersionInfoSizeW(wpath.as_ptr(), &mut handle);
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            if GetFileVersionInfoW(wpath.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
                return None;
            }
            // The first language the file has, else US English in Unicode.
            let mut lang = "040904b0".to_string();
            let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            let key = wide("\\VarFileInfo\\Translation");
            if VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut ptr, &mut len) != 0 && len >= 4 && !ptr.is_null() {
                let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
                lang = format!("{:04x}{:04x}", pair[0], pair[1]);
            }
            for field in ["FileDescription", "ProductName"] {
                let key = wide(&format!("\\StringFileInfo\\{lang}\\{field}"));
                let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut len = 0u32;
                if VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut ptr, &mut len) != 0 && len > 1 && !ptr.is_null() {
                    let text = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
                    let s = String::from_utf16_lossy(&text[..end]).trim().to_string();
                    if !s.is_empty() && s.len() <= 80 {
                        return Some(s);
                    }
                }
            }
            None
        }
    }

    pub fn identity(pid: u32) -> Identity {
        if pid == 0 || pid == 4 {
            return Identity { key: "system".into(), name: "Windows".into(), exe: "System".into(), path: None };
        }
        if pid == std::process::id() {
            return Identity::own();
        }
        let path = {
            let mut pids = pids().lock().unwrap();
            pids.retain(|_, (at, _)| at.elapsed() < PID_FRESH);
            match pids.get(&pid) {
                Some((_, p)) => p.clone(),
                None => {
                    let p = process_path(pid);
                    pids.insert(pid, (Instant::now(), p.clone()));
                    p
                }
            }
        };
        let Some(path) = path else { return Identity::unknown() };
        let exe = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let lower = exe.to_ascii_lowercase();
        let name = if let Some((_, known)) = KNOWN.iter().find(|(e, _)| *e == lower) {
            known.to_string()
        } else {
            let cached = names().lock().unwrap().get(&path).cloned();
            match cached {
                Some(n) => n,
                None => {
                    let n = described(&path).unwrap_or_else(|| {
                        std::path::Path::new(&exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(exe.clone())
                    });
                    names().lock().unwrap().insert(path.clone(), n.clone());
                    n
                }
            }
        };
        Identity { key: path.to_ascii_lowercase(), name, exe, path: Some(path) }
    }

    #[cfg(test)]
    mod tests {
        use std::io::Read;
        use std::net::{TcpListener, TcpStream};

        use super::*;

        #[test]
        fn a_loopback_connection_is_this_process() {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let relay_port = l.local_addr().unwrap().port();
            let c = TcpStream::connect(("127.0.0.1", relay_port)).unwrap();
            let (mut s, peer) = l.accept().unwrap();
            let pid = owner_pid(peer.port(), relay_port);
            assert_eq!(pid, Some(std::process::id()));
            drop(c);
            let mut b = [0u8; 1];
            let _ = s.read(&mut b);
        }

        #[test]
        fn a_system_file_has_a_description() {
            let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
            let name = described(&format!("{windir}\\System32\\notepad.exe"));
            assert!(name.is_some(), "notepad.exe has version information");
        }

        #[test]
        fn a_program_has_an_icon() {
            let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
            let png = super::super::shell_icon::png_of(&format!("{windir}\\explorer.exe"), 48).expect("explorer.exe's icon");
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(png.len() > 48 * 48, "48 by 48 pixels, stored");
            assert!(super::super::icon(&format!("{windir}\\explorer.exe")).unwrap().starts_with("data:image/png;base64,"));
        }
    }
}

#[cfg(test)]
mod icon_tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn an_empty_answer_for_an_icon_is_asked_for_again_and_a_picture_is_kept() {
        let mut icons = Icons::default();
        let t0 = Instant::now();
        assert_eq!(icons.known("curl.exe", t0), None, "never asked: ask");
        icons.learn("curl.exe", None, t0);
        assert_eq!(icons.known("curl.exe", t0 + Duration::from_millis(500)), Some(None), "just asked: not yet again");
        assert_eq!(icons.known("curl.exe", t0 + ICON_AGAIN), None, "a moment later: ask again");
        icons.learn("curl.exe", Some("data:image/png;base64,AAAA".into()), t0 + ICON_AGAIN);
        assert_eq!(icons.known("curl.exe", t0 + Duration::from_secs(600)), Some(Some("data:image/png;base64,AAAA".into())));

        // A file with no icon at all is not asked about for ever.
        let mut t = t0;
        for _ in 0..ICON_TRIES {
            assert_eq!(icons.known("none.exe", t), None);
            icons.learn("none.exe", None, t);
            t += ICON_AGAIN;
        }
        assert_eq!(icons.known("none.exe", t + Duration::from_secs(3600)), Some(None));
    }
}
