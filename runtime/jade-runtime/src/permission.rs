//! What the guest is allowed to do.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use wasmtime_wasi::sockets::SocketAddrUse;
use wasmtime_wasi::WasiCtx;

use crate::console::ConsoleStdin;
use crate::valid_component::Kind;

/// Where a guest's stdin and arguments come from.
pub(crate) enum Stdio {
    /// The runtime's own stdin and arguments (the first app).
    Inherit,
    /// The console, while the app is in the foreground, with its own arguments.
    Console {
        stdin: ConsoleStdin,
        args: Vec<String>,
    },
}

/// Permissions granted to the guest, read from the capabilities file `image/build.sh` writes
/// next to the app.
#[derive(Clone, Copy)]
pub struct Permission {
    /// May a command listen on TCP.
    net: bool,
    /// May the app start other apps (`jade:process`).
    spawn: bool,
}

impl Permission {
    /// The only address a guest may bind (the virtio-net interface). Keep it equal to
    /// the host part of the executor's default HTTP address.
    pub const GUEST_BIND_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15));

    /// Reads the capabilities file next to the app (`/app.cwasm` -> `/app.caps`). A missing file
    /// grants nothing.
    pub fn load(app_path: &str) -> Self {
        let caps = std::fs::read_to_string(Path::new(app_path).with_extension("caps"));
        Self::parse(&caps.unwrap_or_default())
    }

    /// Parses capabilities text: one capability per line, `net` or `spawn`.
    fn parse(caps: &str) -> Self {
        let has = |name: &str| caps.lines().any(|line| line.trim() == name);
        Self {
            net: has("net"),
            spawn: has("spawn"),
        }
    }

    /// Whether the app may start other apps. Without it every call to the launcher is `denied`.
    pub fn may_spawn(&self) -> bool {
        self.spawn
    }

    /// Only a command granted `net` may listen on TCP. A service never gets sockets: the host
    /// serves HTTP for it.
    fn may_listen(&self, kind: Kind) -> bool {
        matches!(kind, Kind::Command) && self.net
    }

    /// Public so tests can check the socket rules (e.g. a service never gets sockets) without
    /// running a guest. Whether the guest may use a socket address: bind/listen only on `GUEST_BIND_IP`, accept
    /// anything, everything else (outbound connect, UDP) denied. Nothing at all unless
    /// the guest `may_listen`.
    pub fn allows_socket(&self, kind: Kind, ip: IpAddr, use_: SocketAddrUse) -> bool {
        self.may_listen(kind)
            && match use_ {
                SocketAddrUse::TcpBind | SocketAddrUse::TcpListen => ip == Self::GUEST_BIND_IP,
                SocketAddrUse::TcpAccept => true,
                _ => false,
            }
    }

    /// Guest context: stdio and args (`stdio` says where they come from), TCP servers if the guest `may_listen` (bind restricted
    /// to `GUEST_BIND_IP`, no outbound connects). UDP and name lookup stay denied.
    pub(crate) fn to_wasi_ctx(self, kind: Kind, stdio: Stdio) -> WasiCtx {
        let mut builder = WasiCtx::builder();
        match stdio {
            Stdio::Inherit => builder.inherit_stdio().inherit_args(),
            Stdio::Console { stdin, args } => builder
                .stdin(stdin)
                .inherit_stdout()
                .inherit_stderr()
                .args(&args),
        };
        if self.may_listen(kind) {
            let permission = self;
            builder
                .allow_tcp(true)
                .allow_udp(false)
                .allow_ip_name_lookup(false)
                .socket_addr_check(move |addr, use_| {
                    let allowed = permission.allows_socket(kind, addr.ip(), use_);
                    Box::pin(async move { allowed })
                });
        }
        builder.build()
    }
}
