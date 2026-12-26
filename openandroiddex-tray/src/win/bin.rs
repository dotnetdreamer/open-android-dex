//! Files into this computer's Recycle Bin, in a short run of its own
//! (shell.rs, `to_bin`): Windows' shell does it, and that would stay in memory.

use std::io::Read;

use windows_sys::Win32::UI::Shell::*;

/// The files' paths come in, with a 0 between them.
pub fn run() -> Result<(), String> {
    let mut paths = String::new();
    std::io::stdin().read_to_string(&mut paths).map_err(|e| e.to_string())?;
    let mut from: Vec<u16> = Vec::new();
    for p in paths.split('\0').filter(|p| !p.is_empty()) {
        from.extend(p.encode_utf16());
        from.push(0);
    }
    if from.is_empty() {
        return Ok(());
    }
    // The list ends with a second 0.
    from.push(0);
    // SAFETY: the list lives through the call; everything else is numbers.
    let r = unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        // Without a question, but for a file too large for the bin: that one would be gone.
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as u16;
        SHFileOperationW(&mut op)
    };
    if r == 0 { Ok(()) } else { Err(format!("error {r:#x}")) }
}
