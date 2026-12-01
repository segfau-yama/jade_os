//! Host-side HTTP/1 server that forwards each request to a `wasi:http/handler` guest.

use std::convert::Infallible;
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::StatusCode;
use hyper_util::rt::TokioTimer;
use tokio::net::{TcpListener, TcpStream};
use wasmtime::component::Accessor;
use wasmtime::{format_err, Result, Store};
use wasmtime_wasi_http::io::TokioIo;
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::p3::Request;
use wasmtime_wasi_http::{Error, WasiHttpView};

use crate::guest::State;
use crate::log;

/// Maximum number of simultaneously served connections; further ones wait in the listen backlog.
const MAX_CONNECTIONS: usize = 64;
/// Maximum request body size; larger requests get `413 Payload Too Large`.
const MAX_BODY_BYTES: u64 = 1 << 20;
/// Time a client has to send the complete request headers.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Pause after a failed `accept` (e.g. out of file descriptors) before trying again.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(100);

type ResponseBody = UnsyncBoxBody<Bytes, Error>;

/// Accepts connections on `addr` forever, serving them concurrently inside one store.
/// An `accept` failure is logged and retried: as PID 1 this function must not return.
pub async fn serve(store: &mut Store<State>, service: Service, addr: &str) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format_err!("cannot listen on {addr}: {e}"))?;
    store
        .run_concurrent(async |accessor| {
            let mut connections = FuturesUnordered::new();
            loop {
                tokio::select! {
                    accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                        match accepted {
                            Ok((stream, _)) => {
                                connections.push(serve_connection(accessor, &service, stream));
                            }
                            Err(e) => {
                                log(format_args!("accept: {e}"));
                                tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
                            }
                        }
                    }
                    Some(()) = connections.next() => {}
                }
            }
        })
        .await
}

async fn serve_connection(accessor: &Accessor<State>, service: &Service, stream: TcpStream) {
    let handler = service_fn(|request: hyper::Request<Incoming>| async move {
        Ok::<_, Infallible>(handle_request(accessor, service, request).await)
    });
    if let Err(e) = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .serve_connection(TokioIo::new(stream), handler)
        .await
    {
        log(format_args!("http connection: {e}"));
    }
}

/// Answers one request. Never fails: errors become 413 (body too large) or 500.
async fn handle_request(
    accessor: &Accessor<State>,
    service: &Service,
    request: hyper::Request<Incoming>,
) -> hyper::Response<ResponseBody> {
    // The lower bound is the declared Content-Length, or 0 for a chunked body.
    if request.body().size_hint().lower() > MAX_BODY_BYTES {
        return error_response(StatusCode::PAYLOAD_TOO_LARGE);
    }
    match forward_to_guest(accessor, service, request).await {
        Ok(response) => response,
        Err(e) if matches!(e.downcast_ref(), Some(Error::HttpRequestBodySize(_))) => {
            error_response(StatusCode::PAYLOAD_TOO_LARGE)
        }
        Err(e) => {
            log(format_args!("guest request failed: {e:?}"));
            error_response(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

/// Runs the guest's `handle` for one request; the response body keeps streaming afterwards.
async fn forward_to_guest(
    accessor: &Accessor<State>,
    service: &Service,
    request: hyper::Request<Incoming>,
) -> Result<hyper::Response<ResponseBody>> {
    // Also bounds chunked bodies that declare no length.
    let request = request.map(|body| {
        Limited::new(body, MAX_BODY_BYTES as usize)
            .map_err(|_| Error::HttpRequestBodySize(Some(MAX_BODY_BYTES)))
    });
    let (request, request_io) =
        accessor.with(|mut s| Request::from_http(s.data_mut().http().hooks, request));
    let (response, ()) = futures::try_join!(
        async {
            let response = service
                .handle(accessor, request)
                .await?
                .map_err(|code| wasmtime::Error::new(Error::from(code)))?;
            accessor.with(|s| response.into_http(s, async { Ok(()) }))
        },
        async { request_io.await.map_err(wasmtime::Error::new) }
    )?;
    Ok(response)
}

fn error_response(status: StatusCode) -> hyper::Response<ResponseBody> {
    let reason = status.canonical_reason().unwrap_or_default();
    let mut response = hyper::Response::new(
        Full::new(Bytes::from(reason))
            .map_err(Error::from)
            .boxed_unsync(),
    );
    *response.status_mut() = status;
    response
}
