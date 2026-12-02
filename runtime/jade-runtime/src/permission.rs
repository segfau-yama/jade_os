//! What the guest is allowed to do.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use wasmtime_wasi::sockets::SocketAddrUse;
use wasmtime_wasi::WasiCtx;

use crate::valid_component::Kind;

/// Permissions granted to the guest, read from the capabilities file `image/build.sh` writes
/// next to the app.
pub(crate) struct Permission {
    /// May a command listen on TCP.
    net: bool,
}

impl Permission {
    /// The only address a guest may bind (the virtio-net interface). Keep it equal to
    /// the host part of the executor's default HTTP address.
    pub(crate) const GUEST_BIND_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15));

    /// Reads the capabilities file next to the app (`/app.cwasm` -> `/app.caps`). A missing file
    /// grants nothing.
    pub(crate) fn load(app_path: &str) -> Self {
        let caps = std::fs::read_to_string(Path::new(app_path).with_extension("caps"));
        Self::parse(&caps.unwrap_or_default())
    }

    fn parse(caps: &str) -> Self {
        Self {
            net: caps.lines().any(|line| line.trim() == "net"),
        }
    }

    /// Guest context: stdio and args always. Only a command granted `net` may listen on TCP
    /// (bind restricted to `GUEST_BIND_IP`, no outbound connects). A service never gets sockets:
    /// the host serves HTTP for it. UDP and name lookup stay denied.
    pub(crate) fn to_wasi_ctx(&self, kind: Kind) -> WasiCtx {
        let mut builder = WasiCtx::builder();
        builder.inherit_stdio().inherit_args();
        if matches!(kind, Kind::Command) && self.net {
            builder
                .inherit_network()
                .allow_tcp(true)
                .allow_udp(false)
                .allow_ip_name_lookup(false)
                .socket_addr_check(|addr, use_| {
                    let allowed = socket_allowed(addr.ip(), use_);
                    Box::pin(async move { allowed })
                });
        }
        builder.build()
    }
}

/// Socket rule for a guest with `net`: bind/listen only on `GUEST_BIND_IP`, accept anything,
/// everything else (outbound connect, UDP) denied.
fn socket_allowed(ip: IpAddr, use_: SocketAddrUse) -> bool {
    match use_ {
        SocketAddrUse::TcpBind | SocketAddrUse::TcpListen => ip == Permission::GUEST_BIND_IP,
        SocketAddrUse::TcpAccept => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0));

    #[test]
    fn net_only_when_caps_say_so() {
        assert!(Permission::parse("net\n").net);
        assert!(Permission::parse("foo\n  net  \n").net);
        assert!(!Permission::parse("").net);
        assert!(!Permission::parse("network\n").net);
    }

    #[test]
    fn missing_caps_file_grants_nothing() {
        assert!(!Permission::load("/nonexistent/app.cwasm").net);
    }

    #[test]
    fn bind_and_listen_only_on_guest_ip() {
        for use_ in [SocketAddrUse::TcpBind, SocketAddrUse::TcpListen] {
            assert!(socket_allowed(Permission::GUEST_BIND_IP, use_));
            assert!(!socket_allowed(OTHER_IP, use_));
        }
    }

    #[test]
    fn accept_allowed_connect_and_udp_denied() {
        assert!(socket_allowed(OTHER_IP, SocketAddrUse::TcpAccept));
        for use_ in [
            SocketAddrUse::TcpConnect,
            SocketAddrUse::UdpBind,
            SocketAddrUse::UdpSend,
            SocketAddrUse::UdpReceive,
        ] {
            assert!(!socket_allowed(Permission::GUEST_BIND_IP, use_));
        }
    }
}
