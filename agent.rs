// Made By MELLOUKI JAMAL
use serde_json::json;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;

const VERSION: &str = env!("NODE_AGENT_VERSION");
const PORT: u16 = 18080;
const MAX_BODY: usize = 64 * 1024;

struct Config {
    name: String,
    token_hash: String,
    public_url: String,
    main_url: String,
}

fn ct_equal(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() { return false; }
    bool::from(a.ct_eq(b))
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status, body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.flush().await;
}

#[tokio::main]
async fn main() {
    let cfg = Arc::new(Config {
        name: std::env::var("NODE_NAME").unwrap_or_default(),
        token_hash: std::env::var("NODE_TOKEN_HASH").unwrap_or_default(),
        public_url: std::env::var("NODE_PUBLIC_URL").unwrap_or_default(),
        main_url: std::env::var("NODE_MAIN_URL").unwrap_or_default(),
    });

    let register_cfg = cfg.clone();
    tokio::spawn(async move { register_loop(register_cfg).await; });

    let listener = match TcpListener::bind(("0.0.0.0", PORT)).await {
        Ok(l) => l,
        Err(e) => { eprintln!("bind {}: {}", PORT, e); std::process::exit(1); }
    };
    println!("node-agent {} listening on 0.0.0.0:{}", VERSION, PORT);
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let cfg = cfg.clone();
                tokio::spawn(async move { handle(stream, cfg).await; });
            }
            Err(e) => eprintln!("accept error: {}", e),
        }
    }
}

async fn register_loop(cfg: Arc<Config>) {
    loop {
        if !cfg.name.is_empty() && !cfg.main_url.is_empty() && !cfg.token_hash.is_empty() {
            let body = json!({
                "name": cfg.name,
                "token_hash": cfg.token_hash,
                "public_url": cfg.public_url,
                "version": VERSION,
            }).to_string();
            let tmp = format!("/tmp/node-agent-register-{}", std::process::id());
            let _ = tokio::fs::write(&tmp, &body).await;
            let target = format!("{}/node/agent/register", cfg.main_url.trim_end_matches('/'));
            let args: Vec<String> = vec![
                "-sS".into(), "--max-time".into(), "15".into(), "-X".into(), "POST".into(),
                target,
                "-H".into(), format!("X-Node-Hash: {}", cfg.token_hash),
                "-H".into(), "Content-Type: application/json".into(),
                "--data-binary".into(), format!("@{}", tmp),
            ];
            if let Ok(out) = Command::new("curl").args(&args).output().await {
                if out.status.success() {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    command_loop(cfg).await;
                    return;
                }
            }
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
    }
}

async fn command_loop(cfg: Arc<Config>) {
    loop {
        let target = format!(
            "{}/node/agent/poll/{}",
            cfg.main_url.trim_end_matches('/'),
            cfg.name
        );
        let args: Vec<String> = vec![
            "-sS".into(), "--max-time".into(), "15".into(), target,
            "-H".into(), format!("X-Node-Hash: {}", cfg.token_hash),
        ];
        if let Ok(out) = Command::new("curl").args(&args).output().await {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                if let (Some(id), Some(cmd)) = (
                    value.get("id").and_then(|v| v.as_i64()),
                    value.get("cmd").and_then(|v| v.as_str()),
                ) {
                    let result = Command::new("sh").arg("-c").arg(cmd).output().await;
                    let (code, output) = match result {
                        Ok(o) => (
                            o.status.code().unwrap_or(-1),
                            format!(
                                "exit={}\nstdout={}\nstderr={}",
                                o.status.code().unwrap_or(-1),
                                String::from_utf8_lossy(&o.stdout),
                                String::from_utf8_lossy(&o.stderr)
                            ),
                        ),
                        Err(e) => (-1, format!("exec error: {}", e)),
                    };
                    let body = serde_json::json!({"id":id,"code":code,"output":output}).to_string();
                    let tmp = format!("/tmp/node-agent-result-{}", std::process::id());
                    let _ = tokio::fs::write(&tmp, &body).await;
                    let result_target = format!(
                        "{}/node/agent/result/{}",
                        cfg.main_url.trim_end_matches('/'),
                        cfg.name
                    );
                    let result_args: Vec<String> = vec![
                        "-sS".into(), "--max-time".into(), "15".into(), "-X".into(), "POST".into(),
                        result_target,
                        "-H".into(), format!("X-Node-Hash: {}", cfg.token_hash),
                        "-H".into(), "Content-Type: application/json".into(),
                        "--data-binary".into(), format!("@{}", tmp),
                    ];
                    let _ = Command::new("curl").args(&result_args).output().await;
                    let _ = tokio::fs::remove_file(&tmp).await;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

async fn handle(mut stream: TcpStream, cfg: Arc<Config>) {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        match stream.read(&mut tmp).await {
            Ok(0) => return,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
                if buf.len() > 32 * 1024 { return; }
            }
            Err(_) => return,
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    let mut node_hash = "";
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => content_length = value.trim().parse().unwrap_or(0),
                "x-node-hash" => node_hash = value.trim(),
                _ => {}
            }
        }
    }
    if content_length > MAX_BODY {
        respond(&mut stream, "413 Payload Too Large", "{}").await;
        return;
    }
    while buf.len() < header_end + content_length {
        match stream.read(&mut tmp).await {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => return,
        }
    }
    let body = buf[header_end..std::cmp::min(header_end + content_length, buf.len())].to_vec();

    if path == "/health" {
        respond(&mut stream, "200 OK", &json!({"ok":true,"service":"node-agent","node":cfg.name,"version":VERSION}).to_string()).await;
        return;
    }
    if path == "/version" {
        respond(&mut stream, "200 OK", &json!({"service":"node-agent","version":VERSION}).to_string()).await;
        return;
    }
    if path == "/node/exec" && method == "POST" {
        if cfg.token_hash.is_empty() || !ct_equal(node_hash, &cfg.token_hash) {
            respond(&mut stream, "401 Unauthorized", "{\"ok\":false,\"error\":\"unauthorized\"}").await;
            return;
        }
        let payload: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => { respond(&mut stream, "400 Bad Request", "{\"ok\":false,\"error\":\"bad json\"}").await; return; }
        };
        let cmd = payload.get("cmd").and_then(|v| v.as_str()).unwrap_or("").trim();
        if cmd.is_empty() {
            respond(&mut stream, "400 Bad Request", "{\"ok\":false,\"error\":\"empty cmd\"}").await;
            return;
        }
        let out = match Command::new("sh").arg("-c").arg(cmd).output().await {
            Ok(o) => o,
            Err(e) => { respond(&mut stream, "500 Internal Server Error", &json!({"ok":false,"error":e.to_string()}).to_string()).await; return; }
        };
        let body = json!({
            "ok": true,
            "code": out.status.code().unwrap_or(-1),
            "stdout": String::from_utf8_lossy(&out.stdout),
            "stderr": String::from_utf8_lossy(&out.stderr),
        }).to_string();
        respond(&mut stream, "200 OK", &body).await;
        return;
    }
    respond(&mut stream, "404 Not Found", "{\"ok\":false,\"error\":\"not found\"}").await;
}
// Made By MELLOUKI JAMAL
