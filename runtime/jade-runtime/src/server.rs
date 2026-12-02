//! Host-side HTTP/1 server that forwards each request to a `wasi:http/handler` guest.

use std::future::Future;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::StatusCode;
use hyper_util::rt::TokioTimer;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use wasmtime::component::Accessor;
use wasmtime::{format_err, Result, Store};
use wasmtime_wasi_http::io::TokioIo;
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::p3::Request;
use wasmtime_wasi_http::{Error, RequestOptions, WasiBody, WasiHttpHooks, WasiHttpView};

use crate::executor::State;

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

/// Maximum number of simultaneously served connections; further ones wait in the listen backlog.
const MAX_CONNECTIONS: usize = 64;
/// Maximum request body size; larger requests get `413 Payload Too Large`.
const MAX_BODY_BYTES: u64 = 1 << 20;
/// Time a client has to send the complete request headers.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Pause after a failed `accept` (e.g. out of file descriptors) before trying again.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(100);

type ResponseBody = UnsyncBoxBody<Bytes, Error>;

/// Writes `message` to stderr; `writeln!` instead of `eprintln!` because as PID 1 a closed stderr
/// must not panic.
fn log(message: std::fmt::Arguments) {
    let _ = writeln!(std::io::stderr(), "jade-runtime: {message}");
}

/// Accepts connections on `addr` forever, serving them concurrently inside one store.
/// An `accept` failure is logged and retried: as PID 1 this function must not return.
pub async fn serve(store: &mut Store<State>, service: Service, addr: &str) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format_err!("cannot listen on {addr}: {e}"))?;
    store
        .run_concurrent(async |accessor| -> Result<()> {
            let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
            let mut connections = FuturesUnordered::new();
            loop {
                tokio::select! {
                    (slot, accepted) = async {
                        let slot = slots.clone().acquire_owned().await;
                        (slot, listener.accept().await)
                    } => match (slot, accepted) {
                        (Ok(slot), Ok((stream, _))) => {
                            connections.push(serve_connection(accessor, &service, stream, slot));
                        }
                        (_, Err(e)) => {
                            log(format_args!("accept: {e}"));
                            tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
                        }
                        (Err(e), _) => return Err(format_err!("connection limit: {e}")),
                    },
                    Some(()) = connections.next() => {}
                }
            }
        })
        .await?
}

async fn serve_connection(
    accessor: &Accessor<State>,
    service: &Service,
    stream: TcpStream,
    _slot: OwnedSemaphorePermit,
) {
    // Runs the guest's `handle` for one request; the response body keeps streaming afterwards.
    let handler = service_fn(|request: hyper::Request<Incoming>| async move {
        Ok::<_, std::convert::Infallible>(handle_request(accessor, service, request).await)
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

/// Forwards one request to the guest. Never fails: errors become 413 (body too large) or 500.
async fn handle_request(
    accessor: &Accessor<State>,
    service: &Service,
    request: hyper::Request<Incoming>,
) -> hyper::Response<ResponseBody> {
    let declared_length = request
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if declared_length.is_some_and(|n| n > MAX_BODY_BYTES) {
        return error_response(StatusCode::PAYLOAD_TOO_LARGE);
    }
    // Also bounds chunked bodies that declare no length.
    let request = request.map(|body| {
        Limited::new(body, MAX_BODY_BYTES as usize)
            .map_err(|_| Error::HttpRequestBodySize(Some(MAX_BODY_BYTES)))
    });
    let (request, request_io) =
        accessor.with(|mut s| Request::from_http(s.data_mut().http().hooks, request));
    let result = futures::try_join!(
        async {
            let response = service
                .handle(accessor, request)
                .await?
                .map_err(|code| wasmtime::Error::new(Error::from(code)))?;
            accessor.with(|s| response.into_http(s, async { Ok(()) }))
        },
        async { request_io.await.map_err(wasmtime::Error::new) }
    );
    match result {
        Ok((response, ())) => response,
        Err(e) if matches!(e.downcast_ref(), Some(Error::HttpRequestBodySize(_))) => {
            error_response(StatusCode::PAYLOAD_TOO_LARGE)
        }
        Err(e) => {
            log(format_args!("guest request failed: {e:?}"));
            error_response(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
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
