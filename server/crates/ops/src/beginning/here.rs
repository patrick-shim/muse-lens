//! What this computer can say of itself, so that nobody has to write it.
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, UdpSocket},
};

/// Its zone, such as Asia/Seoul.
pub(super) fn time_zone() -> Option<String> {
    let link = fs::read_link("/etc/localtime").ok()?;
    let (_, zone) = link.to_str()?.split_once("zoneinfo/")?;
    Some(zone.to_owned())
}
/// Its address on the way to other computers. Nothing is sent: only the way is chosen.
pub(super) fn address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if address.is_private() => Some(address),
        _ => None,
    }
}
pub(super) fn cores() -> Option<usize> {
    std::thread::available_parallelism().ok().map(Into::into)
}
