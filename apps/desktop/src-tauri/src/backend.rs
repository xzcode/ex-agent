use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::{Component, Path};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const READY_PREFIX: &[u8] = b"EX_AGENT_DESKTOP_READY=";
const MAX_HTTP: u64 = 1_048_576;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    port: u16,
    pid: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceManifest {
    schema: String,
    version: String,
    commit: String,
    target: String,
    files: BTreeMap<String, ResourceFile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceFile {
    bytes: u64,
    sha256: String,
}

pub struct Backend {
    child: Child,
    port: u16,
    cookie: String,
    readiness: Option<mpsc::Receiver<Result<u16, String>>>,
    bootstrap_nonce: Option<String>,
}

pub fn verify_resources(root: &Path) -> Result<(), String> {
    let manifest_path = root.join("bundle-manifest.json");
    let meta = fs::symlink_metadata(&manifest_path)
        .map_err(|_| "The bundled resource manifest is missing")?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 1_048_576 {
        return Err("Invalid bundled resource manifest".into());
    }
    let manifest: ResourceManifest =
        serde_json::from_slice(&fs::read(&manifest_path).map_err(|e| e.to_string())?)
            .map_err(|_| "Invalid bundled resource manifest")?;
    let revision = option_env!("EX_AGENT_BUILD_REVISION").unwrap_or("development");
    if manifest.schema != "ex-agent-desktop-resources/v1"
        || manifest.version != env!("CARGO_PKG_VERSION")
        || manifest.commit != revision
        || manifest.target.is_empty()
        || manifest.files.len() > 2048
    {
        return Err("The bundled service does not match this application build".into());
    }
    let service = if cfg!(windows) {
        "bin/ex-agent-service.exe"
    } else {
        "bin/ex-agent-service"
    };
    if !manifest.files.contains_key(service) || !manifest.files.contains_key("web/index.html") {
        return Err("The standalone EX Agent service or Web client is missing".into());
    }
    let mut actual = Vec::new();
    inventory(root, root, 0, &mut actual)?;
    actual.retain(|path| path != "bundle-manifest.json");
    actual.sort();
    if actual != manifest.files.keys().cloned().collect::<Vec<_>>() {
        return Err("The bundled resource inventory has changed".into());
    }
    for (name, entry) in manifest.files {
        if !safe_relative(&name)
            || entry.bytes > 268_435_456
            || entry.sha256.len() != 64
            || !entry
                .sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err("Invalid bundled file identity".into());
        }
        let file_path = root.join(name);
        let metadata = fs::symlink_metadata(&file_path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() != entry.bytes
        {
            return Err("A bundled resource has changed".into());
        }
        let mut reader = File::open(&file_path).map_err(|e| e.to_string())?;
        let mut digest = Sha256::new();
        let mut buffer = [0_u8; 65_536];
        loop {
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            digest.update(&buffer[..n]);
        }
        let actual_sha256: String = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if actual_sha256 != entry.sha256 {
            return Err("A bundled resource failed its checksum".into());
        }
    }
    Ok(())
}
fn safe_relative(value: &str) -> bool {
    !value.is_empty()
        && !value.contains('\\')
        && !value.contains(':')
        && !Path::new(value).is_absolute()
        && Path::new(value)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}
fn inventory(
    root: &Path,
    directory: &Path,
    depth: usize,
    output: &mut Vec<String>,
) -> Result<(), String> {
    if depth > 16 || output.len() > 2048 {
        return Err("Bundled resource inventory exceeds its limit".into());
    }
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err("Bundled symbolic links are not supported".into());
        }
        if kind.is_dir() {
            inventory(root, &entry.path(), depth + 1, output)?;
        } else if kind.is_file() {
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("Invalid bundled resource path")?
                .replace('\\', "/");
            output.push(name);
        } else {
            return Err("Invalid bundled resource type".into());
        }
    }
    Ok(())
}

impl Backend {
    pub fn spawn(resources: &Path, data: &Path) -> Result<Self, String> {
        verify_resources(resources)?;
        fs::create_dir_all(data).map_err(|e| e.to_string())?;
        if fs::symlink_metadata(data)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err("The application-data directory cannot be a symbolic link".into());
        }
        let nonce = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let executable = resources.join("bin").join(if cfg!(windows) {
            "ex-agent-service.exe"
        } else {
            "ex-agent-service"
        });
        let mut command = Command::new(executable);
        command
            .args(["--desktop", "--data-dir"])
            .arg(data)
            .arg("--assets")
            .arg(resources.join("web"))
            .env("EX_AGENT_DESKTOP_BOOTSTRAP", &nonce)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Keep the console service's redirected pipes without opening a
            // Terminal window over the native workbench.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Cannot start the bundled EX Agent service: {e}"))?;
        let pid = child.id();
        let stdout = child
            .stdout
            .take()
            .ok_or("Cannot read the local service readiness")?;
        if let Some(stderr) = child.stderr.take() {
            // Drain diagnostics without leaking private host configuration into UI or package logs.
            thread::spawn(move || {
                let _ = std::io::copy(&mut BufReader::new(stderr), &mut std::io::sink());
            });
        }
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout).take(16_384);
            loop {
                let mut line = Vec::new();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) => {
                        let _ = sender.send(Err(
                            "The local service stopped before it was ready".to_string()
                        ));
                        break;
                    }
                    Ok(_) if line.len() > 4096 => {
                        let _ = sender.send(Err("Invalid local service readiness".to_string()));
                        break;
                    }
                    Ok(_) => {
                        while line.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                            line.pop();
                        }
                        if line.starts_with(READY_PREFIX) {
                            let result = ready_port(&line, pid).ok_or_else(|| {
                                "The local service readiness identity does not match".to_string()
                            });
                            let _ = sender.send(result);
                            break;
                        }
                    }
                    Err(_) => {
                        let _ =
                            sender.send(Err("Cannot read the local service readiness".to_string()));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            child,
            port: 0,
            cookie: String::new(),
            readiness: Some(receiver),
            bootstrap_nonce: Some(nonce),
        })
    }

    // Callers register this Backend as owned before waiting for initialization.
    // A failed readiness or bootstrap never drops an unconfirmed child handle.
    pub fn initialize(&mut self, cancelled: impl Fn() -> bool) -> Result<(), String> {
        let receiver = self
            .readiness
            .take()
            .ok_or("The local service was already initialized")?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let port = loop {
            if cancelled() {
                return Err(
                    "Local service startup was cancelled; shutdown is being confirmed.".into(),
                );
            }
            if Instant::now() >= deadline {
                return Err("The local service did not become ready in time".into());
            }
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(result) => break result?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("The local service readiness channel closed".into())
                }
            }
        };
        self.port = port;
        // The nonce is retained only by the initializer until this one-use exchange.
        let nonce = self
            .bootstrap_nonce
            .take()
            .ok_or("Missing desktop bootstrap")?;
        let result = self
            .request(
                "POST",
                "/api/desktop-bootstrap",
                Some("{}"),
                Some(("X-EX-Agent-Bootstrap", &nonce)),
                false,
            )
            .and_then(|reply| parse_bootstrap_cookie(&reply));
        self.cookie = result?;
        Ok(())
    }
    #[cfg(test)]
    pub fn waiting_test_child() -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "backend::tests::owned_child_waits_for_stdin_eof",
                "--nocapture",
            ])
            .env("EX_AGENT_TEST_OWNED_CHILD", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            child,
            port: 0,
            cookie: String::new(),
            readiness: None,
            bootstrap_nonce: None,
        }
    }
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    pub fn session_cookie(&self) -> &str {
        &self.cookie
    }
    pub fn is_running(&mut self) -> Result<bool, String> {
        self.child
            .try_wait()
            .map(|s| s.is_none())
            .map_err(|e| e.to_string())
    }
    pub fn shutdown(&mut self, timeout: Duration) -> Result<(), String> {
        self.child.stdin.take();
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().map_err(|e| e.to_string())? {
                return if status.success() {
                    Ok(())
                } else {
                    Err("The local service exited with an error. Saved execution and recovery records are retained. Close again to leave the app.".into())
                };
            }
            if Instant::now() >= deadline {
                return Err("The local service is still stopping. Wait and close again; execution cleanup has not been confirmed.".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    pub fn smoke_check(&self) -> Result<(), String> {
        let reply = self.request("GET", "/api/bootstrap", None, None, true)?;
        let (headers, body) = split_reply(&reply)?;
        if !headers.starts_with("HTTP/1.1 200 ") {
            return Err("The bundled browser session was not accepted".into());
        }
        let value: serde_json::Value =
            serde_json::from_str(body).map_err(|_| "Invalid browser bootstrap response")?;
        if !value.is_object() {
            return Err("Invalid browser bootstrap metadata".into());
        }
        let root = self.request("GET", "/", None, None, false)?;
        let (headers, body) = split_reply(&root)?;
        if !headers.starts_with("HTTP/1.1 200 ") || !body.contains("EX Agent") {
            return Err("The bundled EX Agent Web client is unavailable".into());
        }
        Ok(())
    }
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        header: Option<(&str, &str)>,
        authenticated: bool,
    ) -> Result<String, String> {
        let mut stream = TcpStream::connect_timeout(
            &SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_secs(10),
        )
        .map_err(|_| "Cannot connect to the owned local service")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| e.to_string())?;
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
            self.port
        );
        if authenticated {
            let pair = self
                .cookie
                .split(';')
                .next()
                .ok_or("Missing desktop session")?;
            request.push_str(&format!("Cookie: {pair}\r\n"));
        }
        if let Some((name, value)) = header {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(body) = body {
            request.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        request.push_str("\r\n");
        if let Some(body) = body {
            request.push_str(body);
        }
        stream
            .write_all(request.as_bytes())
            .map_err(|_| "The local service response is uncertain")?;
        let mut response = Vec::new();
        stream
            .take(MAX_HTTP + 1)
            .read_to_end(&mut response)
            .map_err(|_| "The local service response is uncertain")?;
        if response.len() as u64 > MAX_HTTP {
            return Err("The local service response exceeded its limit".into());
        }
        String::from_utf8(response)
            .map_err(|_| "The local service returned an invalid response".into())
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.child.stdin.take();
    }
}

fn ready_port(line: &[u8], pid: u32) -> Option<u16> {
    let ready: Ready = serde_json::from_slice(line.strip_prefix(READY_PREFIX)?).ok()?;
    (ready.pid == pid && ready.port > 0).then_some(ready.port)
}
fn split_reply(reply: &str) -> Result<(&str, &str), String> {
    reply
        .split_once("\r\n\r\n")
        .ok_or_else(|| "Invalid local service HTTP response".into())
}
fn parse_bootstrap_cookie(reply: &str) -> Result<String, String> {
    let (headers, _) = split_reply(reply)?;
    if !headers.starts_with("HTTP/1.1 200 ") {
        return Err("The one-use desktop session bootstrap was rejected".into());
    }
    let cookies: Vec<_> = headers
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("set-cookie")
                .then(|| value.trim())
        })
        .collect();
    if cookies.len() != 1 {
        return Err("Invalid desktop bootstrap session".into());
    }
    let cookie = cookies[0];
    let parts: Vec<_> = cookie.split(';').map(str::trim).collect();
    let value = parts[0]
        .strip_prefix("ex_agent_session=")
        .ok_or("Unexpected desktop session cookie")?;
    if value.len() < 32
        || value.len() > 4096
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        || !parts.iter().any(|p| p.eq_ignore_ascii_case("httponly"))
        || !parts
            .iter()
            .any(|p| p.eq_ignore_ascii_case("samesite=strict"))
        || !parts.iter().any(|p| *p == "Path=/")
        || parts.iter().any(|p| {
            p.to_ascii_lowercase().starts_with("domain=") || p.eq_ignore_ascii_case("secure")
        })
    {
        return Err("Invalid desktop session boundary".into());
    }
    Ok(cookie.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owned_child_waits_for_stdin_eof() {
        if std::env::var_os("EX_AGENT_TEST_OWNED_CHILD").is_some() {
            let mut content = Vec::new();
            std::io::stdin().read_to_end(&mut content).unwrap();
            std::process::exit(0);
        }
    }
    #[test]
    fn readiness_is_exact_and_owned() {
        assert_eq!(
            ready_port(b"EX_AGENT_DESKTOP_READY={\"port\":43001,\"pid\":51}", 51),
            Some(43001)
        );
        for value in [
            "EX_AGENT_DESKTOP_READY={\"port\":0,\"pid\":51}",
            "EX_AGENT_DESKTOP_READY={\"port\":43001,\"pid\":52}",
            "EX_AGENT_DESKTOP_READY={\"port\":43001,\"pid\":51,\"url\":\"https://example.com\"}",
            "http://127.0.0.1:43001",
        ] {
            assert_eq!(ready_port(value.as_bytes(), 51), None);
        }
    }
    #[test]
    fn resource_paths_cannot_leave_the_package() {
        for value in ["", "../a", "/etc/passwd", "a/../b", "C:/a", "a\\b"] {
            assert!(!safe_relative(value), "{value}");
        }
        assert!(safe_relative("web/index.html"));
    }
    #[test]
    fn bootstrap_requires_exact_host_only_httponly_session() {
        let pair = "ex_agent_session=abcdefghijklmnopqrstuvwxyz1234567890";
        let valid=format!("HTTP/1.1 200 OK\r\nSet-Cookie: {pair}; Path=/; HttpOnly; SameSite=Strict; Max-Age=43200\r\n\r\n{{}}");
        assert!(parse_bootstrap_cookie(&valid).is_ok());
        for altered in [
            valid.replace("HttpOnly", ""),
            valid.replace("SameSite=Strict", "SameSite=None"),
            valid.replace("Path=/", "Path=/other"),
            valid.replace("; Max-Age=43200", "; Domain=example.com"),
            valid.replace("; Max-Age=43200", "; Secure"),
            valid.replace("HTTP/1.1 200", "HTTP/1.1 401"),
            valid.replace("\r\n\r\n", &format!("\r\nSet-Cookie: {pair}\r\n\r\n")),
        ] {
            assert!(parse_bootstrap_cookie(&altered).is_err());
        }
    }
}
