//! Host-side HTTP/1 server that forwards each request to a `wasi:http/handler` guest.

use std::future::Future;
use std::io::Write;

use futures::stream::{FuturesUnordered, StreamExt};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use tokio::net::{TcpListener, TcpStream};
use wasmtime::component::Accessor;
use wasmtime::{format_err, Result, Store};
use wasmtime_wasi_http::io::TokioIo;
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::p3::Request;
use wasmtime_wasi_http::{Error, RequestOptions, WasiBody, WasiHttpHooks, WasiHttpView};

use crate::State;

/// Outgoing HTTP requests are not supported (no TLS stack); only the inbound service is.
pub struct NoOutgoingRequests;

impl WasiHttpHooks for NoOutgoingRequests {
    fn send_request(
        &mut self,
        _request: hyper::Request<WasiBody>,
        _options: Option<RequestOptions>,
        _fut: Box<dyn Future<Output = Result<(), Error>> + Send>,
    ) -> Box<
        dyn Future<
                Output = Result<
                    (
                        hyper::Response<WasiBody>,
                        Box<dyn Future<Output = Result<(), Error>> + Send>,
                    ),
                    Error,
                >,
            > + Send,
    > {
        Box::new(async { Err(Error::HttpRequestDenied) })
    }
}

/// Accepts connections on `addr` forever, serving them concurrently inside one store.
pub async fn serve(store: &mut Store<State>, service: Service, addr: &str) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format_err!("cannot listen on {addr}: {e}"))?;
    store
        .run_concurrent(async |accessor| -> Result<()> {
            let mut connections = FuturesUnordered::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        connections.push(serve_connection(accessor, &service, accepted?.0));
                    }
                    Some(()) = connections.next() => {}
                }
            }
        })
        .await?
}

async fn serve_connection(accessor: &Accessor<State>, service: &Service, stream: TcpStream) {
    // Runs the guest's `handle` for one request; the response body keeps streaming afterwards.
    let handler = service_fn(|request: hyper::Request<Incoming>| async move {
        let (request, request_io) =
            accessor.with(|mut s| Request::from_http(s.data_mut().http().hooks, request));
        let (response, ()) = futures::try_join!(
            async {
                let response = service
                    .handle(accessor, request)
                    .await?
                    .map_err(|code| format_err!("guest returned {code:?}"))?;
                accessor.with(|s| response.into_http(s, async { Ok(()) }))
            },
            async { request_io.await.map_err(wasmtime::Error::new) }
        )?;
        Ok::<_, wasmtime::Error>(response)
    });
    if let Err(e) = http1::Builder::new()
        .serve_connection(TokioIo::new(stream), handler)
        .await
    {
        // `writeln!` instead of `eprintln!`: as PID 1 a closed stderr must not panic.
        let _ = writeln!(std::io::stderr(), "jade-runtime: http connection: {e}");
    }
}
