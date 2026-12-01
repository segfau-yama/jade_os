//! WASI 0.3 HTTP service: GET /health, GET /time, POST /echo.

use wasip3::clocks::system_clock;
use wasip3::http::types::{ErrorCode, Fields, Method, Request, Response};
use wasip3::wit_bindgen::{spawn_local, StreamResult};
use wasip3::{wit_future, wit_stream};

wasip3::http::service::export!(WebApi);

/// Same limit as jade-runtime's host-side check; the guest does not buffer more than this.
const MAX_BODY_BYTES: usize = 1 << 20;
const CHUNK: usize = 4096;

struct WebApi;

impl wasip3::exports::http::handler::Guest for WebApi {
    async fn handle(request: Request) -> Result<Response, ErrorCode> {
        let path = request.get_path_with_query().unwrap_or_default();
        let path = path.split('?').next().unwrap_or_default();
        Ok(match (request.get_method(), path) {
            (Method::Get, "/health") => respond(200, "text/plain", b"ok".to_vec()),
            (Method::Get, "/time") => {
                let now = system_clock::now();
                let json = format!(
                    "{{\"seconds\":{},\"nanoseconds\":{}}}",
                    now.seconds, now.nanoseconds
                );
                respond(200, "application/json", json.into_bytes())
            }
            (Method::Post, "/echo") => {
                respond(200, "application/octet-stream", read_body(request).await?)
            }
            _ => respond(404, "text/plain", b"not found".to_vec()),
        })
    }
}

/// Reads the whole request body; fails with `HttpRequestBodySize` beyond `MAX_BODY_BYTES`.
async fn read_body(request: Request) -> Result<Vec<u8>, ErrorCode> {
    let (result_tx, result_rx) = wit_future::new(|| Ok(()));
    let (mut stream, trailers) = Request::consume_body(request, result_rx);
    drop(result_tx);
    let mut body = Vec::new();
    loop {
        let (status, chunk) = stream.read(Vec::with_capacity(CHUNK)).await;
        body.extend(chunk);
        if body.len() > MAX_BODY_BYTES {
            return Err(ErrorCode::HttpRequestBodySize(Some(body.len() as u64)));
        }
        if !matches!(status, StreamResult::Complete(_)) {
            break;
        }
    }
    trailers.await?;
    Ok(body)
}

fn respond(status: u16, content_type: &str, body: Vec<u8>) -> Response {
    let headers = Fields::from_list(&[("content-type".into(), content_type.into())])
        .expect("valid content-type header");
    let (mut body_tx, body_rx) = wit_stream::new();
    let (trailers_tx, trailers_rx) = wit_future::new(|| Ok(None));
    let (response, _transmitted) = Response::new(headers, Some(body_rx), trailers_rx);
    drop(trailers_tx);
    response.set_status_code(status).expect("valid status code");
    spawn_local(async move {
        body_tx.write_all(body).await;
    });
    response
}
