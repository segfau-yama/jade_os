//! WASI 0.3 TCP echo server: accepts connections on port 7 and echoes every byte back.

use wasip3::sockets::types::{IpAddressFamily, IpSocketAddress, Ipv4SocketAddress, TcpSocket};
use wasip3::wit_bindgen::{spawn_local, StreamResult};
use wasip3::wit_stream;

wasip3::cli::command::export!(TcpEcho);

/// Asterinas does not support binding to 0.0.0.0, so bind the fixed virtio-net address.
const LISTEN: Ipv4SocketAddress = Ipv4SocketAddress {
    port: 7,
    address: (10, 0, 2, 15),
};
const CHUNK: usize = 4096;

struct TcpEcho;

impl wasip3::exports::cli::run::Guest for TcpEcho {
    async fn run() -> Result<(), ()> {
        let socket = TcpSocket::create(IpAddressFamily::Ipv4).map_err(|_| ())?;
        socket.bind(IpSocketAddress::Ipv4(LISTEN)).map_err(|_| ())?;
        let mut accepted = socket.listen().map_err(|_| ())?;
        while let Some(connection) = accepted.next().await {
            spawn_local(echo(connection));
        }
        Ok(())
    }
}

/// Copies everything received on `connection` back to its sender until the peer closes.
async fn echo(connection: TcpSocket) {
    let (mut received, receive_result) = connection.receive();
    let (mut sent, send_rx) = wit_stream::new();
    let send_result = connection.send(send_rx);
    let relay = async {
        loop {
            let (status, data) = received.read(Vec::with_capacity(CHUNK)).await;
            if !matches!(status, StreamResult::Complete(_))
                || !sent.write_all(data).await.is_empty()
            {
                break;
            }
        }
        // Closing the stream makes the host send a FIN.
        drop(sent);
    };
    futures::join!(relay, async { drop(receive_result.await) }, async {
        drop(send_result.await)
    });
}
