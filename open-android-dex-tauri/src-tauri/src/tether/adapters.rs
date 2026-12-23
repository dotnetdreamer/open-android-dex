//! The phone's network as this computer sees it, for USB tethering and the
//! hotspot: the adapter Windows makes when the phone shares its connection
//! over the cable (Remote NDIS or NCM), or the Wi-Fi adapter on the phone's
//! hotspot. Its address is what the relay sends from, so the apps that follow
//! the proxy setting take the phone's way even with other networks up; its
//! counters are the live speed and the data used, every app together.

use std::net::Ipv4Addr;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The phone's USB tethering.
    UsbTether,
    Wifi,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    pub index: u32,
    /// What Windows calls the connection: "Ethernet 3", "Wi-Fi".
    pub name: String,
    /// The device: "Remote NDIS based Internet Sharing Device".
    pub description: String,
    pub kind: Kind,
    pub up: bool,
    pub ipv4: Option<Ipv4Addr>,
    pub gateway: Option<Ipv4Addr>,
    /// The adapter's own hardware address: what a phone that shares its
    /// connection with this computer knows the computer by ([`pick`]).
    #[serde(skip)]
    pub mac: Option<Mac>,
    /// The hardware address of the way out, as this computer has it: asked
    /// only for the network a session goes online on ([`way_out_mac`]), and
    /// kept with it, so another network with the very same addresses is told
    /// from this one later.
    #[serde(skip)]
    pub gateway_mac: Option<Mac>,
    /// The serial number of the phone the adapter's device is part of, from
    /// Windows' own tree of devices (the device's ID and the ID above it, as
    /// [`owner_in`] reads them). Asked only of USB tethering adapters. None
    /// when Windows' ID has no serial number in it, or the device was not found.
    #[serde(skip)]
    pub device_serial: Option<String>,
}

/// A hardware address: an adapter's, six bytes.
pub type Mac = [u8; 6];

/// What a USB tethering adapter's device is called, on the phones there are.
#[cfg_attr(not(windows), allow(dead_code))]
fn looks_like_usb_tether(description: &str) -> bool {
    let d = description.to_ascii_lowercase();
    ["remote ndis", "rndis", "ncm", "android", "samsung mobile usb", "mobile usb"]
        .iter()
        .any(|h| d.contains(h))
}

/// The phone's tethering device as Windows has it, when Windows cannot use it:
/// turned off in Device Manager (22), no driver (28), or failing to start.
/// USB tethering is on in the phone then, and still nothing here works, so
/// the page says which and what to do rather than wait.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProblem {
    pub name: String,
    /// Windows' problem code, as Device Manager shows it.
    pub code: u32,
    /// The serial number of the phone the device is part of, as the phone
    /// names itself over USB (what adb calls the phone too). None when
    /// Windows' own ID for the phone has none in it.
    #[serde(skip)]
    pub serial: Option<String>,
    /// Whose the device is, for the phone chosen in the app ([`problem_for`]).
    pub whose: Owner,
}

/// Whose a tethering device with a problem is. The page's "Turn off USB
/// tethering" switches the USB port of the chosen phone, and its "Turn on"
/// hides behind a device with a problem: both go wrong when the device is
/// another phone's, so the page is told whose the device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Owner {
    /// The chosen phone's own: the device carries that phone's serial number.
    Own,
    /// Another phone's: the device carries another serial number.
    Another,
    /// Not known: Windows' ID for the phone has no serial number in it, or
    /// no phone is chosen to compare with.
    Unknown,
}

/// The phone's own serial number in a USB device's ID as Windows writes it,
/// "USB\VID_04E8&PID_6864\R58T51N3G2X": the last part, when the part is the
/// device's own. Windows makes a last part up for a device that names no
/// serial number, and for each function of a phone that offers several
/// ("USB\VID_04E8&PID_6864&RNDIS\6&24F1B3AB&0&0000"): those have "&" in
/// them, and are no serial number.
fn serial_in(id: &str) -> Option<&str> {
    let mut parts = id.split('\\');
    let (bus, device, last) = (parts.next()?, parts.next()?, parts.next()?);
    let a_usb_device = bus.eq_ignore_ascii_case("USB") && device.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("VID_"));
    (a_usb_device && parts.next().is_none() && !last.is_empty() && !last.contains('&')).then_some(last)
}

/// The serial number of the phone a USB device is part of, from the device's
/// own ID and the ID of the device above it in Windows' tree.
///
/// A phone that offers one function is the device itself. One that offers
/// several (the tethering network beside adb, as every phone with USB
/// debugging on does) is the device above, with the same maker and model
/// numbers and the function's name added: nothing else above a device is
/// taken for the phone, so a USB hub's own serial number never is.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner_in(id: &str, above: Option<&str>) -> Option<String> {
    if let Some(serial) = serial_in(id) {
        return Some(serial.to_string());
    }
    let above = above?;
    let (function, whole) = (id.split('\\').nth(1)?, above.split('\\').nth(1)?);
    let part_of_the_device_above = function.len() > whole.len()
        && function.get(..whole.len()).is_some_and(|p| p.eq_ignore_ascii_case(whole))
        && function.as_bytes()[whole.len()] == b'&';
    if part_of_the_device_above {
        serial_in(above).map(str::to_string)
    } else {
        None
    }
}

/// The tethering device with a problem that matters to the phone chosen in
/// the app (`chosen`: the names the phone goes by, its adb serial and its own
/// serial number), and whose the device is: the chosen phone's own first,
/// then one nobody can be named for, then another phone's.
pub fn problem_for(all: Vec<DeviceProblem>, chosen: &[&str]) -> Option<DeviceProblem> {
    let owner = |p: &DeviceProblem| match &p.serial {
        Some(serial) if chosen.iter().any(|c| c.eq_ignore_ascii_case(serial)) => Owner::Own,
        Some(_) if !chosen.is_empty() => Owner::Another,
        _ => Owner::Unknown,
    };
    let order = |whose: Owner| match whose {
        Owner::Own => 0,
        Owner::Unknown => 1,
        Owner::Another => 2,
    };
    let mut found = all.into_iter().min_by_key(|p| order(owner(p)))?;
    found.whose = owner(&found);
    Some(found)
}

#[cfg(windows)]
pub use win::{counters, list, tether_problems, way_out_mac};

#[cfg(not(windows))]
pub fn list() -> Vec<Adapter> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn way_out_mac(_a: &Adapter) -> Option<Mac> {
    None
}

#[cfg(not(windows))]
pub fn counters(_index: u32) -> Option<(u64, u64)> {
    None
}

#[cfg(not(windows))]
pub fn tether_problems() -> Vec<DeviceProblem> {
    Vec::new()
}

/// Whose network an adapter of the kind a session uses is.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// The phone's own network: the phone holds the address of this
    /// computer's way out of the adapter, and has this very adapter as a
    /// neighbour on the same network of its own.
    Phones(Adapter),
    /// A network of the kind is up, and no phone has shown the network to be
    /// its own: the phone could not be asked, or holds the address of the way
    /// out and does not have this computer on that network.
    Unchecked(Adapter),
    /// A network of the kind is up, and the phone does not hold the address
    /// of the way out: another phone's tethering, or the Wi-Fi this computer
    /// is on every day.
    Another(Adapter),
    /// No network of the kind is up.
    None,
}

/// What a phone says of its own networks, asked over adb ([`ASK`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhoneSays {
    /// The IPv4 addresses the phone holds, each with the interface the address is on.
    pub holds: Vec<(String, Ipv4Addr)>,
    /// The computers next to the phone on each of its networks, by address
    /// and hardware address. None when the phone did not say.
    pub neighbours: Option<Vec<Neighbour>>,
    /// The phone's own word on its USB port: switched to sharing the phone's
    /// connection (USB tethering is on in the phone), or not. None when the
    /// phone did not say. Whether Windows shows a network for it, and whose
    /// that network is, are other questions ([`pick`]): this one is what the
    /// page's "Turn off USB tethering" goes by, since that button switches
    /// the port of this very phone.
    pub usb_shares: Option<bool>,
}

/// One computer a phone has next to it on one of its networks.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbour {
    pub ip: Ipv4Addr,
    /// The phone's interface the neighbour is on: "rndis0", "swlan0", "wlan0".
    pub interface: String,
    pub mac: Mac,
}

/// How far a phone's own words show a network to be the phone's.
#[derive(Debug, PartialEq)]
enum Proof {
    /// The phone holds the way out's address, and has this computer's adapter next to it there.
    Own,
    /// The phone holds an address that is the way out's, and that is all.
    HoldsTheWayOut,
    /// The phone does not hold the way out's address.
    Not,
}

impl PhoneSays {
    fn proof(&self, a: &Adapter) -> Proof {
        let (Some(ipv4), Some(gateway)) = (a.ipv4, a.gateway) else { return Proof::Not };
        // The phone's interfaces that hold the way out's address: the phone is the router there.
        let routes: Vec<&str> = self.holds.iter().filter(|(_, held)| *held == gateway).map(|(on, _)| on.as_str()).collect();
        if routes.is_empty() {
            return Proof::Not;
        }
        let next_to_the_phone = |mac: Mac| {
            self.neighbours.as_ref().is_some_and(|all| all.iter().any(|n| n.ip == ipv4 && n.mac == mac && routes.contains(&n.interface.as_str())))
        };
        if a.mac.is_some_and(next_to_the_phone) {
            Proof::Own
        } else {
            Proof::HoldsTheWayOut
        }
    }
}

/// The adapter of `kind` that is the phone's own network.
///
/// A phone that shares its connection is the router of the network it makes:
/// this computer's way out of that network (the adapter's gateway) is an
/// address the phone itself holds, on its tethering or hotspot interface. An
/// address alone proves little, though: private addresses repeat. Every old
/// Android hotspot is 192.168.43.1, a phone may hold the same address on a
/// network that has nothing to do with this computer, and a router somewhere
/// may happen to have the address a phone's tethering has. So the phone is
/// asked for the other half as well: the computers next to it on that very
/// network. The phone's own network is the one where the phone holds the way
/// out's address **and** has this computer's adapter, by its address and its
/// hardware address, as a neighbour on the same interface. A hardware address
/// is the adapter's own, and the phone learns it from the adapter itself: no
/// other network gives the phone that pair.
///
/// With `phone` none (no adb link to ask over) nothing can be told, and the
/// answer says so. A phone that holds the address and does not show the
/// neighbour (an older phone that will not say who is next to it, or the
/// address is the same by chance) has shown nothing either: the network is
/// not called the phone's, and not called another's.
pub fn pick(all: &[Adapter], kind: Kind, phone: Option<&PhoneSays>) -> Pick {
    let mut up = all.iter().filter(|a| a.kind == kind && a.up && a.ipv4.is_some());
    let Some(phone) = phone else {
        return up.next().map_or(Pick::None, |a| Pick::Unchecked(a.clone()));
    };
    let (mut unshown, mut another) = (None, None);
    for a in up {
        match phone.proof(a) {
            Proof::Own => return Pick::Phones(a.clone()),
            Proof::HoldsTheWayOut => {
                unshown.get_or_insert(a);
            }
            Proof::Not => {
                another.get_or_insert(a);
            }
        }
    }
    match (unshown, another) {
        (Some(a), _) => Pick::Unchecked(a.clone()),
        (None, Some(a)) => Pick::Another(a.clone()),
        (None, None) => Pick::None,
    }
}

/// How a USB tethering adapter was shown to be the phone's own ([`own_usb_tether`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The phone has this computer's adapter next to it, by the adapter's
    /// address and hardware address, on the network where the phone holds
    /// the adapter's way out.
    Neighbour,
    /// The phone holds the adapter's way out, and Windows has the adapter's
    /// device as part of the phone (the phone's serial number in Windows'
    /// tree of devices). For a phone that will not say who is next to it.
    Device,
}

/// This computer's adapter of a phone's USB tethering, for "Every program".
#[derive(Debug, Clone, PartialEq)]
pub enum Own {
    /// The phone's own adapter, and how that was shown.
    Found(Adapter, How),
    /// No USB tethering adapter is up with an address and a way out.
    NoneUp,
    /// Such adapters are up, and nothing shows one of them, and one only, to
    /// be this phone's.
    NotShown,
}

/// The adapter of the phone `serial`'s own USB tethering, for "Every program".
///
/// Every program's traffic goes where this adapter leads, so the adapter must
/// be the chosen phone's, never another phone's that shares its connection
/// with this computer at the same time. Private addresses repeat (two phones
/// may share at the very same addresses), so the address of the way out is
/// not enough, and neither is being the only adapter up. An adapter is the
/// phone's own where the phone holds the adapter's way out AND one more thing
/// only the phone's own adapter has:
///
/// - the phone has this very adapter next to it there, by the adapter's
///   address and hardware address ([`pick`]'s proof), or
/// - Windows has the adapter's device as part of the phone: the phone's
///   serial number in Windows' tree of devices (`device_serial`)
///
/// An adapter whose device Windows has as part of another phone is never
/// the phone's. Where two adapters are shown alike, neither is taken: that is
/// nobody's to guess. With `phone` none (the phone did not answer) nothing is
/// shown.
pub fn own_usb_tether(all: &[Adapter], phone: Option<&PhoneSays>, serial: &str) -> Own {
    let up: Vec<&Adapter> = all.iter().filter(|a| a.kind == Kind::UsbTether && a.up && a.ipv4.is_some() && a.gateway.is_some()).collect();
    if up.is_empty() {
        return Own::NoneUp;
    }
    let Some(phone) = phone else { return Own::NotShown };
    // Windows' word on whose the adapter's device is: this phone's (true),
    // another phone's (false), or nobody named (none).
    let device = |a: &Adapter| a.device_serial.as_deref().map(|s| s.eq_ignore_ascii_case(serial));
    let one = |found: Vec<&Adapter>, how: How| match found.as_slice() {
        [a] => Own::Found((*a).clone(), how),
        _ => Own::NotShown,
    };
    // The phone has this very adapter next to it: the stronger word, asked first.
    let next_to_the_phone: Vec<&Adapter> = up.iter().copied().filter(|a| device(a) != Some(false) && phone.proof(a) == Proof::Own).collect();
    if !next_to_the_phone.is_empty() {
        return one(next_to_the_phone, How::Neighbour);
    }
    // The phone is the way out, and Windows has the device as the phone's.
    let the_phones_device: Vec<&Adapter> =
        up.iter().copied().filter(|a| device(a) == Some(true) && phone.proof(a) == Proof::HoldsTheWayOut).collect();
    one(the_phones_device, How::Device)
}

/// What a phone is asked, in one go over adb: the addresses it holds, the
/// computers next to it, and what its USB port does. Before the second the
/// phone tries each of `reach` (this computer's addresses on the networks in
/// question) once, so a computer that has only just joined is in the phone's
/// list already, and one that has left is on its way out of it. The try is a
/// ping this computer need not answer: finding the computer on the network is
/// what counts. The third is the port's functions as Android itself names
/// them ("rndis,adb" while USB tethering is on, "mtp,adb" otherwise): a
/// property read, answered at once.
pub fn ask(reach: &[Ipv4Addr]) -> String {
    let tries: String = reach.iter().take(3).map(|ip| format!("ping -c 1 -W 1 {ip} >/dev/null 2>&1; ")).collect();
    format!("ip -4 -o addr show; echo '{NEIGHBOURS}'; {tries}ip -4 neigh show; echo '{USB}'; getprop sys.usb.state")
}

/// The lines between the parts of a phone's answer.
const NEIGHBOURS: &str = "#neighbours";
const USB: &str = "#usb";

/// Whether an interface of the phone's is a network over the phone's USB
/// port: "rndis0" on most phones, "usb0" on older ones, "ncm0" where Android
/// shares over NCM.
fn over_the_usb_port(interface: &str) -> bool {
    ["rndis", "usb", "ncm"].iter().any(|kind| {
        interface.strip_prefix(kind).is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// What a USB port does, from its functions as Android names them:
/// "rndis,adb" and "ncm,adb" share the phone's connection, "mtp,adb" and
/// "sec_charging,adb" do not. None for anything that is not such a list (no
/// answer, an error's words): the phone did not say.
fn usb_functions_share(said: &str) -> Option<bool> {
    let functions = said.lines().map(str::trim).find(|line| !line.is_empty())?;
    let a_name = |f: &str| !f.is_empty() && f.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !functions.split(',').all(a_name) {
        return None;
    }
    Some(functions.split(',').any(|f| f.contains("rndis") || f.contains("ncm")))
}

/// A phone's answer to [`ask`]. None when the answer has no address in it at
/// all: the phone did not say.
///
/// The first part is one line an address, "24: rndis0    inet
/// 10.106.179.216/24 brd …". The second is one line a neighbour,
/// "10.106.179.62 dev rndis0 lladdr d2:eb:19:54:6d:a7 REACHABLE": one the
/// phone looked for and did not find (FAILED, INCOMPLETE) has no hardware
/// address or is not there any more, and is no neighbour. A second part that
/// is anything else (a phone that will not say) is no answer to that part.
/// The third is the USB port's functions, one line. A network of the phone's
/// own over the port, with an address, says the port shares whatever the
/// functions are called on that phone.
pub fn phone_says(answer: &str) -> Option<PhoneSays> {
    let (answer, usb) = match answer.split_once(USB) {
        Some((before, after)) => (before, Some(after)),
        None => (answer, None),
    };
    let mut halves = answer.splitn(2, NEIGHBOURS);
    let holds: Vec<(String, Ipv4Addr)> = halves
        .next()?
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            words.next()?;
            // "rndis0", and "wlan0@if5" is "wlan0" where the neighbours are listed.
            let on = words.next()?.trim_end_matches(':').split('@').next()?.to_string();
            let mut words = words.skip_while(|w| *w != "inet");
            words.next()?;
            Some((on, words.next()?.split('/').next()?.parse::<Ipv4Addr>().ok()?))
        })
        .collect();
    if holds.is_empty() {
        return None;
    }
    let neighbours = halves.next().and_then(|half| {
        let mut all = Vec::new();
        for line in half.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let words: Vec<&str> = line.split_whitespace().collect();
            // Every line begins with an address: anything else is the phone not answering.
            let ip = words.first()?.parse::<Ipv4Addr>().ok()?;
            let word_after = |name: &str| words.iter().position(|w| *w == name).and_then(|i| words.get(i + 1)).copied();
            let found = !words.iter().any(|w| matches!(*w, "FAILED" | "INCOMPLETE"));
            if let (true, Some(on), Some(mac)) = (found, word_after("dev"), word_after("lladdr").and_then(mac_in)) {
                all.push(Neighbour { ip, interface: on.to_string(), mac });
            }
        }
        Some(all)
    });
    // The phone's address for itself is every computer's, this one's too.
    let holds: Vec<(String, Ipv4Addr)> = holds.into_iter().filter(|(_, a)| !a.is_loopback()).collect();
    let usb_shares = if holds.iter().any(|(on, _)| over_the_usb_port(on)) { Some(true) } else { usb.and_then(usb_functions_share) };
    Some(PhoneSays { holds, neighbours, usb_shares })
}

/// A hardware address as text: "d2:eb:19:54:6d:a7". None for anything else, and for all zeros.
fn mac_in(text: &str) -> Option<Mac> {
    let mut mac = [0u8; 6];
    let mut parts = text.split(':');
    for byte in &mut mac {
        let part = parts.next()?;
        if part.len() != 2 {
            return None;
        }
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    (parts.next().is_none() && mac != [0; 6]).then_some(mac)
}

#[cfg(windows)]
mod win {
    use std::net::Ipv4Addr;

    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GetIfEntry2, SendARP, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR, SOCKADDR_IN};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_Status, CM_Get_Device_IDW, CM_Get_Parent, CM_Locate_DevNodeW, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
        DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_HAS_PROBLEM, SPDRP_COMPATIBLEIDS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME,
        SPDRP_HARDWAREID, SP_DEVINFO_DATA,
    };
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

    use super::{looks_like_usb_tether, owner_in, Adapter, DeviceProblem, Kind, Mac, Owner};

    /// A device's text property: a name, or a list of IDs joined by spaces.
    fn property(set: isize, info: &SP_DEVINFO_DATA, which: u32) -> String {
        let mut buf = vec![0u16; 1024];
        let mut kind = 0u32;
        let mut need = 0u32;
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set,
                info,
                which,
                &mut kind,
                buf.as_mut_ptr().cast(),
                (buf.len() * 2) as u32,
                &mut need,
            )
        };
        if ok == 0 {
            return String::new();
        }
        let n = (need as usize / 2).min(buf.len());
        String::from_utf16_lossy(&buf[..n])
            .split('\0')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A USB device that is a phone's tethering network, by its name or by the
    /// interface class it offers: RNDIS (E0/01/03) or NCM (02/0D).
    fn is_tether_device(name: &str, ids: &str) -> bool {
        let ids = ids.to_ascii_lowercase();
        looks_like_usb_tether(name)
            || ids.contains("class_e0&subclass_01&prot_03")
            || ids.contains("class_02&subclass_0d")
            || ids.contains("ms_comp_rndis")
            || ids.contains("&rndis")
    }

    #[cfg(test)]
    pub fn is_tether_device_for_test(name: &str, ids: &str) -> bool {
        is_tether_device(name, ids)
    }

    /// A device's ID as Windows writes it: "USB\VID_04E8&PID_6864&RNDIS\6&24F1B3AB&0&0000".
    fn device_id(device: u32) -> Option<String> {
        let mut buf = [0u16; 512];
        let cr = unsafe { CM_Get_Device_IDW(device, buf.as_mut_ptr(), buf.len() as u32, 0) };
        (cr == CR_SUCCESS).then(|| wide_str(buf.as_ptr()))
    }

    /// The serial number of the phone a device is part of, from Windows' own
    /// tree of devices: the device's ID and the ID of the device above it.
    fn owner_serial(device: u32) -> Option<String> {
        let id = device_id(device)?;
        let mut parent = 0u32;
        let above = (unsafe { CM_Get_Parent(&mut parent, device, 0) } == CR_SUCCESS).then(|| device_id(parent)).flatten();
        owner_in(&id, above.as_deref())
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The serial number of the phone a network adapter's device is part of.
    /// The adapter's own name (a GUID, "{619A427D-…}") leads to its device in
    /// Windows' network settings, which every user may read
    /// (`…\Control\Network\{4D36E972-…}\<GUID>\Connection`, `PnPInstanceId`:
    /// "USB\VID_2717&PID_FF88&MI_00\6&4328d0&0&0000"), and the device to the
    /// phone in Windows' tree of devices ([`owner_serial`]). None for an
    /// adapter that is no device of a phone's, and wherever Windows does not say.
    fn device_serial_of(adapter_name: *const u8) -> Option<String> {
        if adapter_name.is_null() {
            return None;
        }
        let guid = unsafe { std::ffi::CStr::from_ptr(adapter_name.cast()) }.to_str().ok()?;
        // A GUID and nothing else goes into the settings' path.
        let a_guid = guid.len() == 38
            && guid.starts_with('{')
            && guid.ends_with('}')
            && guid[1..37].bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        if !a_guid {
            return None;
        }
        let key = wide(&format!(r"SYSTEM\CurrentControlSet\Control\Network\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\{guid}\Connection"));
        let value = wide("PnPInstanceId");
        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let rc = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size)
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let id = wide_str(buf.as_ptr());
        let mut node = 0u32;
        if unsafe { CM_Locate_DevNodeW(&mut node, wide(&id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        owner_serial(node)
    }

    /// Every tethering device Windows has and cannot use, each with the
    /// serial number of the phone the device is part of, where Windows has it.
    pub fn tether_problems() -> Vec<DeviceProblem> {
        let enumerator: Vec<u16> = "USB".encode_utf16().chain(std::iter::once(0)).collect();
        let set = unsafe {
            SetupDiGetClassDevsW(std::ptr::null(), enumerator.as_ptr(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES)
        };
        if set == -1 || set == 0 {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut i = 0u32;
        loop {
            let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if unsafe { SetupDiEnumDeviceInfo(set, i, &mut info) } == 0 {
                break;
            }
            i += 1;
            let mut name = property(set, &info, SPDRP_FRIENDLYNAME);
            if name.is_empty() {
                name = property(set, &info, SPDRP_DEVICEDESC);
            }
            let ids = format!("{} {}", property(set, &info, SPDRP_HARDWAREID), property(set, &info, SPDRP_COMPATIBLEIDS));
            if !is_tether_device(&name, &ids) {
                continue;
            }
            let (mut status, mut problem) = (0u32, 0u32);
            let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) };
            if cr == CR_SUCCESS && (status & DN_HAS_PROBLEM != 0 || problem != 0) && problem != 0 {
                found.push(DeviceProblem {
                    name: if name.is_empty() { "RNDIS".into() } else { name },
                    code: problem,
                    serial: owner_serial(info.DevInst),
                    whose: Owner::Unknown,
                });
            }
        }
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        found
    }

    fn wide_str(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        unsafe {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    }

    fn ipv4_of(sa: *const SOCKADDR) -> Option<Ipv4Addr> {
        if sa.is_null() {
            return None;
        }
        unsafe {
            if (*sa).sa_family != AF_INET {
                return None;
            }
            let sin = &*(sa as *const SOCKADDR_IN);
            Some(Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr)))
        }
    }

    pub fn list() -> Vec<Adapter> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..4 {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let rc = unsafe {
                GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size)
            };
            if rc == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if rc != NO_ERROR {
                return Vec::new();
            }
            break;
        }
        let mut out = Vec::new();
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = unsafe { &*p };
            let description = wide_str(a.Description);
            let name = wide_str(a.FriendlyName);
            // Wi-Fi Direct's virtual adapters are Wi-Fi to the system and never the hotspot's.
            let kind = if a.IfType == IF_TYPE_IEEE80211 && !description.to_ascii_lowercase().contains("wi-fi direct") {
                Kind::Wifi
            } else if looks_like_usb_tether(&description) {
                Kind::UsbTether
            } else {
                Kind::Other
            };
            let mut ipv4 = None;
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let ua = unsafe { &*u };
                if let Some(ip) = ipv4_of(ua.Address.lpSockaddr) {
                    if !ip.is_link_local() {
                        ipv4 = Some(ip);
                        break;
                    }
                }
                u = ua.Next;
            }
            let mut gateway = None;
            let mut g = a.FirstGatewayAddress;
            while !g.is_null() {
                let ga = unsafe { &*g };
                if let Some(ip) = ipv4_of(ga.Address.lpSockaddr) {
                    gateway = Some(ip);
                    break;
                }
                g = ga.Next;
            }
            // The address the adapter sends from now: a Wi-Fi adapter's random one, where Windows uses one.
            let mac: Option<Mac> = (a.PhysicalAddressLength == 6)
                .then(|| [0, 1, 2, 3, 4, 5].map(|i| a.PhysicalAddress[i]))
                .filter(|mac| *mac != [0; 6]);
            // Whose device a USB tethering adapter is, for "Every program": asked
            // of those alone, since the look goes through Windows' device tree.
            let device_serial = if kind == Kind::UsbTether { device_serial_of(a.AdapterName) } else { None };
            out.push(Adapter {
                index: unsafe { a.Anonymous1.Anonymous.IfIndex },
                name,
                description,
                kind,
                up: a.OperStatus == IfOperStatusUp,
                ipv4,
                gateway,
                mac,
                gateway_mac: None,
                device_serial,
            });
            p = a.Next;
        }
        out
    }

    /// The hardware address of the way out of `a`, as this computer has it
    /// now: Windows' own answer for the adapter's network, from what it has
    /// learned there or by asking the network once. A second or two when
    /// nothing answers at the address. None for an adapter with no way out,
    /// and when nothing answered.
    ///
    /// Windows forgets what it learned on a network when the adapter leaves
    /// it, so after a move to another network the answer is that network's.
    pub fn way_out_mac(a: &Adapter) -> Option<Mac> {
        let (ipv4, gateway) = (a.ipv4?, a.gateway?);
        let mut mac = [0u8; 8];
        let mut len = mac.len() as u32;
        // Both addresses as the network writes them, the first number first.
        let rc = unsafe {
            SendARP(u32::from_ne_bytes(gateway.octets()), u32::from_ne_bytes(ipv4.octets()), mac.as_mut_ptr().cast(), &mut len)
        };
        let found: Mac = [0, 1, 2, 3, 4, 5].map(|i| mac[i]);
        (rc == NO_ERROR && len == 6 && found != [0; 6]).then_some(found)
    }

    /// Bytes received and sent by the adapter since it came up.
    pub fn counters(index: u32) -> Option<(u64, u64)> {
        let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
        row.InterfaceIndex = index;
        if unsafe { GetIfEntry2(&mut row) } != NO_ERROR {
            return None;
        }
        Some((row.InOctets, row.OutOctets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn tethering_devices_are_known_by_name_or_interface_class() {
        assert!(win::is_tether_device_for_test("SAMSUNG Mobile USB Remote NDIS Network Device", ""));
        assert!(win::is_tether_device_for_test("", "USB\\VID_04E8&PID_6864&RNDIS USB\\Class_E0&SubClass_01&Prot_03"));
        assert!(win::is_tether_device_for_test("", "USB\\Class_02&SubClass_0D&Prot_00"));
        assert!(!win::is_tether_device_for_test("USB Mass Storage Device", "USB\\Class_08&SubClass_06&Prot_50"));
        // Whatever this computer has plugged in, asking never fails.
        let _ = tether_problems();
    }

    /// Whose a tethering device is, from Windows' own IDs. The first pair is
    /// the Galaxy A13's as read on the test computer on 2026-11-25, with USB
    /// tethering on: the tethering network is one function of the phone, and
    /// the phone itself, with its serial number, is the device above.
    #[test]
    fn a_tethering_device_is_traced_to_its_phone_by_the_serial_number() {
        let own = |id: &str, above: Option<&str>| owner_in(id, above);
        assert_eq!(
            own(r"USB\VID_04E8&PID_6864&RNDIS\6&24F1B3AB&0&0000", Some(r"USB\VID_04E8&PID_6864\R58T51N3G2X")).as_deref(),
            Some("R58T51N3G2X")
        );
        // The same with Windows' own name for a function, and IDs in small letters.
        assert_eq!(own(r"USB\VID_18D1&PID_4EE4&MI_00\7&2a6d0e1b&0&0000", Some(r"usb\vid_18d1&pid_4ee4\0A1B2C3D4E5F")).as_deref(), Some("0A1B2C3D4E5F"));
        // A phone that offers the tethering network alone is the device itself.
        assert_eq!(own(r"USB\VID_0E8D&PID_2004\0123456789ABCDEF", Some(r"USB\ROOT_HUB30\4&24f1d31e&0&0")).as_deref(), Some("0123456789ABCDEF"));
        // A phone that names no serial number: Windows makes the last part up, and nobody can be named.
        assert_eq!(own(r"USB\VID_18D1&PID_4EE4&MI_00\7&2a6d0e1b&0&0000", Some(r"USB\VID_18D1&PID_4EE4\5&2f2a3b4&0&3")), None);
        assert_eq!(own(r"USB\VID_18D1&PID_4EE4\5&2f2a3b4&0&3", Some(r"USB\ROOT_HUB30\4&24f1d31e&0&0")), None);
        // A hub with a serial number of its own above such a phone is not the phone.
        assert_eq!(own(r"USB\VID_18D1&PID_4EE4\5&2f2a3b4&0&3", Some(r"USB\VID_05E3&PID_0610\HUB0001")), None);
        assert_eq!(own(r"USB\VID_18D1&PID_4EE4&MI_00\7&2a6d0e1b&0&0000", Some(r"USB\VID_05E3&PID_0610\HUB0001")), None);
        // A model number that only begins the same is another device.
        assert_eq!(own(r"USB\VID_18D1&PID_4EE40&MI_00\7&2a6d0e1b&0&0000", Some(r"USB\VID_18D1&PID_4EE4\0A1B2C3D4E5F")), None);
        // Nothing above, and things that are no USB device.
        assert_eq!(own(r"USB\VID_04E8&PID_6864&RNDIS\6&24F1B3AB&0&0000", None), None);
        assert_eq!(own(r"ROOT\NET\0000", Some(r"HTREE\ROOT\0")), None);
        assert_eq!(own("", None), None);
        assert_eq!(serial_in(r"USB\VID_04E8&PID_6864\R58T51N3G2X"), Some("R58T51N3G2X"));
        assert_eq!(serial_in(r"USB\VID_04E8&PID_6864\R58T51N3G2X\more"), None);
        assert_eq!(serial_in(r"USB\VID_04E8&PID_6864\"), None);
    }

    /// Which device with a problem the page is told of, and whose the device
    /// is for the phone chosen in the app.
    #[test]
    fn a_device_with_a_problem_is_said_to_be_the_chosen_phones_only_by_its_serial_number() {
        let device = |name: &str, serial: Option<&str>| DeviceProblem { name: name.into(), code: 22, serial: serial.map(str::to_string), whose: Owner::Unknown };
        let told = |all: Vec<DeviceProblem>, chosen: &[&str]| problem_for(all, chosen).map(|p| (p.name, p.whose));
        let a13 = || device("the A13's", Some("R58T51N3G2X"));
        let nameless = || device("a phone's with no serial number", None);
        // The chosen phone's own device, by the phone's adb serial or its own serial number, whatever the letters' case.
        assert_eq!(told(vec![a13()], &["R58T51N3G2X"]), Some(("the A13's".into(), Owner::Own)));
        assert_eq!(told(vec![a13()], &["adb-RFCY-xyz._adb-tls-connect._tcp", "r58t51n3g2x"]), Some(("the A13's".into(), Owner::Own)));
        // Another phone is chosen: the device is said to be another phone's.
        assert_eq!(told(vec![a13()], &["RFCY10FRKBK"]), Some(("the A13's".into(), Owner::Another)));
        // Nobody can be named for the device, or no phone is chosen to compare with: not known.
        assert_eq!(told(vec![nameless()], &["RFCY10FRKBK"]), Some(("a phone's with no serial number".into(), Owner::Unknown)));
        assert_eq!(told(vec![a13()], &[]), Some(("the A13's".into(), Owner::Unknown)));
        // With several devices: the chosen phone's own first, then one nobody can be named for, then another phone's.
        let s25 = || device("the S25's", Some("RFCY10FRKBK"));
        assert_eq!(told(vec![a13(), nameless(), s25()], &["RFCY10FRKBK"]), Some(("the S25's".into(), Owner::Own)));
        assert_eq!(told(vec![a13(), nameless()], &["RFCY10FRKBK"]), Some(("a phone's with no serial number".into(), Owner::Unknown)));
        assert_eq!(told(vec![a13(), device("a third phone's", Some("ZY22ABCDEF"))], &["RFCY10FRKBK"]), Some(("the A13's".into(), Owner::Another)));
        assert_eq!(told(vec![], &["RFCY10FRKBK"]), None);
    }

    #[test]
    fn tethering_adapters_are_known_by_their_device() {
        assert!(looks_like_usb_tether("Remote NDIS based Internet Sharing Device"));
        assert!(looks_like_usb_tether("SAMSUNG Mobile USB Remote NDIS Network Device"));
        assert!(looks_like_usb_tether("UsbNcm Host Device"));
        assert!(!looks_like_usb_tether("Intel(R) Wi-Fi 6E AX211 160MHz"));
        assert!(!looks_like_usb_tether("Realtek PCIe GbE Family Controller"));
    }

    /// This computer's adapters in the tests, by their hardware addresses (made up).
    const PC_USB: Mac = [0x02, 0x00, 0x5e, 0x10, 0x00, 0x3e];
    const PC_WIFI: Mac = [0x02, 0x00, 0x5e, 0x10, 0x00, 0x22];

    fn adapter(name: &str, kind: Kind, ipv4: [u8; 4], gateway: Option<[u8; 4]>, mac: Mac) -> Adapter {
        Adapter {
            index: name.len() as u32,
            name: name.into(),
            description: String::new(),
            kind,
            up: true,
            ipv4: Some(Ipv4Addr::from(ipv4)),
            gateway: gateway.map(Ipv4Addr::from),
            mac: Some(mac),
            gateway_mac: None,
            device_serial: None,
        }
    }

    /// This computer as it was on 2026-11-25 with the Galaxy S25 Ultra's USB tethering on: the
    /// everyday Wi-Fi, and the phone's network over the cable.
    fn home_wifi() -> Adapter {
        adapter("Wi-Fi", Kind::Wifi, [192, 168, 2, 34], Some([192, 168, 2, 254]), PC_WIFI)
    }

    fn s25s_tethering() -> Adapter {
        adapter("Ethernet 4", Kind::UsbTether, [10, 106, 179, 62], Some([10, 106, 179, 216]), PC_USB)
    }

    /// What the two test phones answered that day, word for word but for the hardware
    /// addresses, which are made up here: the S25 with its USB tethering on this computer
    /// (and on the same Wi-Fi as the computer), and a Galaxy A13 on that Wi-Fi with no
    /// tethering, its lines ended the way adb ends them on Windows.
    const S25_TETHERING: &str = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\n\
44: wlan0    inet 192.168.2.25/24 brd 192.168.2.255 scope global dynamic wlan0\\       valid_lft 54656sec preferred_lft 54656sec\n\
67: rndis0    inet 10.106.179.216/24 brd 10.106.179.255 scope global rndis0\\       valid_lft forever preferred_lft forever\n\
#neighbours\n\
192.168.2.43 dev wlan0 lladdr 02:00:5e:10:00:2b REACHABLE\n\
192.168.2.254 dev wlan0 lladdr 02:00:5e:10:00:fe REACHABLE\n\
10.106.179.62 dev rndis0 lladdr 02:00:5e:10:00:3e REACHABLE\n\
192.168.2.34 dev wlan0 lladdr 02:00:5e:10:00:22 STALE\n";
    const A13: &str = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\r\n\
12: wlan0    inet 192.168.2.10/24 brd 192.168.2.255 scope global dynamic wlan0\\       valid_lft 80000sec preferred_lft 80000sec\r\n\
#neighbours\r\n\
192.168.2.254 dev wlan0 lladdr 02:00:5e:10:00:fe STALE\r\n\
192.168.2.34 dev wlan0 lladdr 02:00:5e:10:00:22 STALE\r\n";

    fn says(answer: &str) -> PhoneSays {
        phone_says(answer).expect("the phone's answer has an address in it")
    }

    /// A phone that holds `address` on `interface` and has `neighbours` next to it.
    fn a_phone(interface: &str, address: [u8; 4], neighbours: &[(&str, [u8; 4], Mac)]) -> PhoneSays {
        PhoneSays {
            holds: vec![("wlan0".into(), Ipv4Addr::new(10, 44, 0, 3)), (interface.into(), Ipv4Addr::from(address))],
            neighbours: Some(
                neighbours
                    .iter()
                    .map(|(on, ip, mac)| Neighbour { ip: Ipv4Addr::from(*ip), interface: on.to_string(), mac: *mac })
                    .collect(),
            ),
            usb_shares: None,
        }
    }

    #[test]
    fn a_phones_answer_gives_what_the_phone_holds_and_who_is_next_to_it() {
        let s25 = says(S25_TETHERING);
        assert_eq!(
            s25.holds,
            [("wlan0".to_string(), Ipv4Addr::new(192, 168, 2, 25)), ("rndis0".to_string(), Ipv4Addr::new(10, 106, 179, 216))]
        );
        let next = s25.neighbours.expect("the phone said who is next to it");
        assert_eq!(next.len(), 4);
        assert_eq!(next[2], Neighbour { ip: Ipv4Addr::new(10, 106, 179, 62), interface: "rndis0".into(), mac: PC_USB });
        let a13 = says(A13);
        assert_eq!(a13.holds, [("wlan0".to_string(), Ipv4Addr::new(192, 168, 2, 10))]);
        assert_eq!(a13.neighbours.as_ref().map(Vec::len), Some(2), "{a13:?}");
        // A phone with no network of its own said so, and one with nobody next to it too.
        assert_eq!(
            phone_says("1: lo    inet 127.0.0.1/8 scope host lo\n#neighbours\n"),
            Some(PhoneSays { holds: vec![], neighbours: Some(vec![]), usb_shares: None })
        );
        // No address in the answer at all: the phone did not say.
        for no_answer in ["", "error: device offline", "/system/bin/sh: ip: inaccessible or not found", "#neighbours\n10.0.0.2 dev wlan0 lladdr 02:00:5e:10:00:2b REACHABLE"] {
            assert_eq!(phone_says(no_answer), None, "{no_answer:?}");
        }
    }

    #[test]
    fn a_computer_the_phone_looked_for_and_did_not_find_is_no_neighbour() {
        let said = says(
            "67: rndis0    inet 10.106.179.216/24 brd 10.106.179.255 scope global rndis0\n#neighbours\n\
10.106.179.62 dev rndis0  FAILED\n\
10.106.179.63 dev rndis0  INCOMPLETE\n\
10.106.179.64 dev rndis0 lladdr 02:00:5e:10:00:3e FAILED\n\
10.106.179.65 dev rndis0 lladdr 00:00:00:00:00:00 STALE\n\
10.106.179.66 dev rndis0 lladdr 02:00:5e:10 STALE\n\
10.106.179.67 dev rndis0 lladdr 02:00:5e:10:00:3e DELAY\n\
10.106.179.68 dev rndis0 lladdr 02:00:5e:10:00:3e PROBE\n",
        );
        let found: Vec<u8> = said.neighbours.unwrap().iter().map(|n| n.ip.octets()[3]).collect();
        assert_eq!(found, [67, 68], "only the two the phone has a hardware address for and has not given up on");
    }

    /// Android does not let every command through on every version: a phone
    /// that will not say who is next to it has still said what it holds.
    #[test]
    fn a_phone_that_does_not_say_who_is_next_to_it_has_said_what_it_holds() {
        let addresses = "67: rndis0    inet 10.106.179.216/24 brd 10.106.179.255 scope global rndis0\n";
        for second_half in [
            // The phone refused, as it refuses `ip link` to the shell on Android 12 and 17.
            Some("request send failed: Permission denied\n"),
            Some("/system/bin/sh: ip: inaccessible or not found\n"),
            // An answer cut short before the second half.
            None,
        ] {
            let answer = match second_half {
                Some(half) => format!("{addresses}#neighbours\n{half}"),
                None => addresses.to_string(),
            };
            let said = says(&answer);
            assert_eq!(said.holds.len(), 1, "{answer:?}");
            assert_eq!(said.neighbours, None, "{answer:?}");
            // And such a phone has shown nothing about a network: not the phone's, and not another's.
            assert_eq!(pick(&[s25s_tethering()], Kind::UsbTether, Some(&said)), Pick::Unchecked(s25s_tethering()), "{answer:?}");
        }
    }

    #[test]
    fn the_phone_is_asked_for_every_part_and_tries_this_computer_first() {
        let asked = ask(&[Ipv4Addr::new(10, 106, 179, 62)]);
        assert_eq!(
            asked,
            "ip -4 -o addr show; echo '#neighbours'; ping -c 1 -W 1 10.106.179.62 >/dev/null 2>&1; ip -4 neigh show; echo '#usb'; getprop sys.usb.state"
        );
        assert_eq!(ask(&[]), "ip -4 -o addr show; echo '#neighbours'; ip -4 neigh show; echo '#usb'; getprop sys.usb.state");
        let many: Vec<Ipv4Addr> = (1..=9).map(|n| Ipv4Addr::new(10, 0, 0, n)).collect();
        assert_eq!(ask(&many).matches("ping").count(), 3, "a few tries at most, each takes the phone a second");
    }

    /// The phone's own word on its USB port, from the port's functions as
    /// Android names them. The Galaxy A13 (Android 12) said "mtp,adb" with
    /// USB tethering off and "rndis,adb" with it on, the Galaxy S25 Ultra
    /// (Android 17) "sec_charging,adb" with it off: read from the phones on
    /// 2026-11-25. Lines end the way adb ends them on Windows.
    #[test]
    fn a_phone_says_what_its_usb_port_does() {
        let wifi_only = "1: lo    inet 127.0.0.1/8 scope host lo\r\n12: wlan0    inet 192.168.2.10/24 brd 192.168.2.255 scope global dynamic wlan0\r\n#neighbours\r\n192.168.2.254 dev wlan0 lladdr 02:00:5e:10:00:fe STALE\r\n";
        let usb = |functions: &str| says(&format!("{wifi_only}#usb\r\n{functions}\r\n")).usb_shares;
        assert_eq!(usb("mtp,adb"), Some(false), "the A13 with USB tethering off");
        assert_eq!(usb("rndis,adb"), Some(true), "the A13 with USB tethering on");
        assert_eq!(usb("sec_charging,adb"), Some(false), "the S25 with USB tethering off");
        assert_eq!(usb("ncm,adb"), Some(true), "Android's other way of sharing over the cable");
        assert_eq!(usb("rndis"), Some(true));
        assert_eq!(usb("rndis,acm,dm,adb"), Some(true));
        assert_eq!(usb("adb"), Some(false));
        assert_eq!(usb("none"), Some(false));
        // Not a list of functions: the phone did not say.
        assert_eq!(usb(""), None, "a phone that names no functions");
        assert_eq!(usb("/system/bin/sh: getprop: inaccessible or not found"), None);
        assert_eq!(usb("error: closed"), None);
        assert_eq!(says(wifi_only).usb_shares, None, "an answer cut short before the port");
        // The other parts of the answer are read as before, with the port behind them.
        let whole = says(&format!("{wifi_only}#usb\r\nmtp,adb\r\n"));
        assert_eq!(whole.holds, [("wlan0".to_string(), Ipv4Addr::new(192, 168, 2, 10))]);
        assert_eq!(whole.neighbours.as_ref().map(Vec::len), Some(1));
        assert_eq!(says(&format!("{S25_TETHERING}#usb\nrndis,adb\n")).neighbours.map(|n| n.len()), Some(4));
    }

    /// A network of the phone's own over its USB port, with an address,
    /// says the port shares, whatever the port's functions are called on
    /// that phone and whether the phone names them at all.
    #[test]
    fn a_network_over_the_phones_usb_port_says_the_port_shares() {
        assert_eq!(says(S25_TETHERING).usb_shares, Some(true), "rndis0 with an address, and nothing said of the functions");
        assert_eq!(says(&format!("{S25_TETHERING}#usb\nsome_other_name,adb\n")).usb_shares, Some(true));
        assert_eq!(says(A13).usb_shares, None, "no such network, and nothing said of the functions");
        for (interface, shares) in [
            ("rndis0", true),
            ("usb0", true),
            ("ncm0", true),
            ("rndis12", true),
            ("wlan0", false),
            ("swlan0", false),
            ("usb", false),
            ("rndis0x", false),
            ("rmnet_usb0", false),
            ("dummy0", false),
            ("ap0", false),
        ] {
            assert_eq!(over_the_usb_port(interface), shares, "{interface}");
            let answer = format!("5: {interface}    inet 192.168.42.129/24 brd 192.168.42.255 scope global {interface}\n#neighbours\n#usb\nmtp,adb\n");
            assert_eq!(says(&answer).usb_shares, Some(shares), "{interface}, with functions that do not share");
        }
    }

    /// The real case: the S25's USB tethering on this computer, the S25 chosen.
    #[test]
    fn the_phones_own_tethering_is_known_by_the_computer_next_to_the_phone() {
        let all = [home_wifi(), s25s_tethering()];
        assert_eq!(pick(&all, Kind::UsbTether, Some(&says(S25_TETHERING))), Pick::Phones(s25s_tethering()));
        // The Hotspot way in that moment: the Wi-Fi is the everyday one, and the S25 is on it too, as a guest.
        assert_eq!(pick(&all, Kind::Wifi, Some(&says(S25_TETHERING))), Pick::Another(home_wifi()));
    }

    /// The first audit's case, as it was run for real: the S25's USB
    /// tethering is on this computer, and the phone chosen in the app is the A13.
    #[test]
    fn another_phones_tethering_is_not_taken_for_the_phones_own() {
        let all = [home_wifi(), s25s_tethering()];
        assert_eq!(pick(&all, Kind::UsbTether, Some(&says(A13))), Pick::Another(s25s_tethering()));
        assert_eq!(pick(&all, Kind::UsbTether, Some(&says(S25_TETHERING))), Pick::Phones(s25s_tethering()));
    }

    /// The second audit's finding: private addresses repeat, and a phone may
    /// hold the address of this computer's way out on a network this computer
    /// is not on at all. Here the S25 shares over the cable (10.106.179.216
    /// on rndis0), and this computer's Wi-Fi is on some other network whose
    /// router has that very address. The Wi-Fi is not the S25's hotspot.
    #[test]
    fn an_address_the_phone_holds_on_a_network_this_computer_is_not_on_shows_nothing() {
        let twin = adapter("Wi-Fi", Kind::Wifi, [10, 106, 179, 80], Some([10, 106, 179, 216]), PC_WIFI);
        assert_eq!(
            pick(&[twin.clone(), s25s_tethering()], Kind::Wifi, Some(&says(S25_TETHERING))),
            Pick::Unchecked(twin),
            "the phone holds the address on its USB tethering, where this computer's Wi-Fi adapter is nowhere to be seen"
        );
        // Every old Android hotspot is 192.168.43.1. This computer is on one phone's, the phone
        // chosen in the app is another with its own hotspot on and nobody on it.
        let on_the_other_phones = adapter("Wi-Fi", Kind::Wifi, [192, 168, 43, 77], Some([192, 168, 43, 1]), PC_WIFI);
        let chosen = a_phone("swlan0", [192, 168, 43, 1], &[]);
        assert_eq!(
            pick(std::slice::from_ref(&on_the_other_phones), Kind::Wifi, Some(&chosen)),
            Pick::Unchecked(on_the_other_phones.clone())
        );
        // The chosen phone has a guest of its own at the same address: another computer, by its hardware address.
        let with_a_guest = a_phone("swlan0", [192, 168, 43, 1], &[("swlan0", [192, 168, 43, 77], [0x02, 0x00, 0x5e, 0x99, 0x00, 0x01])]);
        assert_eq!(
            pick(std::slice::from_ref(&on_the_other_phones), Kind::Wifi, Some(&with_a_guest)),
            Pick::Unchecked(on_the_other_phones)
        );
    }

    /// The phone knows this computer, by address and hardware address, from
    /// the Wi-Fi both are guests on, and holds the way out's address on
    /// another network of its own: still nothing. The neighbour has to be on
    /// the network the phone routes.
    #[test]
    fn a_computer_the_phone_has_on_another_of_its_networks_shows_nothing() {
        let wifi = home_wifi();
        let phone = PhoneSays {
            holds: vec![("wlan0".into(), Ipv4Addr::new(192, 168, 2, 25)), ("rndis0".into(), Ipv4Addr::new(192, 168, 2, 254))],
            neighbours: Some(vec![Neighbour { ip: Ipv4Addr::new(192, 168, 2, 34), interface: "wlan0".into(), mac: PC_WIFI }]),
            usb_shares: Some(true),
        };
        assert_eq!(pick(std::slice::from_ref(&wifi), Kind::Wifi, Some(&phone)), Pick::Unchecked(wifi));
    }

    /// Two phones sharing over two cables with the same addresses, as two old
    /// Android phones do (192.168.42.129, always): the hardware address of
    /// each adapter tells which phone has which.
    #[test]
    fn with_two_phones_tethering_each_gets_its_own_network() {
        let first = adapter("Ethernet 4", Kind::UsbTether, [192, 168, 42, 10], Some([192, 168, 42, 129]), PC_USB);
        let second_mac: Mac = [0x02, 0x00, 0x5e, 0x10, 0x00, 0x7a];
        let second = adapter("Ethernet 7", Kind::UsbTether, [192, 168, 42, 88], Some([192, 168, 42, 129]), second_mac);
        let all = [first.clone(), second.clone()];
        let one = a_phone("rndis0", [192, 168, 42, 129], &[("rndis0", [192, 168, 42, 10], PC_USB)]);
        let other = a_phone("usb0", [192, 168, 42, 129], &[("usb0", [192, 168, 42, 88], second_mac)]);
        assert_eq!(pick(&all, Kind::UsbTether, Some(&one)), Pick::Phones(first.clone()));
        assert_eq!(pick(&all, Kind::UsbTether, Some(&other)), Pick::Phones(second), "not the first adapter whose way out has an address the phone holds");
        // A third phone with the same address and neither computer next to it: not called its own, and not another's.
        let third = a_phone("rndis0", [192, 168, 42, 129], &[]);
        assert_eq!(pick(&all, Kind::UsbTether, Some(&third)), Pick::Unchecked(first));
    }

    /// The first audit's other case, as it was run for real: the Hotspot way
    /// with this computer on its everyday Wi-Fi, whose way out is the router.
    #[test]
    fn the_everyday_wifi_is_not_taken_for_the_phones_hotspot() {
        let home = home_wifi();
        assert_eq!(
            pick(std::slice::from_ref(&home), Kind::Wifi, Some(&says(A13))),
            Pick::Another(home),
            "the phone is on the same Wi-Fi, knows this computer there, and is not the Wi-Fi's router"
        );
        // On the phone's hotspot the way out is the phone, and this computer is the phone's guest.
        let hotspot = adapter("Wi-Fi", Kind::Wifi, [192, 168, 43, 77], Some([192, 168, 43, 1]), PC_WIFI);
        let sharing = a_phone("swlan0", [192, 168, 43, 1], &[("swlan0", [192, 168, 43, 77], PC_WIFI)]);
        assert_eq!(pick(std::slice::from_ref(&hotspot), Kind::Wifi, Some(&sharing)), Pick::Phones(hotspot));
    }

    #[test]
    fn a_phone_that_cannot_be_asked_leaves_the_network_unchecked() {
        let home = home_wifi();
        let nothing = PhoneSays::default();
        assert_eq!(pick(std::slice::from_ref(&home), Kind::Wifi, None), Pick::Unchecked(home.clone()));
        assert_eq!(pick(std::slice::from_ref(&home), Kind::UsbTether, None), Pick::None);
        assert_eq!(pick(&[], Kind::Wifi, Some(&nothing)), Pick::None);
        // A network that is down, or has no address yet, is no network to use.
        let mut down = home.clone();
        down.up = false;
        let mut no_address = home.clone();
        no_address.ipv4 = None;
        assert_eq!(pick(&[down, no_address], Kind::Wifi, None), Pick::None);
        // A phone that holds no address at all shares nothing.
        assert_eq!(pick(std::slice::from_ref(&home), Kind::Wifi, Some(&nothing)), Pick::Another(home.clone()));
        // An adapter whose own hardware address is not known cannot be found next to a phone.
        let mut nameless = adapter("Wi-Fi", Kind::Wifi, [192, 168, 43, 77], Some([192, 168, 43, 1]), PC_WIFI);
        nameless.mac = None;
        let sharing = a_phone("swlan0", [192, 168, 43, 1], &[("swlan0", [192, 168, 43, 77], PC_WIFI)]);
        assert_eq!(pick(std::slice::from_ref(&nameless), Kind::Wifi, Some(&sharing)), Pick::Unchecked(nameless));
    }

    // "Every program": the phone's own USB tethering (the audit of 2026-11-27).

    const PHONE: &str = "YPKRA6VS754L6XTO";
    const OTHER_PHONE: &str = "N550000000000000001";
    /// This computer's hardware addresses on the two phones' networks (made up).
    const PC_AT_THE_PHONE: Mac = [0x02, 0x00, 0x5e, 0x10, 0x01, 0x2f];
    const PC_AT_THE_OTHER: Mac = [0x02, 0x00, 0x5e, 0x10, 0x01, 0x30];

    fn usb_tether(name: &str, index: u32, ipv4: [u8; 4], gateway: [u8; 4], mac: Mac, device: Option<&str>) -> Adapter {
        Adapter { index, device_serial: device.map(str::to_string), ..adapter(name, Kind::UsbTether, ipv4, Some(gateway), mac) }
    }

    /// The chosen phone's tethering here, and another phone's at the very same addresses.
    fn phones_own(device: Option<&str>) -> Adapter {
        usb_tether("Ethernet 10", 31, [192, 168, 152, 47], [192, 168, 152, 121], PC_AT_THE_PHONE, device)
    }

    fn other_phones(device: Option<&str>) -> Adapter {
        usb_tether("Ethernet 9", 44, [192, 168, 152, 48], [192, 168, 152, 121], PC_AT_THE_OTHER, device)
    }

    /// The chosen phone sharing over its cable: it holds the way out on
    /// rndis0, and, where it says who is next to it, has this computer's
    /// adapter there.
    fn the_phone(says_neighbours: bool) -> PhoneSays {
        PhoneSays {
            holds: vec![("wlan0".into(), Ipv4Addr::new(192, 168, 2, 44)), ("rndis0".into(), Ipv4Addr::new(192, 168, 152, 121))],
            neighbours: says_neighbours
                .then(|| vec![Neighbour { ip: Ipv4Addr::new(192, 168, 152, 47), interface: "rndis0".into(), mac: PC_AT_THE_PHONE }]),
            usb_shares: Some(true),
        }
    }

    #[test]
    fn every_program_takes_the_phones_own_usb_tethering_and_nothing_else() {
        let own = |all: &[Adapter], phone: Option<&PhoneSays>| own_usb_tether(all, phone, PHONE);
        let which = |got: Own| match got {
            Own::Found(a, _) => Some(a.index),
            _ => None,
        };
        // The audit's cases first, by which adapter is taken: another phone's at the same
        // addresses, listed first, is never the one; nor is a lone adapter with nothing more to show.
        let both = [other_phones(Some(OTHER_PHONE)), phones_own(Some(PHONE))];
        assert_eq!(which(own(&both, Some(&the_phone(true)))), Some(31));
        assert_eq!(which(own(&both, Some(&the_phone(false)))), Some(31));
        assert_eq!(which(own(&[other_phones(Some(OTHER_PHONE))], Some(&the_phone(true)))), None);
        assert_eq!(which(own(&[phones_own(Some(PHONE))], None)), None, "a lone adapter while the phone did not answer");
        // The phone's own: shown by the phone, or by Windows where the phone will not say.
        assert_eq!(own(&[phones_own(Some(PHONE))], Some(&the_phone(true))), Own::Found(phones_own(Some(PHONE)), How::Neighbour));
        assert_eq!(own(&[phones_own(None)], Some(&the_phone(true))), Own::Found(phones_own(None), How::Neighbour));
        assert_eq!(own(&[phones_own(Some(PHONE))], Some(&the_phone(false))), Own::Found(phones_own(Some(PHONE)), How::Device));
        // The serial number in other letters is the same phone.
        let lower = phones_own(Some("ypkra6vs754l6xto"));
        assert_eq!(own(std::slice::from_ref(&lower), Some(&the_phone(false))), Own::Found(lower.clone(), How::Device));
        // Another phone's at the same addresses, listed first: how the phone's own was shown.
        assert_eq!(own(&both, Some(&the_phone(true))), Own::Found(phones_own(Some(PHONE)), How::Neighbour));
        assert_eq!(own(&both, Some(&the_phone(false))), Own::Found(phones_own(Some(PHONE)), How::Device));
        // Neither device named: the neighbour still tells the two apart; with no neighbour either, nobody's to guess.
        let unnamed = [other_phones(None), phones_own(None)];
        assert_eq!(own(&unnamed, Some(&the_phone(true))), Own::Found(phones_own(None), How::Neighbour));
        assert_eq!(own(&unnamed, Some(&the_phone(false))), Own::NotShown);
        // The audit's other case: a lone adapter is no proof. Another phone's by Windows' word, one at another
        // way out, and the phone's own way out with nothing more.
        assert_eq!(own(&[other_phones(Some(OTHER_PHONE))], Some(&the_phone(true))), Own::NotShown);
        assert_eq!(own(&[other_phones(Some(OTHER_PHONE))], Some(&the_phone(false))), Own::NotShown);
        assert_eq!(own(&[other_phones(None)], Some(&the_phone(true))), Own::NotShown, "the way out the phone holds, and another computer adapter's hardware address");
        let elsewhere = usb_tether("Ethernet 11", 45, [10, 42, 7, 20], [10, 42, 7, 1], PC_AT_THE_OTHER, None);
        assert_eq!(own(std::slice::from_ref(&elsewhere), Some(&the_phone(true))), Own::NotShown);
        assert_eq!(own(&[phones_own(None)], Some(&the_phone(false))), Own::NotShown);
        // Windows has the device as another phone's: not taken, whatever the phone says.
        assert_eq!(own(&[phones_own(Some(OTHER_PHONE))], Some(&the_phone(true))), Own::NotShown);
        // The phone did not answer: nothing is shown.
        assert_eq!(own(&[phones_own(Some(PHONE))], None), Own::NotShown);
        // Nothing up, or nothing up with an address and a way out.
        assert_eq!(own(&[], Some(&the_phone(true))), Own::NoneUp);
        assert_eq!(own(&[Adapter { up: false, ..phones_own(Some(PHONE)) }], Some(&the_phone(true))), Own::NoneUp);
        assert_eq!(own(&[Adapter { gateway: None, ..phones_own(Some(PHONE)) }], Some(&the_phone(true))), Own::NoneUp);
        assert_eq!(own(&[home_wifi()], Some(&the_phone(true))), Own::NoneUp, "a Wi-Fi network is no USB tethering");
    }

    /// Every combination of the adapters up, what the phone says, and what
    /// Windows names for each device, against the rules written as checks.
    #[test]
    fn every_program_never_takes_an_adapter_not_shown_to_be_the_phones() {
        let silent_on_usb = PhoneSays { holds: vec![("wlan0".into(), Ipv4Addr::new(192, 168, 2, 44))], neighbours: Some(vec![]), usb_shares: Some(false) };
        let phones = [None, Some(the_phone(true)), Some(the_phone(false)), Some(silent_on_usb)];
        let mut cases = 0;
        let mut found = 0;
        for own_device in [Some(PHONE), Some(OTHER_PHONE), None] {
            // The other adapter's device is another phone's, or Windows names nobody for it.
            for other_device in [Some(OTHER_PHONE), None] {
                for set in 0..4 {
                    for phone in &phones {
                        let all: Vec<Adapter> = match set {
                            0 => vec![phones_own(own_device)],
                            1 => vec![other_phones(other_device)],
                            2 => vec![other_phones(other_device), phones_own(own_device)],
                            _ => vec![phones_own(own_device), other_phones(other_device), home_wifi()],
                        };
                        cases += 1;
                        let got = own_usb_tether(&all, phone.as_ref(), PHONE);
                        let Own::Found(a, how) = &got else { continue };
                        found += 1;
                        let phone = phone.as_ref().expect("an adapter taken with no answer from the phone");
                        assert_eq!(a.index, 31, "only ever the phone's own adapter: {got:?} of {all:?}");
                        assert!(phone.holds.iter().any(|(_, ip)| Some(*ip) == a.gateway), "a way out the phone does not hold: {got:?}");
                        assert!(!a.device_serial.as_deref().is_some_and(|s| !s.eq_ignore_ascii_case(PHONE)), "another phone's device: {got:?}");
                        match how {
                            How::Neighbour => assert!(
                                phone.neighbours.as_ref().is_some_and(|n| n.iter().any(|n| Some(n.ip) == a.ipv4 && Some(n.mac) == a.mac)),
                                "{got:?}"
                            ),
                            How::Device => assert_eq!(a.device_serial.as_deref(), Some(PHONE), "{got:?}"),
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 3 * 2 * 4 * 4);
        assert!(found > 0, "the sweep found the phone's own somewhere");
    }

    /// By name only, with a phone's USB tethering on: this computer's USB
    /// tethering adapters, each with the phone Windows' tree of devices names
    /// for it (a real look at `device_serial_of`).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_tethering_adapters_here_name_their_phones() {
        let all = list();
        let usb: Vec<&Adapter> = all.iter().filter(|a| a.kind == Kind::UsbTether).collect();
        for a in &usb {
            println!("{} [{}] up={} ipv4={:?} way out={:?} device of {:?}", a.name, a.description, a.up, a.ipv4, a.gateway, a.device_serial);
        }
        assert!(usb.iter().any(|a| a.up && a.device_serial.is_some()), "a phone's USB tethering is on, and Windows names its phone");
    }

    #[cfg(windows)]
    #[test]
    fn this_computer_lists_its_adapters() {
        let all = list();
        assert!(!all.is_empty(), "every Windows computer has an adapter");
        if let Some(a) = all.iter().find(|a| a.up) {
            assert!(counters(a.index).is_some());
        }
        // An adapter with an address and a way out is on a network like any other: it has a hardware address of its own.
        for a in all.iter().filter(|a| a.up && a.ipv4.is_some() && a.gateway.is_some() && a.kind != Kind::Other) {
            assert!(a.mac.is_some(), "{} has no hardware address", a.name);
        }
    }

    /// Windows is asked for real about the way out of each network this
    /// computer is on: the answer comes within a few seconds whatever it is,
    /// and for the everyday network it is the router's hardware address.
    #[cfg(windows)]
    #[test]
    fn this_computer_says_the_hardware_address_of_its_way_out() {
        for a in list().iter().filter(|a| a.up && a.ipv4.is_some() && a.gateway.is_some()) {
            let t0 = std::time::Instant::now();
            let mac = way_out_mac(a);
            assert!(t0.elapsed() < std::time::Duration::from_secs(8), "{}: the answer took {:?}", a.name, t0.elapsed());
            if a.kind == Kind::Wifi {
                assert!(mac.is_some(), "{}: no hardware address for the way out {:?}", a.name, a.gateway);
            }
            assert_eq!(way_out_mac(a), mac, "{}: asked again, the same", a.name);
        }
        // No way out, nothing to ask.
        let mut none = adapter("Wi-Fi", Kind::Wifi, [192, 168, 2, 34], None, PC_WIFI);
        assert_eq!(way_out_mac(&none), None);
        none.ipv4 = None;
        assert_eq!(way_out_mac(&none), None);
    }
}
