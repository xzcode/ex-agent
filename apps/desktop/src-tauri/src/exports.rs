use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{webview::DownloadEvent, Manager, Url, Webview};

pub const CAPABILITIES: &str = r#"Object.defineProperty(window,'__EX_AGENT_NATIVE_CAPABILITIES__',{value:Object.freeze({version:1,platform:'desktop',conversationExport:'downloads',externalLinks:'preview'}),writable:false,configurable:false});"#;

#[derive(Default)]
pub struct Exports {
    pending: Mutex<HashMap<String, PendingExport>>,
    evidence: Mutex<Option<Value>>,
}

struct PendingExport {
    path: PathBuf,
    directory_source: &'static str,
}

fn allowed_blob(url: &Url, current: &Url, origin: Option<&str>) -> bool {
    let Some(origin) = origin else { return false };
    let Ok(inner) = Url::parse(url.path()) else {
        return false;
    };
    url.scheme() == "blob"
        && url.query().is_none()
        && url.fragment().is_none()
        && inner.scheme() == "http"
        && inner.host_str() == Some("127.0.0.1")
        && inner.username().is_empty()
        && inner.password().is_none()
        && inner.origin().ascii_serialization() == origin
        && current.scheme() == "http"
        && current.username().is_empty()
        && current.password().is_none()
        && current.origin().ascii_serialization() == origin
}

fn destination(directory: &Path) -> Result<PathBuf, String> {
    if !directory.is_absolute() {
        return Err("The system Downloads directory is unavailable".into());
    }
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    // Never use a page-supplied filename or path, and never replace an export.
    let path = directory.join(format!("ex-agent-conversation-{}.md", uuid::Uuid::new_v4()));
    if path.exists() {
        return Err("The export destination already exists".into());
    }
    Ok(path)
}

fn downloads_directory(
    configured: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<(PathBuf, &'static str), String> {
    if let Some(directory) = configured {
        return Ok((directory, "configured"));
    }
    // Minimal Linux desktops may have no XDG_DOWNLOAD_DIR entry. Only an
    // unresolved system directory uses the native home default; write failures
    // in an explicitly configured directory must never choose another target.
    home.map(|directory| (directory.join("Downloads"), "home-default"))
        .ok_or_else(|| "The system Downloads directory is unavailable".into())
}

fn notify(webview: &Webview, origin: &str, url: &Url, saved: bool, path: Option<&Path>) {
    let detail = json!({
        "url": url.as_str(),
        "status": if saved { "saved" } else { "failed" },
        "path": path.map(|value| value.to_string_lossy().into_owned()),
    });
    // A one-way UI result, not a command or filesystem bridge.
    let expected = serde_json::to_string(origin).expect("serialize owned origin");
    let _ = webview.eval(&format!("if(location.origin==={expected})window.dispatchEvent(new CustomEvent('ex-agent-export-result',{{detail:{detail}}}));"));
}

impl Exports {
    pub fn evidence(&self) -> Option<Value> {
        self.evidence.lock().unwrap().clone()
    }

    pub fn handle(
        &self,
        webview: Webview,
        event: DownloadEvent<'_>,
        origin: Option<&str>,
        smoke: bool,
    ) -> bool {
        match event {
            DownloadEvent::Requested {
                url,
                destination: target,
            } => {
                let current = match webview.url() {
                    Ok(current) => current,
                    Err(_) => return false,
                };
                if !allowed_blob(&url, &current, origin) {
                    return false;
                }
                let origin = origin.expect("validated owned origin");
                let resolver = webview.app_handle().path();
                let configured = resolver.download_dir().ok();
                let home = if configured.is_none() {
                    resolver.home_dir().ok()
                } else {
                    None
                };
                let (directory, directory_source) = match downloads_directory(configured, home) {
                    Ok(directory) => directory,
                    Err(_) => {
                        if smoke {
                            eprintln!("Native export: system Downloads directory is unavailable");
                        }
                        notify(&webview, origin, &url, false, None);
                        return false;
                    }
                };
                if smoke {
                    eprintln!("Native export: directory_source={directory_source}");
                }
                let path = match destination(&directory) {
                    Ok(path) => path,
                    Err(_) => {
                        if smoke {
                            eprintln!("Native export: cannot prepare a new Downloads destination");
                        }
                        notify(&webview, origin, &url, false, None);
                        return false;
                    }
                };
                let mut pending = self.pending.lock().unwrap();
                if pending.len() >= 8 || pending.contains_key(url.as_str()) {
                    drop(pending);
                    notify(&webview, origin, &url, false, None);
                    return false;
                }
                pending.insert(
                    url.as_str().to_owned(),
                    PendingExport {
                        path: path.clone(),
                        directory_source,
                    },
                );
                *target = path;
                if smoke {
                    eprintln!("Native export: owned Blob download accepted");
                }
                true
            }
            DownloadEvent::Finished { url, success, .. } => {
                // macOS does not provide the finished path. Use only our own
                // accepted destination, never a renderer-supplied path.
                let Some(PendingExport {
                    path,
                    directory_source,
                }) = self.pending.lock().unwrap().remove(url.as_str())
                else {
                    return false;
                };
                let mut saved = success && path.is_file();
                if smoke {
                    eprintln!(
                        "Native export: finished success={success}, file_exists={}",
                        path.is_file()
                    );
                }
                if saved && smoke {
                    saved = match std::fs::read(&path) {
                        Ok(bytes) => {
                            let valid = std::str::from_utf8(&bytes).is_ok_and(|text| {
                                text.starts_with("# ")
                                    && text.contains("/chain")
                                    && text.contains("600")
                            });
                            if valid {
                                let sha256: String = Sha256::digest(&bytes)
                                    .iter()
                                    .map(|byte| format!("{byte:02x}"))
                                    .collect();
                                *self.evidence.lock().unwrap() = Some(json!({
                                    "status":"saved", "path":path.to_string_lossy(),
                                    "sha256":sha256, "bytes":bytes.len(), "content_verified":true,
                                    "directory_source":directory_source,
                                }));
                            }
                            if !valid {
                                eprintln!(
                                    "Native export: saved Markdown content did not match the task"
                                );
                            }
                            valid
                        }
                        Err(_) => {
                            eprintln!("Native export: saved Markdown could not be read");
                            false
                        }
                    };
                }
                if let Some(origin) = origin {
                    notify(&webview, origin, &url, saved, Some(&path));
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_blobs_from_the_current_owned_workbench_are_downloaded() {
        let current: Url = "http://127.0.0.1:48123/".parse().unwrap();
        let origin = Some("http://127.0.0.1:48123");
        let owned: Url = "blob:http://127.0.0.1:48123/66759729-a0d0-4473-996f-49112378d40e"
            .parse()
            .unwrap();
        assert!(allowed_blob(&owned, &current, origin));
        assert!(!allowed_blob(&owned, &current, None));
        assert!(!allowed_blob(
            &owned,
            &"https://example.com/".parse().unwrap(),
            origin
        ));
        assert!(!allowed_blob(&owned, &owned, origin));
        for url in [
            "https://example.com/file.md",
            "http://127.0.0.1:48123/api/bootstrap",
            "file:///tmp/conversation.md",
            "data:text/plain,conversation",
            "blob:null/66759729-a0d0-4473-996f-49112378d40e",
            "blob:http://127.0.0.1:48124/export",
            "blob:http://localhost:48123/export",
            "blob:http://user@127.0.0.1:48123/export",
            "blob:http://127.0.0.1.evil:48123/export",
            "blob:http://127.0.0.1:48123/export#fragment",
        ] {
            assert!(
                !allowed_blob(&url.parse().unwrap(), &current, origin),
                "{url}"
            );
        }
    }

    #[test]
    fn destination_is_native_generated_and_does_not_replace_previous_exports() {
        let directory =
            std::env::temp_dir().join(format!("ex-agent-export-test-{}", uuid::Uuid::new_v4()));
        let first = destination(&directory).unwrap();
        std::fs::write(&first, "previous export").unwrap();
        let second = destination(&directory).unwrap();
        assert_eq!(first.parent(), Some(directory.as_path()));
        assert_eq!(second.parent(), Some(directory.as_path()));
        assert_ne!(first, second);
        assert_eq!(second.extension().unwrap(), "md");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "previous export");
        assert!(destination(Path::new("relative-downloads")).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn configured_downloads_take_precedence_and_only_missing_configuration_uses_home() {
        let home =
            std::env::temp_dir().join(format!("ex-agent-download-home-{}", uuid::Uuid::new_v4()));
        let configured = home.join("Chosen downloads");
        let (directory, source) =
            downloads_directory(Some(configured.clone()), Some(home.clone())).unwrap();
        assert_eq!(directory, configured);
        assert_eq!(source, "configured");
        let (directory, source) = downloads_directory(None, Some(home.clone())).unwrap();
        assert_eq!(directory, home.join("Downloads"));
        assert_eq!(source, "home-default");
        assert!(downloads_directory(None, None).is_err());
        std::fs::create_dir_all(&home).unwrap();
        // An unusable configured target is a failure, not permission to save
        // elsewhere. A regular file deterministically blocks directory creation.
        std::fs::write(&configured, "existing user file").unwrap();
        let (directory, source) =
            downloads_directory(Some(configured.clone()), Some(home.clone())).unwrap();
        assert_eq!(source, "configured");
        assert!(destination(&directory).is_err());
        assert!(!home.join("Downloads").exists());
        assert_eq!(
            std::fs::read_to_string(configured).unwrap(),
            "existing user file"
        );
        std::fs::remove_dir_all(home).unwrap();
    }
}
