//! Desktop host. Keep the same browser and JSON contracts for future Android TV clients.
mod api;
use axum::serve::ListenerExt;
mod files;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{
        ConnectInfo, FromRequestParts, State,
        ws::{Message, WebSocketUpgrade},
    },
    http::{
        Method, Request, StatusCode,
        header::{self, HeaderValue},
    },
    response::{IntoResponse, Response},
};
use echo_ktv_rs::{
    Fault,
    jobs::{self, Shared},
    room::Room,
    storage::Store,
};
use serde_json::{Value, json};
use std::{
    env,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc::SyncSender},
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
};

struct Host {
    room: Shared,
    store: Arc<Store>,
    index: PathBuf,
    base: String,
    allowed: Vec<String>,
    sender: Option<SyncSender<()>>,
    power: Option<Mutex<api::DisplayPower>>,
    events: Option<watch::Sender<()>>,
    covers: Arc<Semaphore>,
}
impl Host {
    fn notify(&self) {
        if let Some(signal) = &self.events {
            signal.send_replace(());
        }
    }
}
struct Options {
    data: PathBuf,
    media: PathBuf,
    port: u16,
    local: bool,
    worker: bool,
    push: bool,
}
impl Options {
    fn read() -> Result<Self, String> {
        let home = PathBuf::from(env::var_os("HOME").ok_or("Missing HOME")?);
        let mut data = env::var_os("ECHO_RUST_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share/echo-ktv-rs"));
        let mut media = env::var_os("ECHO_RUST_MEDIA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Music/EchoKTV-RS"));
        let mut port = env::var("ECHO_PORT").unwrap_or_else(|_| "8790".into());
        let (mut local, mut worker, mut push) = (false, true, false);
        let mut args = env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--local" => local = true,
                "--no-worker" => worker = false,
                "--push" => push = true,
                "--port" => port = args.next().ok_or("Missing port")?,
                "--media" => media = args.next().ok_or("Missing media path")?.into(),
                "--data" => data = args.next().ok_or("Missing data path")?.into(),
                "-h" | "--help" => {
                    println!(
                        "echo-ktv-rs [--local] [--push] [--port PORT] [--media DIR] [--data DIR] [--no-worker]"
                    );
                    std::process::exit(0)
                }
                _ => return Err(format!("Unknown option {a}")),
            }
        }
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or("Invalid port")?;
        Ok(Self {
            data,
            media,
            port,
            local,
            worker,
            push,
        })
    }
}
fn output(program: &str, args: &[&str]) -> Option<String> {
    let r = Command::new(program)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    r.status
        .success()
        .then(|| String::from_utf8_lossy(&r.stdout).trim().to_lowercase())
}
fn lan() -> Option<Ipv4Addr> {
    for device in ["en0", "en1"] {
        if let Some(ip) = output("/usr/sbin/ipconfig", &["getifaddr", device])
            .and_then(|v| v.parse::<Ipv4Addr>().ok())
            .filter(Ipv4Addr::is_private)
        {
            return Some(ip);
        }
    }
    None
}
#[tokio::main(worker_threads = 4)]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
async fn run() -> Result<(), String> {
    let o = Options::read()?;
    let ip = if o.local { None } else { lan() }.unwrap_or(Ipv4Addr::LOCALHOST);
    let mut interfaces = vec![Ipv4Addr::LOCALHOST];
    if !ip.is_loopback() {
        interfaces.push(ip)
    }
    let mut sockets = vec![];
    for addr in interfaces {
        sockets.push(
            TcpListener::bind((addr, o.port))
                .await
                .map_err(|e| format!("Cannot listen on port {} ({e})", o.port))?,
        );
    }
    let mut allowed = vec!["127.0.0.1".into(), "localhost".into(), ip.to_string()];
    if let Some(name) = output("/usr/sbin/scutil", &["--get", "LocalHostName"]) {
        allowed.push(format!("{name}.local"))
    }
    let diagnosis = |e: Fault| {
        format!(
            "{} · Check ECHO_RUST_DATA and ECHO_RUST_MEDIA (or --data and --media). Reconnect the original library before starting.",
            e.1
        )
    };
    let (store, state) = Store::open(o.data, o.media).map_err(diagnosis)?;
    let store = Arc::new(store);
    let room = Arc::new(Mutex::new(
        Room::new(store.clone(), state).map_err(diagnosis)?,
    ));
    let sender = o.worker.then(|| jobs::worker(room.clone()));
    let power = (o.worker && Path::new("/usr/bin/caffeinate").is_file())
        .then(|| Mutex::new(api::DisplayPower::default()));
    let base = format!("http://{ip}:{}", o.port);
    let host = Arc::new(Host {
        room,
        base: base.clone(),
        allowed,
        sender,
        power,
        events: o.push.then(|| watch::channel(()).0),
        covers: Arc::new(Semaphore::new(3)),
        index: store.data.join("catalog.sqlite"),
        store,
    });
    let app = Router::new().fallback(handle).with_state(host.clone());
    let mut servers = tokio::task::JoinSet::new();
    for socket in sockets {
        let service = app
            .clone()
            .into_make_service_with_connect_info::<SocketAddr>();
        // Send short controls and display invalidations without waiting for a TCP batch.
        let socket = socket.tap_io(|stream| {
            let _ = stream.set_nodelay(true);
        });
        servers.spawn(async move { axum::serve(socket, service).await });
    }
    println!("Echo  {base}/    TV  {base}/tv");
    tokio::select! {
        _=tokio::signal::ctrl_c()=>{},
        _=stop_signal()=>{},
        result=servers.join_next()=>return Err(format!("Server stopped {result:?}"))
    }
    if let Some(power) = &host.power {
        *power.lock().unwrap() = api::DisplayPower::default();
    }
    Ok(())
}
#[cfg(unix)]
async fn stop_signal() {
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        term.recv().await;
    }
}
#[cfg(not(unix))]
async fn stop_signal() {
    std::future::pending::<()>().await
}

fn fail(Fault(status, message): Fault) -> Response {
    let mut d = json!({"error":message});
    if status == 503 {
        d["code"] = json!("storage_offline")
    }
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(d),
    )
        .into_response()
}
async fn handle(
    State(host): State<Arc<Host>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request<Body>,
) -> Response {
    let head = req.method() == Method::HEAD;
    let mut res = route(host, peer, req).await.unwrap_or_else(fail);
    let headers = res.headers_mut();
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; media-src 'self' blob:; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'"));
    if head {
        *res.body_mut() = Body::empty()
    }
    res
}
async fn route(
    host: Arc<Host>,
    peer: SocketAddr,
    req: Request<Body>,
) -> echo_ktv_rs::Result<Response> {
    let forbidden = || Fault(403, "仅支持本机或家庭网络");
    let name = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .ok_or_else(forbidden)?;
    if !matches!(peer.ip(),std::net::IpAddr::V4(a) if a.is_private()||a.is_loopback())
        || !host
            .allowed
            .iter()
            .any(|s| s.eq_ignore_ascii_case(name.split(':').next().unwrap_or_default()))
    {
        return Err(forbidden());
    }
    let post = req.method() == Method::POST;
    let path = req.uri().path().to_owned();
    if !post && !matches!(*req.method(), Method::GET | Method::HEAD) {
        return Err(Fault(405, "不支持此操作"));
    }
    if (post || path == "/events")
        && let Some(origin) = req.headers().get(header::ORIGIN)
        && *origin != format!("http://{name}")
    {
        return Err(forbidden());
    }
    if path == "/events" && !post {
        let mut rx = host
            .events
            .as_ref()
            .ok_or(Fault(404, "未开启实时同步"))?
            .subscribe();
        let (mut parts, _) = req.into_parts();
        let upgrade = WebSocketUpgrade::from_request_parts(&mut parts, &())
            .await
            .map_err(|_| Fault(400, "需要 WebSocket"))?;
        return Ok(upgrade.max_message_size(1024).max_frame_size(1024).on_upgrade(move|mut socket|async move{
            loop{
                tokio::select!{
                    change=rx.changed()=>{
                        if change.is_err() || socket.send(Message::Text("changed".into())).await.is_err(){break}
                    }
                    msg=socket.recv()=>if matches!(msg,None|Some(Err(_))|Some(Ok(Message::Close(_)))){break}
                }
            }
        }));
    }
    if let Some(endpoint) = path.strip_prefix("/api/") {
        let query = req.uri().query().unwrap_or_default().to_owned();
        let body = if post {
            let invalid = || Fault(400, "请求格式不正确");
            let mime = req
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|h| h.to_str().ok())
                .unwrap_or_default();
            if mime.split(';').next().unwrap_or("").trim() != "application/json" {
                return Err(invalid());
            }
            let bytes = to_bytes(req.into_body(), 10000)
                .await
                .map_err(|_| Fault(413, "请求过大"))?;
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(|v| v.is_object())
                .ok_or_else(invalid)?
        } else {
            Value::Null
        };
        let key = endpoint.to_owned();
        let data = tokio::task::spawn_blocking(move || {
            host.api(if post { "POST" } else { "GET" }, &key, &query, &body)
        })
        .await
        .map_err(|_| Fault(500, "房间暂时不可用"))??;
        return Ok(Json(data).into_response());
    }
    if post {
        return Err(Fault(405, "不支持此操作"));
    }
    files::serve(&host, req, &path).await
}
