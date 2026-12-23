//! Which program on this computer has a connection's end.
//!
//! Windows' own table of connections names the process at each end. The
//! engine asks it for a connection that came in through the phone.
//!
//! A program's packets reach the engine by way of the phone's tethering,
//! which gives them an address of the phone's own (the same thing a home
//! router does). The port the program sent from is kept, in all but a clash
//! of two programs' ports, and where the connection goes is never touched: so
//! the program is the one whose connection goes from that port to that very
//! address and port.

use std::net::SocketAddr;

/// The process whose connection has its own end at `local`.
#[cfg(windows)]
pub fn pid_of(local: SocketAddr) -> Option<u32> {
    win::pid_where(|row| row.local == local)
}

#[cfg(not(windows))]
pub fn pid_of(_local: SocketAddr) -> Option<u32> {
    None
}

/// The process whose connection goes from the port `local_port`, at whatever
/// address of this computer, to `remote`.
#[cfg(windows)]
pub fn pid_by_port_to(local_port: u16, remote: SocketAddr) -> Option<u32> {
    win::pid_where(|row| row.local.port() == local_port && row.remote == remote)
}

#[cfg(not(windows))]
pub fn pid_by_port_to(_local_port: u16, _remote: SocketAddr) -> Option<u32> {
    None
}

#[cfg(windows)]
mod win {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

    pub struct Row {
        pub local: SocketAddr,
        pub remote: SocketAddr,
        pub pid: u32,
    }

    fn port_of(raw: u32) -> u16 {
        // The low 16 bits, in network order.
        u16::from_be((raw & 0xffff) as u16)
    }

    /// The table of one family, as Windows fills it: a count, then the rows.
    fn table(family: u16) -> Option<Vec<u32>> {
        let mut size: u32 = 0;
        unsafe {
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0);
        }
        for _ in 0..4 {
            if size == 0 {
                return None;
            }
            // u32s, so the rows inside are aligned.
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
            let mut len = (buf.len() * 4) as u32;
            let rc = unsafe {
                GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut len, 0, family as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
            };
            if rc == ERROR_INSUFFICIENT_BUFFER {
                size = len;
                continue;
            }
            return (rc == NO_ERROR).then_some(buf);
        }
        None
    }

    pub fn pid_where(wanted: impl Fn(&Row) -> bool) -> Option<u32> {
        if let Some(buf) = table(AF_INET) {
            let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), buf[0] as usize) };
            for r in rows {
                let row = Row {
                    local: SocketAddr::new(IpAddr::V4(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())), port_of(r.dwLocalPort)),
                    remote: SocketAddr::new(IpAddr::V4(Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes())), port_of(r.dwRemotePort)),
                    pid: r.dwOwningPid,
                };
                if wanted(&row) {
                    return Some(row.pid);
                }
            }
        }
        if let Some(buf) = table(AF_INET6) {
            let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<MIB_TCP6ROW_OWNER_PID>(), buf[0] as usize) };
            for r in rows {
                let row = Row {
                    local: SocketAddr::new(IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)), port_of(r.dwLocalPort)),
                    remote: SocketAddr::new(IpAddr::V6(Ipv6Addr::from(r.ucRemoteAddr)), port_of(r.dwRemotePort)),
                    pid: r.dwOwningPid,
                };
                if wanted(&row) {
                    return Some(row.pid);
                }
            }
        }
        None
    }

    #[cfg(test)]
    mod tests {
        use super::super::*;
        use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};

        #[test]
        fn a_connection_of_this_process_is_this_process_by_its_own_end_and_by_its_port_and_far_end() {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (_served, _) = listener.accept().unwrap();
            let (local, remote) = (client.local_addr().unwrap(), client.peer_addr().unwrap());
            assert_eq!(pid_of(local), Some(std::process::id()));
            assert_eq!(pid_by_port_to(local.port(), remote), Some(std::process::id()));
            // The same port to somewhere else is nobody's connection.
            assert_eq!(pid_by_port_to(local.port(), "192.0.2.1:443".parse().unwrap()), None);
        }

        #[test]
        fn an_ipv6_connection_is_found_too() {
            let Ok(listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) else { return };
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (_served, _) = listener.accept().unwrap();
            assert_eq!(pid_of(client.local_addr().unwrap()), Some(std::process::id()));
        }
    }
}
