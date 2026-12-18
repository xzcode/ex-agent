use crate::{wire::*, LocalWorker};
use agent_core::CancellationToken;
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
};

pub struct WorkerServer;
impl WorkerServer {
    /// The embedded HTTP listener is loopback-only. Use a TLS reverse proxy or an
    /// authenticated SSH tunnel for a different machine, never public plaintext.
    pub async fn serve(
        listener: TcpListener,
        worker: Arc<LocalWorker>,
        shutdown: CancellationToken,
    ) -> Result<(), String> {
        if !listener
            .local_addr()
            .map_err(|_| "worker listener unavailable")?
            .ip()
            .is_loopback()
        {
            return Err(
                "worker HTTP listener must be loopback; terminate HTTPS or use SSH outside it"
                    .into(),
            );
        }
        let capacity = Arc::new(Semaphore::new(64));
        let mut handlers = JoinSet::new();
        loop {
            tokio::select! {biased;
                _=shutdown.cancelled()=>break,
                Some(_)=handlers.join_next(),if !handlers.is_empty()=>{},
                accepted=listener.accept()=>{
                    let (socket,_)=accepted.map_err(|_|"worker listener failed")?;
                    let Ok(permit)=capacity.clone().try_acquire_owned() else{drop(socket);continue;};
                    let worker=worker.clone();
                    handlers.spawn(async move{let _permit=permit;let _=handle(socket,worker).await;});
                }
            }
        }
        handlers.abort_all();
        while handlers.join_next().await.is_some() {}
        worker.shutdown().await
    }
}
struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}
async fn handle(mut socket: TcpStream, worker: Arc<LocalWorker>) -> Result<(), String> {
    let request =
        match tokio::time::timeout(Duration::from_secs(10), read_request(&mut socket, &worker))
            .await
        {
            Ok(Ok(request)) => request,
            Ok(Err(error)) if error == "authentication required" => {
                return response(
                    &mut socket,
                    401,
                    &serde_json::json!({"error":"authentication required"}),
                )
                .await;
            }
            _ => {
                return response(
                    &mut socket,
                    400,
                    &serde_json::json!({"error":"invalid HTTP request"}),
                )
                .await
            }
        };
    let authorized = request
        .headers
        .get("authorization")
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|s| worker.authenticated(s));
    if !authorized {
        return response(
            &mut socket,
            401,
            &serde_json::json!({"error":"authentication required"}),
        )
        .await;
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/v1/description") => response(&mut socket, 200, worker.description()).await,
        ("POST", "/v1/execute") => {
            let body: ExecuteRequest = match serde_json::from_slice(&request.body) {
                Ok(v) => v,
                Err(_) => {
                    return response(
                        &mut socket,
                        400,
                        &serde_json::json!({"error":"invalid worker action"}),
                    )
                    .await
                }
            };
            match worker.submit(body).await {
                Ok(record) => response(&mut socket, 202, &record).await,
                Err(_) => {
                    response(
                        &mut socket,
                        409,
                        &serde_json::json!({"error":"worker action rejected"}),
                    )
                    .await
                }
            }
        }
        ("POST", "/v1/artifact") => {
            let body: ArtifactRequest = match serde_json::from_slice(&request.body) {
                Ok(v) => v,
                Err(_) => {
                    return response(
                        &mut socket,
                        400,
                        &serde_json::json!({"error":"invalid artifact request"}),
                    )
                    .await
                }
            };
            match worker.artifact(&body.path, body.max_bytes) {
                Ok(artifact) => response(&mut socket, 200, &artifact).await,
                Err(_) => {
                    response(
                        &mut socket,
                        409,
                        &serde_json::json!({"error":"artifact unavailable or outside scope"}),
                    )
                    .await
                }
            }
        }
        (method, path) if path.starts_with("/v1/executions/") => {
            let value = path.trim_start_matches("/v1/executions/");
            let record =
                if method == "POST" && value.ends_with("/cancel") && request.body.is_empty() {
                    worker.cancel(value.trim_end_matches("/cancel"))
                } else if method == "GET" {
                    worker.query(value)
                } else {
                    return response(
                        &mut socket,
                        404,
                        &serde_json::json!({"error":"unknown route"}),
                    )
                    .await;
                };
            match record {
                Ok(Some(record)) => response(&mut socket, 200, &record).await,
                Ok(None) => {
                    response(
                        &mut socket,
                        404,
                        &serde_json::json!({"error":"unknown execution"}),
                    )
                    .await
                }
                Err(_) => {
                    response(
                        &mut socket,
                        409,
                        &serde_json::json!({"error":"execution unavailable"}),
                    )
                    .await
                }
            }
        }
        _ => {
            response(
                &mut socket,
                404,
                &serde_json::json!({"error":"unknown route"}),
            )
            .await
        }
    }
}
async fn read_request(socket: &mut TcpStream, worker: &LocalWorker) -> Result<Request, String> {
    let mut data = Vec::new();
    let boundary = loop {
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if data.len() > 16384 {
            return Err("HTTP header exceeds bound".into());
        }
        let mut buffer = [0; 4096];
        let n = socket
            .read(&mut buffer)
            .await
            .map_err(|_| "HTTP header read failed")?;
        if n == 0 {
            return Err("HTTP request ended".into());
        }
        data.extend_from_slice(&buffer[..n]);
    };
    if boundary > 16384 {
        return Err("HTTP header exceeds bound".into());
    }
    let header = std::str::from_utf8(&data[..boundary - 4]).map_err(|_| "invalid HTTP header")?;
    let mut lines = header.split("\r\n");
    let parts = lines
        .next()
        .ok_or("missing HTTP request")?
        .split(' ')
        .collect::<Vec<_>>();
    if parts.len() != 3
        || parts[2] != "HTTP/1.1"
        || !matches!(parts[0], "GET" | "POST")
        || !parts[1].starts_with('/')
        || parts[1].contains(['?', '#'])
    {
        return Err("invalid HTTP request line".into());
    }
    let method = parts[0].to_owned();
    let path = parts[1].to_owned();
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or("invalid HTTP header")?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b < 32 && b != b'\t')
        {
            return Err("invalid HTTP header".into());
        }
        if headers
            .insert(name.to_ascii_lowercase(), value.trim().to_owned())
            .is_some()
        {
            return Err("duplicate HTTP header".into());
        }
    }
    if !headers
        .get("authorization")
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|s| worker.authenticated(s))
    {
        return Err("authentication required".into());
    }
    if headers.contains_key("transfer-encoding") || headers.contains_key("expect") {
        return Err("unsupported HTTP framing".into());
    }
    let length = match headers.get("content-length") {
        Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            n.parse::<usize>().map_err(|_| "invalid content length")?
        }
        Some(_) => return Err("invalid content length".into()),
        None => 0,
    };
    if length > MAX_BODY || method == "GET" && length != 0 {
        return Err("HTTP body exceeds bound".into());
    }
    let mut body = data[boundary..].to_vec();
    if body.len() > length {
        return Err("HTTP pipelining is unsupported".into());
    }
    while body.len() < length {
        let mut buffer = [0; 8192];
        let wanted = (length - body.len()).min(buffer.len());
        let n = socket
            .read(&mut buffer[..wanted])
            .await
            .map_err(|_| "HTTP body read failed")?;
        if n == 0 {
            return Err("HTTP body interrupted".into());
        }
        body.extend_from_slice(&buffer[..n]);
    }
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}
async fn response<T: Serialize>(
    socket: &mut TcpStream,
    status: u16,
    value: &T,
) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|_| "cannot encode worker response")?;
    if body.len() > MAX_BODY {
        return Err("worker response exceeds bound".into());
    }
    let header=format!("HTTP/1.1 {status} Worker\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",body.len());
    tokio::time::timeout(Duration::from_secs(10), async {
        socket.write_all(header.as_bytes()).await?;
        socket.write_all(&body).await?;
        socket.shutdown().await
    })
    .await
    .map_err(|_| "worker response timeout")?
    .map_err(|_| "worker response disconnected".into())
}
