//! Per-guest store state and the permissions the guest runs with.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use wasmtime::component::ResourceTable;
use wasmtime_wasi::sockets::SocketAddrUse;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::{
    Error, RequestOptions, WasiBody, WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView,
};

use crate::component::Kind;

/// Fixed address of the virtio-net interface. Asterinas cannot bind 0.0.0.0, so the HTTP server
/// listens here, and it is the only address a guest may bind.
pub const INTERFACE_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15));

pub struct State {
    ctx: WasiCtx,
    http: WasiHttpCtx,
    hooks: NoOutgoingRequests,
    table: ResourceTable,
}

impl State {
    /// State for the app at `app_path`, with the permissions that its kind and capabilities allow.
    pub fn new(kind: &Kind, app_path: &str) -> Self {
        // A service never gets sockets: the host serves HTTP for it.
        let may_listen = matches!(kind, Kind::Command) && has_net_capability(app_path);
        Self {
            ctx: wasi_ctx(may_listen),
            http: WasiHttpCtx::new(),
            hooks: NoOutgoingRequests,
            table: ResourceTable::new(),
        }
    }
}

impl WasiHttpView for State {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: &mut self.hooks,
        }
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// Whether the capabilities file next to the app (`/app.cwasm` -> `/app.caps`) grants the guest
/// network access. A missing file grants nothing. Written by `image/build.sh` per app.
fn has_net_capability(app_path: &str) -> bool {
    std::fs::read_to_string(Path::new(app_path).with_extension("caps"))
        .is_ok_and(|caps| caps.lines().any(|line| line.trim() == "net"))
}

/// Stdio and args always. With `may_listen`, also TCP servers (bind restricted to `INTERFACE_IP`,
/// no outbound connects). UDP and name lookup stay denied.
fn wasi_ctx(may_listen: bool) -> WasiCtx {
    let mut builder = WasiCtx::builder();
    builder.inherit_stdio().inherit_args();
    if may_listen {
        builder
            .allow_tcp(true)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .socket_addr_check(|addr, use_| {
                let allowed = match use_ {
                    SocketAddrUse::TcpBind | SocketAddrUse::TcpListen => addr.ip() == INTERFACE_IP,
                    SocketAddrUse::TcpAccept => true,
                    _ => false,
                };
                Box::pin(async move { allowed })
            });
    }
    builder.build()
}

/// Outgoing HTTP requests are not supported (no TLS stack); only the inbound service is.
struct NoOutgoingRequests;

/// Reports the outcome of transmitting a message body.
type Transmission = Box<dyn Future<Output = Result<(), Error>> + Send>;

impl WasiHttpHooks for NoOutgoingRequests {
    fn send_request(
        &mut self,
        _request: hyper::Request<WasiBody>,
        _options: Option<RequestOptions>,
        _fut: Transmission,
    ) -> Box<dyn Future<Output = Result<(hyper::Response<WasiBody>, Transmission), Error>> + Send>
    {
        Box::new(async { Err(Error::HttpRequestDenied) })
    }
}
