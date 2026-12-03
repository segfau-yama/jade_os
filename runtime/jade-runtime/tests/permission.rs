use std::net::{IpAddr, Ipv4Addr};

use jade_runtime::permission::Permission;
use jade_runtime::valid_component::Kind;
use wasmtime_wasi::sockets::SocketAddrUse;

mod common;
use common::TempFile;

const OTHER_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0));
const BIND_IP: IpAddr = Permission::GUEST_BIND_IP;
const NET: &str = "net\n";

/// Permission loaded from a capabilities file with `contents`.
fn caps(contents: &str) -> Permission {
    let file = TempFile::with_contents("perm.caps", contents.as_bytes());
    Permission::load(&file.path().replace(".caps", ".cwasm"))
}

fn can_bind(permission: Permission, kind: Kind) -> bool {
    permission.allows_socket(kind, BIND_IP, SocketAddrUse::TcpBind)
}

#[test]
fn net_only_when_caps_say_so() {
    assert!(can_bind(caps(NET), Kind::Command));
    assert!(can_bind(caps("foo\n  net  \n"), Kind::Command));
    assert!(!can_bind(caps(""), Kind::Command));
    assert!(!can_bind(caps("network\n"), Kind::Command));
}

#[test]
fn missing_caps_file_grants_nothing() {
    let permission = Permission::load("/nonexistent/app.cwasm");
    assert!(!can_bind(permission, Kind::Command));
}

#[test]
fn caps_file_sits_next_to_the_app() {
    let caps = TempFile::with_contents("caps-test.caps", NET.as_bytes());
    let app = caps.path().replace(".caps", ".cwasm");
    assert!(can_bind(Permission::load(&app), Kind::Command));
}

#[test]
fn bind_and_listen_only_on_guest_ip() {
    let permission = caps(NET);
    for use_ in [SocketAddrUse::TcpBind, SocketAddrUse::TcpListen] {
        assert!(permission.allows_socket(Kind::Command, BIND_IP, use_));
        assert!(!permission.allows_socket(Kind::Command, OTHER_IP, use_));
    }
}

#[test]
fn accept_allowed_connect_and_udp_denied() {
    let permission = caps(NET);
    assert!(permission.allows_socket(Kind::Command, OTHER_IP, SocketAddrUse::TcpAccept));
    for use_ in [
        SocketAddrUse::TcpConnect,
        SocketAddrUse::UdpBind,
        SocketAddrUse::UdpSend,
        SocketAddrUse::UdpReceive,
    ] {
        assert!(!permission.allows_socket(Kind::Command, BIND_IP, use_));
    }
}

#[test]
fn service_never_gets_sockets_even_with_net() {
    let permission = caps(NET);
    for use_ in [
        SocketAddrUse::TcpBind,
        SocketAddrUse::TcpListen,
        SocketAddrUse::TcpAccept,
    ] {
        assert!(!permission.allows_socket(Kind::Service, BIND_IP, use_));
    }
}

#[test]
fn spawn_only_when_caps_say_so() {
    assert!(caps("spawn\n").may_spawn());
    assert!(caps("net\n  spawn  \n").may_spawn());
    assert!(!caps("").may_spawn());
    assert!(!caps("spawned\nnet\n").may_spawn());
    assert!(!Permission::load("/nonexistent/app.cwasm").may_spawn());
}

#[test]
fn spawn_does_not_grant_net_and_net_does_not_grant_spawn() {
    assert!(!can_bind(caps("spawn\n"), Kind::Command));
    assert!(!caps(NET).may_spawn());
}
