#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod backend;
mod exports;
use backend::Backend;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
struct State {
    backend: Mutex<Option<Backend>>,
    spawn_complete: AtomicBool,
    origin: Mutex<Option<String>>,
    stopping: AtomicBool,
    allow_exit: AtomicBool,
    smoke_started: AtomicBool,
    smoke_finished: AtomicBool,
    exports: exports::Exports,
    exit_code: AtomicI32,
}
impl State {
    fn shutdown_owned(
        &self,
        startup_timeout: Duration,
        shutdown_timeout: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + startup_timeout;
        while !self.spawn_complete.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return Err("Local service startup is still resolving ownership. Wait and close again; cleanup has not been confirmed.".into());
            }
            thread::sleep(Duration::from_millis(25));
        }
        self.backend
            .lock()
            .unwrap()
            .as_mut()
            .map(|backend| backend.shutdown(shutdown_timeout))
            .unwrap_or(Ok(()))
    }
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
        let outcome = state.shutdown_owned(Duration::from_secs(60), Duration::from_secs(35));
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
            let download_state=setup_state.clone();
            let window=WebviewWindowBuilder::new(app,"main",WebviewUrl::App("index.html".into()));
            #[cfg(target_os="macos")]
            let window=window.title_bar_style(tauri::TitleBarStyle::Transparent).hidden_title(true);
            window.title("EX Agent")
                .inner_size(1280.0,850.0).min_inner_size(820.0,580.0)
                .data_directory(data.join("webview"))
                .devtools(false)
                .initialization_script(exports::CAPABILITIES)
                .on_navigation(move |url| local_navigation(url,&navigation_state.origin.lock().unwrap()))
                .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
                .on_download(move |webview,event| {
                    let origin=download_state.origin.lock().unwrap().clone();
                    download_state.exports.handle(webview,event,origin.as_deref(),ui_smoke)
                })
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
                    if ui_smoke && (title=="EX_AGENT_NATIVE_SMOKE_PASS" || title=="EX_AGENT_NATIVE_SMOKE_FAIL" || title.starts_with("EX_AGENT_NATIVE_SMOKE_FAIL:")) {
                        let passed=title=="EX_AGENT_NATIVE_SMOKE_PASS" && title_state.exports.evidence().is_some();
                        title_state.exit_code.store(if passed{0}else{1},Ordering::Release);
                        title_state.smoke_finished.store(true,Ordering::Release);
                        println!("{}",serde_json::json!({"nativeWebview":if passed{"passed"}else{"failed"},"failedStage":title.strip_prefix("EX_AGENT_NATIVE_SMOKE_FAIL:"),"checks":["cookie-session","csrf-origin","native-controls","selected-conversation","visible-result","session-create","task-run","submission-receipt","event-cursor","rendered-transcript","conversation-export","confirmed-cleanup"],"conversationExport":title_state.exports.evidence()}));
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
                match Backend::spawn(&resources,&data) {
                    Ok(service) => {
                        // Register ownership before readiness/bootstrap can fail or a close
                        // request can finish. Failed startup keeps the child in State.
                        let mut owned=state.backend.lock().unwrap();
                        *owned=Some(service);
                        state.spawn_complete.store(true,Ordering::Release);
                        let service=owned.as_mut().unwrap();
                        let ready=service.initialize(||state.stopping.load(Ordering::Acquire))
                            .and_then(|()| {
                                tauri::webview::Cookie::parse(service.session_cookie().to_owned())
                                    .map(|mut cookie| {
                                        // Input is validated host-only. Native stores require the
                                        // numeric host before their first real navigation.
                                        cookie.set_domain("127.0.0.1");
                                        (service.origin(),cookie)
                                    }).map_err(|_|"Cannot establish the local browser session".to_string())
                            });
                        drop(owned);
                        match ready {
                            Ok((origin,cookie)) => {
                                if state.stopping.load(Ordering::Acquire) { return; }
                                *state.origin.lock().unwrap()=Some(origin.clone());
                                let result=handle.get_webview_window("main").ok_or("The application window is unavailable".to_string())
                                    .and_then(|window| {
                                        window.set_cookie(cookie).map_err(|_|"Cannot establish the local browser session".to_string())?;
                                        window.navigate(origin.parse().map_err(|_|"Invalid owned local origin".to_string())?).map_err(|e|e.to_string())
                                    });
                                if let Err(error)=result { show_error(&handle,&error);stop_for_exit(&handle,&state); }
                            }
                            Err(error) => {
                                show_error(&handle,&error);
                                if ui_smoke {
                                    state.exit_code.store(1,Ordering::Release);
                                    state.smoke_finished.store(true,Ordering::Release);
                                    stop_for_exit(&handle,&state);
                                }
                            }
                        }
                    }
                    Err(error)=>{
                        // No process was spawned; publish that result before permitting exit.
                        state.spawn_complete.store(true,Ordering::Release);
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
    let mut backend = Backend::spawn(resources, &data)?;
    let checked = backend
        .initialize(|| false)
        .and_then(|()| backend.smoke_check());
    let stopped = backend.shutdown(Duration::from_secs(35));
    checked?;
    stopped?;
    let _ = std::fs::remove_dir_all(data);
    println!("{{\"package\":\"passed\",\"ownedService\":\"passed\",\"browserSession\":\"passed\",\"shutdown\":\"confirmed\"}}");
    Ok(())
}
fn native_smoke_script() -> &'static str {
    r#"(() => {
      let stage='bootstrap';
      const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
      const visible = element => {
        if (!element || element.hidden || getComputedStyle(element).visibility === 'hidden') return false;
        const rect = element.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0 && rect.bottom > 0 && rect.right > 0
          && rect.top < innerHeight && rect.left < innerWidth;
      };
      const waitFor = async (predicate, description, budget = 30000) => {
        const deadline = Date.now() + budget;
        do {
          const value = predicate();
          if (value) return value;
          if (Date.now() > deadline) throw new Error(description);
          await pause(100);
        } while (true);
      };
      const control = async selector => waitFor(() => {
        const element = document.querySelector(selector);
        return visible(element) && !element.disabled ? element : null;
      }, 'Native control unavailable: ' + selector);
      const request = async path => {
        const response = await fetch(path, { credentials: 'same-origin', cache: 'no-store' });
        if (!response.ok) throw new Error('Native read verification failed: ' + response.status);
        return response.json();
      };
      (async () => {
        const boot = await request('/api/bootstrap');
        if (boot.product !== 'EX Agent' || !boot.authenticated || typeof boot.csrf_token !== 'string') throw new Error('Missing native session');
        if (document.cookie.includes('ex_agent_session=')) throw new Error('Native session is not HttpOnly');
        const refused = await fetch('/api/v1/sessions', {method:'POST', credentials:'same-origin',
          headers:{'Content-Type':'application/json'}, body:JSON.stringify({id:'missing-csrf',workspace:null,profile:'basic',connection:'mock',worker:null})});
        if (refused.status !== 403) throw new Error('Missing CSRF was not refused');
        stage='session-controls';
        // Exercise the workbench's real controls. Only read-only API calls below
        // supplement visible UI acceptance with durable identity/cursor evidence.
        (await control('[data-testid="new-session"]')).click();
        const model = await control('[data-testid="session-model"]');
        const profile = await control('[data-testid="session-profile"]');
        model.value='mock';model.dispatchEvent(new Event('change',{bubbles:true}));
        profile.value='basic';profile.dispatchEvent(new Event('change',{bubbles:true}));
        if (model.value !== 'mock' || profile.value !== 'basic') throw new Error('Offline native profile unavailable');
        (await control('[data-testid="create-session"]')).click();
        const selected = await waitFor(() => document.querySelector('[data-testid="session-item"][aria-current="page"]'), 'Created conversation was not selected');
        const id=selected.dataset.session;
        if (!/^[A-Za-z0-9_-]+$/.test(id)) throw new Error('Invalid selected conversation');
        const prompt=await control('[data-testid="prompt"]');
        stage='task-controls';
        prompt.focus();prompt.value='/chain';prompt.dispatchEvent(new Event('input',{bubbles:true}));
        (await control('[data-testid="send-task"]')).click();
        await waitFor(() => {
          const status=document.querySelector('#task-pill .state-completed');
          const result=[...document.querySelectorAll('#transcript .message.assistant .message-body')]
            .find(item => item.textContent.includes('600'));
          const original=[...document.querySelectorAll('#transcript .message.user .message-body')]
            .some(item => item.textContent === '/chain');
          const current=document.querySelector('[data-testid="session-item"][aria-current="page"]');
          return visible(status) && visible(result) && original && current?.dataset.session === id;
        }, 'Actual native task/result did not become visible', 60000);
        stage='durable-task';
        const session=await request('/api/v1/sessions/' + id);
        if (session.id !== id || session.state !== 'completed' || !session.cleanup_confirmed
            || typeof session.request_id !== 'string' || !session.report?.final_answer?.includes('600')) throw new Error('Native durable task outcome mismatch');
        stage='submission-receipt';
        const receipt=await request('/api/v1/sessions/' + id + '/requests/' + session.request_id);
        if (!receipt.admitted || receipt.session_id!==id || receipt.request_id!==session.request_id || receipt.prompt!=='/chain') throw new Error('Native submission receipt mismatch');
        stage='event-cursor';
        let cursor=0,count=0,prompts=0,page;

        do {
          page=await request('/api/v1/sessions/' + id + '/events?after=' + cursor + '&limit=100');
          for (const event of page.events) {
            if (event.version !== 2 || event.session_id !== id || event.sequence !== cursor + 1) throw new Error('Event cursor mismatch');
            if (event.event.kind==='user_message') { if (event.event.text!=='/chain') throw new Error('Unexpected native task input'); prompts++; }
            cursor=event.sequence;count++;
          }
          if (page.next_cursor !== cursor || (page.has_more && !page.events.length)) throw new Error('Event response cursor mismatch');
        } while (page.has_more);
        if (!count || prompts!==1) throw new Error('Missing native task events');
        stage='transcript-order';
        await waitFor(() => {
          const transcript=document.querySelector('[data-testid="transcript"]');
          if (!transcript) return false;
          const order=[...transcript.children].filter(node=>node.matches('.tool-card,.message.assistant'))
            .map(node=>node.matches('.tool-card')?'tool':'assistant');
          return order.join(',')==='tool,tool,assistant';
        }, 'Native tool and assistant transcript order is incorrect');

        stage='export-capability';
        if (window.__EX_AGENT_NATIVE_CAPABILITIES__?.conversationExport !== 'downloads') throw new Error('Native export capability is missing');
        stage='export-options';
        (await control('[data-testid="session-options"]')).click();
        const exported=new Promise((resolve,reject) => {
          const timer=setTimeout(() => reject(new Error('Native export did not finish')),30000);
          window.addEventListener('ex-agent-export-result', event => {
            clearTimeout(timer);
            if(event.detail?.status==='saved' && typeof event.detail.path==='string' && event.detail.path.endsWith('.md')) resolve(event.detail);
            else reject(new Error('Native export failed'));
          }, {once:true});
        });
        stage='export-download';
        (await control('[data-testid="export-conversation"]')).click();
        const saved=await exported;
        stage='export-result-ui';
        await waitFor(() => document.querySelector('#toast')?.dataset.exportState==='saved'
          && document.querySelector('#toast').textContent.includes(saved.path), 'Native export result did not reach the UI');
        (await control('#modal .modal-header [data-action="close-modal"]')).click();

        prompt.blur();
        await pause(1800);
        document.title='EX_AGENT_NATIVE_SMOKE_PASS';
      })().catch(() => { document.title='EX_AGENT_NATIVE_SMOKE_FAIL:'+stage; });
    })();"#
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn early_close_waits_for_owned_child_registration_and_real_exit() {
        let state = Arc::new(State::default());
        state.stopping.store(true, Ordering::Release);
        let closing = state.clone();
        let (send, receive) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            send.send(closing.shutdown_owned(Duration::from_secs(5), Duration::from_secs(5)))
                .unwrap();
        });
        assert!(
            receive.recv_timeout(Duration::from_millis(100)).is_err(),
            "A close must not report cleanup before startup resolves child ownership"
        );
        let backend = Backend::waiting_test_child();
        *state.backend.lock().unwrap() = Some(backend);
        state.spawn_complete.store(true, Ordering::Release);
        receive
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert!(
            !state
                .backend
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .is_running()
                .unwrap(),
            "Shutdown success requires the actual owned child to exit after stdin EOF"
        );
    }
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
