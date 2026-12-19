#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod backend;
use backend::Backend;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
struct State {
    backend: Mutex<Option<Backend>>,
    origin: Mutex<Option<String>>,
    stopping: AtomicBool,
    allow_exit: AtomicBool,
    smoke_started: AtomicBool,
    smoke_finished: AtomicBool,
    exit_code: AtomicI32,
}
fn local_navigation(url: &tauri::Url, origin: &Option<String>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match origin {
        Some(value) => url.origin().ascii_serialization() == *value,
        None => {
            (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                || (url.scheme() == "http" && url.host_str() == Some("tauri.localhost"))
        }
    }
}
fn show_error(handle: &tauri::AppHandle, message: &str) {
    if let Some(window) = handle.get_webview_window("main") {
        let encoded = serde_json::to_string(message).expect("serialize local message");
        let _ = window.eval(&format!("document.body.replaceChildren(Object.assign(document.createElement('main'),{{textContent:{encoded}}}));"));
        let _ = window.set_title("EX Agent — Local service");
    }
}
fn stop_for_exit(handle: &tauri::AppHandle, state: &Arc<State>) {
    if state.stopping.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = state.clone();
    let handle = handle.clone();
    thread::spawn(move || {
        let outcome = state
            .backend
            .lock()
            .unwrap()
            .as_mut()
            .map(|b| b.shutdown(Duration::from_secs(35)))
            .unwrap_or(Ok(()));
        match outcome {
            Ok(()) => {
                state.backend.lock().unwrap().take();
                state.allow_exit.store(true, Ordering::Release);
                handle.exit(state.exit_code.load(Ordering::Acquire));
            }
            Err(error) => {
                let mut locked = state.backend.lock().unwrap();
                if locked
                    .as_mut()
                    .is_some_and(|b| b.is_running().ok() == Some(false))
                {
                    locked.take();
                }
                drop(locked);
                state.stopping.store(false, Ordering::Release);
                if state.smoke_started.load(Ordering::Acquire) {
                    state.exit_code.store(1, Ordering::Release);
                    eprintln!("Native verification: service cleanup was not confirmed");
                }
                show_error(&handle, &error);
            }
        }
    });
}
fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let smoke = arguments == ["--smoke-test"];
    let ui_smoke = arguments == ["--ui-smoke-test"];
    if !arguments.is_empty() && !smoke && !ui_smoke {
        eprintln!("EX Agent desktop accepts no URLs, tokens or arbitrary service arguments.");
        std::process::exit(2);
    }
    let context = tauri::generate_context!();
    if smoke {
        let resources = tauri::utils::platform::resource_dir(
            context.package_info(),
            &tauri::utils::Env::default(),
        )
        .expect("Cannot locate application resources")
        .join("resources");
        if let Err(error) = bundle_smoke(&resources) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let state = Arc::new(State::default());
    if ui_smoke {
        state.exit_code.store(1, Ordering::Release);
    }
    let setup_state = state.clone();
    let finish_state = state.clone();
    let app=tauri::Builder::default()
        .setup(move |app| {
            let resources=app.path().resource_dir()?.join("resources");
            let data=if ui_smoke { std::env::temp_dir().join(format!("ex-agent-native-ui-{}",uuid::Uuid::new_v4())) }
                else { app.path().app_data_dir()? };
            let navigation_state=setup_state.clone();
            let loaded_state=setup_state.clone();
            let title_state=setup_state.clone();
            let window=WebviewWindowBuilder::new(app,"main",WebviewUrl::App("index.html".into()));
            #[cfg(target_os="macos")]
            let window=window.title_bar_style(tauri::TitleBarStyle::Transparent).hidden_title(true);
            window.title("EX Agent")
                .inner_size(1280.0,850.0).min_inner_size(820.0,580.0)
                .data_directory(data.join("webview"))
                .devtools(false)
                .on_navigation(move |url| local_navigation(url,&navigation_state.origin.lock().unwrap()))
                .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
                .on_download(|_,_|false)
                .on_page_load(move |window,payload| {
                    if ui_smoke && payload.event()==tauri::webview::PageLoadEvent::Finished
                        && loaded_state.origin.lock().unwrap().as_deref()==Some(&payload.url().origin().ascii_serialization())
                        && !loaded_state.smoke_started.swap(true,Ordering::AcqRel)
                    {
                        if window.eval(native_smoke_script()).is_err() {
                            loaded_state.smoke_finished.store(true,Ordering::Release);
                            stop_for_exit(window.app_handle(),&loaded_state);
                        }
                    }
                })
                .on_document_title_changed(move |window,title| {
                    if ui_smoke && (title=="EX_AGENT_NATIVE_SMOKE_PASS" || title=="EX_AGENT_NATIVE_SMOKE_FAIL") {
                        let passed=title=="EX_AGENT_NATIVE_SMOKE_PASS";
                        title_state.exit_code.store(if passed{0}else{1},Ordering::Release);
                        title_state.smoke_finished.store(true,Ordering::Release);
                        println!("{{\"nativeWebview\":\"{}\",\"checks\":[\"cookie-session\",\"csrf-origin\",\"session-create\",\"task-run\",\"submission-receipt\",\"event-cursor\",\"rendered-transcript\",\"confirmed-cleanup\"]}}",if passed{"passed"}else{"failed"});
                        let handle=window.app_handle().clone();let finish=title_state.clone();
                        // Keep the actual successful window visible for the CI capture.
                        thread::spawn(move || { thread::sleep(Duration::from_secs(8));stop_for_exit(&handle,&finish); });
                    }
                }).build()?;
            if ui_smoke {
                let timeout=setup_state.clone();let handle=app.handle().clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(120));
                    if !timeout.smoke_finished.load(Ordering::Acquire) {
                        eprintln!("Native authenticated task verification did not complete");
                        timeout.exit_code.store(1,Ordering::Release);stop_for_exit(&handle,&timeout);
                    }
                });
            }
            let handle=app.handle().clone();let state=setup_state.clone();
            thread::spawn(move || {
                match Backend::start(&resources,&data) {
                    Ok(mut service) => {
                        let origin=service.origin();
                        if state.stopping.load(Ordering::Acquire) {
                            let _=service.shutdown(Duration::from_secs(35));return;
                        }
                        let parsed=tauri::webview::Cookie::parse(service.session_cookie().to_owned());
                        let mut cookie=match parsed {
                            Ok(cookie)=>cookie,
                            Err(_)=>{let _=service.shutdown(Duration::from_secs(35));show_error(&handle,"Cannot establish the local browser session");return;}
                        };
                        // Cookie input is validated as host-only. Native WebView APIs require the
                        // numeric host to identify the cookie store before first navigation.
                        cookie.set_domain("127.0.0.1");
                        *state.origin.lock().unwrap()=Some(origin.clone());
                        *state.backend.lock().unwrap()=Some(service);
                        let result=handle.get_webview_window("main").ok_or("The application window is unavailable".to_string())
                            .and_then(|window| {
                                window.set_cookie(cookie).map_err(|_|"Cannot establish the local browser session".to_string())?;
                                window.navigate(origin.parse().map_err(|_|"Invalid owned local origin".to_string())?).map_err(|e|e.to_string())
                            });
                        if let Err(error)=result { show_error(&handle,&error);stop_for_exit(&handle,&state); }
                    }
                    Err(error)=>{
                        show_error(&handle,&error);
                        if ui_smoke { state.exit_code.store(1,Ordering::Release);state.smoke_finished.store(true,Ordering::Release);stop_for_exit(&handle,&state); }
                    }
                }
            });
            Ok(())
        })
        .build(context).expect("Cannot initialize EX Agent desktop");
    app.run(move |handle, event| match event {
        RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            api.prevent_close();
            stop_for_exit(handle, &finish_state);
        }
        RunEvent::ExitRequested { api, .. } if !finish_state.allow_exit.load(Ordering::Acquire) => {
            api.prevent_exit();
            stop_for_exit(handle, &finish_state);
        }
        _ => {}
    });
}
fn bundle_smoke(resources: &std::path::Path) -> Result<(), String> {
    let data =
        std::env::temp_dir().join(format!("ex-agent-native-package-{}", uuid::Uuid::new_v4()));
    let mut backend = Backend::start(resources, &data)?;
    let checked = backend.smoke_check();
    let stopped = backend.shutdown(Duration::from_secs(35));
    checked?;
    stopped?;
    let _ = std::fs::remove_dir_all(data);
    println!("{{\"package\":\"passed\",\"ownedService\":\"passed\",\"browserSession\":\"passed\",\"shutdown\":\"confirmed\"}}");
    Ok(())
}
fn native_smoke_script() -> &'static str {
    r#"(() => {
      const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
      const request = async (path, options = {}) => {
        const response = await fetch(path, { credentials: 'same-origin', cache: 'no-store', ...options });
        if (!response.ok) throw new Error('Native API verification failed: ' + response.status);
        return response.json();
      };
      const waitFor = async (read, message) => {
        const end = Date.now() + 30000;
        do { const value = read(); if (value) return value; await pause(50); } while (Date.now() < end);
        throw new Error(message);
      };
      const control = name => document.querySelector('[data-testid="' + name + '"]');
      (async () => {
        const boot = await request('/api/bootstrap');
        if (boot.product !== 'EX Agent' || !boot.authenticated || typeof boot.csrf_token !== 'string') throw new Error('Missing native session');
        if (document.cookie.includes('ex_agent_session=')) throw new Error('Native session is not HttpOnly');
        const refused = await fetch('/api/v1/sessions', {method:'POST', credentials:'same-origin', headers:{'Content-Type':'application/json'}, body:JSON.stringify({id:'missing-csrf',workspace:null,profile:'basic',connection:'mock',worker:null})});
        if (refused.status !== 403) throw new Error('Missing CSRF was not refused');
        // Exercise the shipped application controls, not a second API-only client.
        const create = await waitFor(() => { const node=control('new-session'); return node && !node.disabled && node; }, 'Native workspace did not become ready');
        create.click();
        await waitFor(() => control('session-model'), 'Native session dialog did not open');
        control('session-model').value='mock';
        control('session-profile').value='basic';
        control('session-profile').dispatchEvent(new Event('change',{bubbles:true}));
        control('session-environment').value='none';
        control('create-session').click();
        const id = await waitFor(() => {
          const value=new URLSearchParams(location.hash.slice(1)).get('session');
          return value && !document.querySelector('#modal').open && control('prompt') && !control('prompt').disabled && value;
        }, 'Native session was not selected');
        const prompt=control('prompt');prompt.value='/chain';prompt.dispatchEvent(new Event('input',{bubbles:true}));
        const send=await waitFor(() => { const node=control('send-task'); return node && !node.disabled && node; }, 'Native send control is unavailable');
        send.click();
        const end = Date.now() + 60000;
        let session;
        do {
          session = await request('/api/v1/sessions/' + id);
          if (session.request_id && session.state === 'completed' && session.cleanup_confirmed) break;
          if (['failed','cancelled','unknown'].includes(session.state) || Date.now() > end) throw new Error('Native task did not complete');
          await pause(100);
        } while (true);
        const receipt=await request('/api/v1/sessions/' + id + '/requests/' + session.request_id);
        if (!receipt.admitted || receipt.session_id!==id || receipt.request_id!==session.request_id || receipt.prompt!=='/chain') throw new Error('Native submission receipt mismatch');
        let cursor=0, count=0, prompts=0, page;
        do {
          page = await request('/api/v1/sessions/' + id + '/events?after=' + cursor + '&limit=100');
          for (const event of page.events) {
            if (event.version !== 2 || event.session_id !== id || event.sequence !== cursor + 1) throw new Error('Event cursor mismatch');
            if (event.event.kind==='user_message') { if (event.event.text!=='/chain') throw new Error('Unexpected native task input'); prompts++; }
            cursor=event.sequence;count++;
          }
          if (page.next_cursor !== cursor || (page.has_more && !page.events.length)) throw new Error('Event response cursor mismatch');
        } while (page.has_more);
        if (!count || prompts!==1 || !session.report?.final_answer?.includes('600')) throw new Error('Missing native task result');
        await waitFor(() => {
          const transcript=control('transcript');if (!transcript) return false;
          const messages=[...transcript.querySelectorAll('.message.assistant')];
          const order=[...transcript.children].filter(node=>node.matches('.tool-card,.message.assistant')).map(node=>node.matches('.tool-card')?'tool':'assistant');
          return transcript.textContent.includes('/chain') && messages.some(node=>node.textContent.includes('600')) && order.join(',')==='tool,tool,assistant';
        }, 'Native conversation did not render the authenticated task in order');
        const conversation=document.querySelector('#conversation');conversation.scrollTop=conversation.scrollHeight;
        await pause(200);
        document.title='EX_AGENT_NATIVE_SMOKE_PASS';
      })().catch(() => { document.title='EX_AGENT_NATIVE_SMOKE_FAIL'; });
    })();"#
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_is_bound_to_the_owned_origin() {
        let origin = Some("http://127.0.0.1:48123".to_string());
        assert!(local_navigation(
            &"http://127.0.0.1:48123/".parse().unwrap(),
            &origin
        ));
        for value in [
            "http://127.0.0.1:48124/",
            "http://localhost:48123/",
            "http://127.0.0.1.evil:48123/",
            "https://example.com/",
            "http://user@127.0.0.1:48123/",
            "file:///etc/passwd",
        ] {
            assert!(
                !local_navigation(&value.parse().unwrap(), &origin),
                "{value}"
            );
        }
    }
    #[test]
    fn loading_screen_does_not_allow_remote_navigation() {
        assert!(local_navigation(
            &"tauri://localhost/index.html".parse().unwrap(),
            &None
        ));
        assert!(!local_navigation(
            &"https://example.com".parse().unwrap(),
            &None
        ));
    }
}
