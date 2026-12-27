import { SESSION_STATES, isActive, needsAttention, safeId, utf8Length, newId, escapeHtml as h, sessionTitle, filterSessions, sessionEnvironment, groupSessionsByEnvironment, projectTaskBoard, capabilityConfig, capabilityInventory, filterCapabilityTools, projectAuthorizationHistory, projectChanges, filterChangeRecords, projectDiffLines, validateEventPage, receiptMatches, projectEvents, currentRunProjection, projectRunActivity, projectRunUsage, configuredReasoningEffort, eventLabel, parseRoute, isDetailView, workspaceLayout, keyboardViewport, formatJson, recordObject, isPreAdmissionRefusal, toolPartText, findTranscriptMatches, normalizeInteractionPreferences, shouldSubmitComposer } from './domain.js';
import { markdown } from './markdown.js';
import { translator } from './i18n.js';

function exAgentApp() {
  const app = document.querySelector('#app');
  const modal = document.querySelector('#modal');
  const toastNode = document.querySelector('#toast');
  // Android can publish this read-only presentation contract after page load.
  // Read it at the action boundary instead of caching an early browser default.
  const nativeCapabilities = () => window.__EX_AGENT_NATIVE_CAPABILITIES__?.version === 1 ? window.__EX_AGENT_NATIVE_CAPABILITIES__ : null;
  let nativeExportFailed = false;
  const exportMode = () => {
    const native=nativeCapabilities();
    return native ? (native.conversationExport==='downloads'&&!nativeExportFailed?'downloads':'preview') : 'browser';
  };
  let pendingExport = null;
  const icons = {
    plus:'<path d="M12 5v14M5 12h14"/>',
    search:'<circle cx="10.8" cy="10.8" r="6.8"/><path d="m16 16 4.5 4.5"/>',
    chat:'<path d="M21 11.5a8.5 8.5 0 0 1-8.5 8.5H7l-4 2v-6a8.5 8.5 0 1 1 18-4.5Z"/><path d="M7.5 10h9M7.5 14h6"/>',
    menu:'<path d="M4 6h16M4 12h16M4 18h16"/>',
    close:'<path d="m6 6 12 12M6 18 18 6"/>',
    settings:'<path d="m10 3-.7 2.1-2 .9-2.1-.5-1.5 2.6L5.3 10v2L3.7 14l1.5 2.6 2.1-.5 2 .9.7 2.1h3l.7-2.1 2-.9 2.1.5 1.5-2.6-1.6-2v-2l1.6-1.9-1.5-2.6-2.1.5-2-.9L13 3z"/><circle cx="11.5" cy="11" r="3"/>',
    arrow:'<path d="M12 19V5m-6 6 6-6 6 6"/>',
    down:'<path d="M12 5v14m-6-6 6 6 6-6"/>',
    chevron:'<path d="m9 5 7 7-7 7"/>',
    chevronDown:'<path d="m6 9 6 6 6-6"/>',
    panel:'<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M15 4v16"/>',
    code:'<path d="m8 7-5 5 5 5m8-10 5 5-5 5m-3-13-2 20"/>',
    file:'<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9zM14 3v6h6M8 13h8M8 17h6"/>',
    spark:'<path d="m12 3 2.5 6.5L21 12l-6.5 2.5L12 21l-2.5-6.5L3 12l6.5-2.5z"/>',
    lock:'<rect x="5" y="10" width="14" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3M12 14v3"/>',
    globe:'<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c5 5 5 13 0 18-5-5-5-13 0-18"/>',
    shield:'<path d="m12 3 8 3v6c0 5-8 9-8 9s-8-4-8-9V6z"/><path d="m8 12 3 3 5-6"/>',
    tool:'<path d="M14 5a5 5 0 0 0-6 6L3 16a3 3 0 0 0 4 4l5-5a5 5 0 0 0 6-6l-3 3-3-3z"/>',
    stop:'<rect x="6" y="6" width="12" height="12" rx="2"/>',
    activity:'<path d="M3 12h4l3-8 4 16 3-8h4"/>',
    check:'<path d="m5 12 4 4L19 6"/>',
    box:'<path d="m12 3 9 5v9l-9 5-9-5V8zM3 8l9 5 9-5M12 13v9M7 5.8l10 5.5"/>',
    more:'<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
    sun:'<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.5 1.5M17.5 17.5 19 19M19 5l-1.5 1.5M6.5 17.5 5 19"/>',
    moon:'<path d="M20.5 13.5A9 9 0 0 1 10.5 3a9 9 0 1 0 10 10.5Z"/>',
    monitor:'<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
    warning:'<path d="M10.2 4.8 2.6 18a2 2 0 0 0 1.7 3h15.4a2 2 0 0 0 1.7-3L13.8 4.8a2 2 0 0 0-3.6 0Z"/><path d="M12 9v5M12 17v.1"/>',
    refresh:'<path d="M20 7v5h-5M4 17v-5h5"/><path d="M6 7a7 7 0 0 1 11.5-2L20 8M4 16l2.5 3A7 7 0 0 0 18 17"/>',
    folder:'<path d="M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
    logout:'<path d="M9 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h4M14 8l5 4-5 4M8 12h11"/>',
    copy:'<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3"/>',
    download:'<path d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4"/>',
    archive:'<path d="M4 8h16v12H4zM3 4h18v4H3zM9 12h6"/>',
    edit:'<path d="m16 3 5 5-12 12H4v-5zM13 6l5 5"/>',
    pin:'<path d="m15 3 6 6-4 1-3 5-2-2-6 6m3-9 5-3z"/>',
    focus:'<path d="M8 3H3v5M16 3h5v5M21 16v5h-5M8 21H3v-5"/>',
    sidebar:'<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9 4v16"/>',
    diff:'<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9zM14 3v6h6M8 13h6M11 10v6M8 18h6"/>'
  };
  const icon = (name, extra = '') => `<svg ${extra} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${icons[name] ?? icons.chat}</svg>`;
  const readStorage = (kind,key,fallback) => { try { return JSON.parse(window[kind].getItem(key)) ?? fallback; } catch { return fallback; } };
  const writeStorage = (kind,key,value) => { try { window[kind].setItem(key,JSON.stringify(value)); } catch {} };
  const preferences = readStorage('localStorage','ex-agent:preferences',{});
  let rememberedContext = readStorage('localStorage','ex-agent:context:v1',null);
  const savedPins = readStorage('localStorage','ex-agent:pins:v1',[]);
  const pinnedSessions = new Set(Array.isArray(savedPins)?savedPins.filter(safeId):[]);
  const savedLayout=readStorage('localStorage','ex-agent:layout:v1',{});
  const savedGroups=readStorage('localStorage','ex-agent:collapsed-environments:v1',[]);
  const collapsedGroups=new Set(Array.isArray(savedGroups)?savedGroups.filter(key=>typeof key==='string'):[]);
  let language = ['zh','en'].includes(preferences.language) ? preferences.language : (navigator.language.toLowerCase().startsWith('zh')?'zh':'en');
  let theme = ['system','light','dark'].includes(preferences.theme) ? preferences.theme : 'system';
  let interaction = normalizeInteractionPreferences(preferences);
  const modifierKey = /Mac|iPhone|iPad|iPod/.test(navigator.platform??'') ? '⌘' : 'Ctrl';
  const modifiedKey = key => modifierKey+' + '+key;
  const sendKey = () => interaction.sendMode==='enter'?'Enter':modifiedKey('Enter');
  let t = translator(language);
  const initial = parseRoute(location.hash);
  const state = {
    authenticated:false,csrf:null,version:'',catalog:null,entries:[],pageCursor:null,hasMore:false,loadedPages:0,
    selectedId:initial.session,view:null,events:[],cursor:0,eventError:false,historyLimited:false,cards:[],
    tab:initial.view,inspector:isDetailView(initial.view)||savedLayout?.inspector===true,inspectorTab:isDetailView(initial.view)?initial.view:'details',query:'',filter:'all',authEpoch:0,selectionEpoch:0,
    busy:false,syncing:false,syncEpoch:0,listLoading:false,connection:'checking',lastListRefresh:0,loadError:null,
    navigationCollapsed:savedLayout?.navigationCollapsed===true,inspectorWidth:Number.isFinite(savedLayout?.inspectorWidth)?savedLayout.inspectorWidth:360,focusRestore:null,
    composerContext:readStorage('sessionStorage','ex-agent:composer-context:v1',null),homeCreate:null,createError:null,environmentGroups:[],
    drafts:readStorage('sessionStorage','ex-agent:drafts',{}),submissions:readStorage('sessionStorage','ex-agent:submissions',{}),
    readingPositions:new Map(),pendingReading:null,followLatest:true,newContent:false,historyHasMore:true,adjustingScroll:false,
    find:{open:false,query:'',key:null,matches:[],opener:null},
    activityFilter:'all',activityScope:null,
    changeReview:{scope:null,kind:'all',file:'',openById:new Map()},
    uncertainActions:new Map(),admittedRequests:new Map(),seenCursors:new Map(),commandIndex:0,commandMatches:[],modalContext:null,opener:null,toastTimer:null,modalVersion:0,settingsSection:'general',
  };
  state.drafts=recordObject(state.drafts);
  state.submissions=recordObject(state.submissions);
  for (const [id,item] of Object.entries(state.submissions)) {
    if (!safeId(id) || !item || !safeId(item.requestId) || item.sessionId!==id || typeof item.prompt!=='string' || utf8Length(item.prompt)>4194304) delete state.submissions[id];
  }
  const isMobile = () => window.innerWidth<=760;
  const atLatest = box => box.scrollHeight-box.scrollTop-box.clientHeight<=8;
  const $ = selector => document.querySelector(selector);
  const label = name => h(t(name));
  const button = (action,name,options={}) => `<button type="button" class="button ${options.className??''}" data-action="${action}" ${options.disabled?'disabled':''} ${options.testId?`data-testid="${options.testId}"`:''}>${options.icon?icon(options.icon):''}${label(name)}</button>`;
  const iconButton = (action,name,iconName,extra='') => `<button type="button" class="icon-button" data-action="${action}" aria-label="${label(name)}" title="${label(name)}" ${extra}>${icon(iconName)}</button>`;
  const pill = status => `<span class="pill state-${SESSION_STATES.has(status)||status==='connected'?status:'idle'}"><span class="status-dot"></span>${h(t(status))}</span>`;
  const entry = () => state.entries.find(item=>item.config.id===state.selectedId);
  const currentDraft = () => typeof state.drafts[state.selectedId??'@new']==='string' ? state.drafts[state.selectedId??'@new'] : '';
  const currentSubmission = () => state.submissions[state.selectedId]??null;
  const awaitingAdmissionView = () => state.admittedRequests.get(state.selectedId)??null;
  const currentProjection = () => {
    if(awaitingAdmissionView())return currentRunProjection(null,[]);
    const submission=currentSubmission();
    if(submission&&state.view?.request_id!==submission.requestId)return {...currentRunProjection(null,[]),phase:state.busy?'synchronizing':'unknown'};
    return currentRunProjection(state.view,state.events);
  };
  const setHtml = (node,html) => { if (node && node.dataset.rendered!==html) { node.innerHTML=html;node.dataset.rendered=html; } };
  const savePreferences = () => writeStorage('localStorage','ex-agent:preferences',{language,theme,...interaction});
  const applyReadingPreferences = () => {
    document.documentElement.style.setProperty('--chat-font-size',interaction.chatFontSize+'px');
    document.documentElement.style.setProperty('--code-font-size',interaction.codeFontSize+'px');
  };
  const applyTheme = () => {
    const effective=theme==='system'?(matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'):theme;
    document.documentElement.dataset.theme=effective;
    document.documentElement.lang=language==='zh'?'zh-CN':'en';
    $('meta[name="theme-color"]').content=effective==='dark'?'#11131b':'#f7f8fb';
    applyReadingPreferences();savePreferences();
  };
  applyTheme();
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change',applyTheme);
  function notify(message) {
    clearTimeout(state.toastTimer);toastNode.textContent=message;toastNode.hidden=false;
    state.toastTimer=setTimeout(()=>{toastNode.hidden=true;},4500);
  }
  function saveDraft() {
    const input=$('#prompt');
    if(input)state.drafts[state.selectedId??'@new']=input.value;
    writeStorage('sessionStorage','ex-agent:drafts',state.drafts);
  }
  function captureComposerEditingPosition() {
    const input=$('#prompt');
    return input?{id:state.selectedId,auth:state.authEpoch,value:input.value,start:input.selectionStart,end:input.selectionEnd,direction:input.selectionDirection,scrollTop:input.scrollTop}:null;
  }
  function restoreComposerEditingPosition(position) {
    const input=$('#prompt');
    if(!input||!position||position.id!==state.selectedId||position.auth!==state.authEpoch||position.value!==input.value)return;
    input.setSelectionRange(position.start,position.end,position.direction);input.scrollTop=position.scrollTop;
  }
  function rememberSubmissions() { writeStorage('sessionStorage','ex-agent:submissions',state.submissions); }
  function failureText(error) {
    if(error?.code==='unauthorized')return t('authenticationRequired');
    if(error?.code==='transport_unknown')return t('networkError');
    if(error?.code==='invalid_response')return t('invalidResponse');
    return error?.message||t('networkError');
  }
  class RequestError extends Error {
    constructor(code,message,status=0){super(message);this.code=code;this.status=status;}
  }
  async function request(path,{method='GET',body,auth=true,timeout=30000}={}) {
    const epoch=state.authEpoch;
    const controller=new AbortController();
    const timer=setTimeout(()=>controller.abort(),timeout);
    const headers={'Accept':'application/json'};
    if(body!==undefined)headers['Content-Type']='application/json';
    if(method==='POST'&&path!=='/api/auth'&&state.csrf)headers['X-EX-Agent-CSRF']=state.csrf;
    try {
      let response;
      try { response=await fetch(path,{method,body:body===undefined?undefined:JSON.stringify(body),headers,credentials:'same-origin',cache:'no-store',redirect:'error',signal:controller.signal}); }
      catch { throw new RequestError('transport_unknown',t('networkError')); }
      const reader=response.body?.getReader();
      if(!reader)throw new RequestError('invalid_response',t('invalidResponse'),response.status);
      const chunks=[];let size=0;
      while(true){let item;try{item=await reader.read();}catch{throw new RequestError('transport_unknown',t('networkError'));}
        if(item.done)break;size+=item.value.byteLength;
        if(size>8388608){controller.abort();throw new RequestError('invalid_response',t('invalidResponse'),response.status);}
        chunks.push(item.value);
      }
      const bytes=new Uint8Array(size);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.byteLength;}
      let value;try{value=JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));}catch{throw new RequestError('invalid_response',t('invalidResponse'),response.status);}
      if(epoch!==state.authEpoch)throw new RequestError('stale_context','stale_context');
      if(!response.ok){
        if(!value||typeof value.code!=='string'||typeof value.message!=='string')throw new RequestError('invalid_response',t('invalidResponse'),response.status);
        if(response.status===401&&auth&&state.authenticated)requireAuthentication();
        throw new RequestError(value?.code??'service_error',value?.message??t('networkError'),response.status);
      }
      return value;
    } finally { clearTimeout(timer); }
  }
  function requireAuthentication() {
    saveDraft();state.authenticated=false;state.csrf=null;state.authEpoch++;state.selectionEpoch++;state.syncing=false;state.busy=false;
    state.homeCreate=null;state.createError=null;
    closeModal(false);renderLogin(t('authenticationRequired'));
  }
  function renderLogin(message='') {
    app.innerHTML=`<main class="login-page">
      <section class="login-story">
        <div class="wordmark"><img src="/icon.svg" alt=""><span>EX Agent</span><span class="product-sub">WORKSPACE</span></div>
        <div class="login-hero"><img class="hero-symbol" src="/icon.svg" alt=""><h1>${label('tagline')}</h1><p>${label('welcomeBody')}</p></div>
        <div class="login-points"><span>${icon('chat')}${label('conversation')}</span><span>${icon('shield')}${label('review')}</span><span>${icon('activity')}${label('activity')}</span></div>
        <div class="login-footer"><span>EX Agent</span><span>${h(state.version)}</span><a href="https://github.com/xzcode/ex-agent" target="_blank" rel="noopener noreferrer">GitHub</a></div>
      </section>
      <section class="login-form-side"><div class="login-options">${iconButton('toggle-language','language','globe')}${iconButton('toggle-theme','appearance',theme==='dark'?'moon':'sun')}</div>
        <form id="login-form" class="login-card"><h2>${label('connectTitle')}</h2><p>${label('connectBody')}</p>
          <div class="login-source">${icon('globe')}<span>${h(location.origin)}</span></div>
          <div class="field"><label for="access-token">${label('accessToken')}</label><input id="access-token" data-testid="access-token" name="access-token" type="password" autocomplete="current-password" autocapitalize="off" spellcheck="false" required minlength="32" maxlength="4096" placeholder="${label('accessPlaceholder')}"></div>
          <div id="login-error" class="form-error" role="alert" ${message?'':'hidden'}>${h(message)}</div>
          <button type="submit" class="button primary wide" data-testid="connect-workspace">${icon('arrow')}${label('connect')}</button>
          <div class="private-note">${icon('lock')}<span>${label('privateAccess')}</span></div>
        </form>
      </section></main>`;
    $('#login-form').addEventListener('submit',async event=>{
      event.preventDefault();const input=$('#access-token');const token=input.value;const submit=$('[data-testid="connect-workspace"]');const error=$('#login-error');
      submit.disabled=true;error.hidden=true;
      try{
        const result=await request('/api/auth',{method:'POST',body:{token},auth:false});
        input.value='';
        acceptBootstrap(result);
        if(!state.authenticated)throw new RequestError('unauthorized',t('invalidAuth'),401);
        await enterWorkspace();
      }catch(e){if(e.code!=='stale_context'){error.textContent=e.status===401?t('invalidAuth'):failureText(e);error.hidden=false;input.focus();}}
      finally{if(submit.isConnected)submit.disabled=false;}
    });
  }
  function acceptBootstrap(value) {
    if(!value||value.product!=='EX Agent'||value.api_version!==1||typeof value.authenticated!=='boolean'||(value.authenticated&&typeof value.csrf_token!=='string'))throw new RequestError('invalid_response',t('invalidResponse'));
    state.version=String(value.version??'');state.authenticated=value.authenticated;state.csrf=value.authenticated?value.csrf_token:null;
  }
  async function bootstrap() {
    try{
      const data=await request('/api/bootstrap',{auth:false});acceptBootstrap(data);
      if(state.authenticated)await enterWorkspace();else renderLogin();
    }catch(error){renderLogin(failureText(error));}
  }
  function renderShell() {
    saveDraft();
    app.innerHTML=`<div class="shell">
      <button class="navigation-backdrop" data-action="close-navigation" aria-label="${label('hideNavigation')}"></button>
      <aside id="session-navigation" class="sidebar" tabindex="-1" aria-label="${label('sessions')}">
        <div class="sidebar-top"><div class="wordmark"><img src="/icon.svg" alt=""><span>EX Agent</span></div>
          <div class="sidebar-actions">${button('new-draft','newTask',{className:'subtle',icon:'plus',testId:'new-session-sidebar'})}${iconButton('command','searchSessions','search')}</div>
        </div>
        <div class="session-search">${icon('search')}<input id="session-search" type="search" placeholder="${label('searchSessions')}" aria-label="${label('searchSessions')}" autocomplete="off" value="${h(state.query)}"></div>
        <div class="session-heading"><strong>${label('projectsAndChats')}</strong><span id="session-count"></span>${iconButton('environment-menu','projectDisplayOptions','more','data-testid="environment-menu"')}</div>
        <button type="button" class="task-board-trigger" id="task-board-trigger" data-testid="task-board-trigger" data-action="task-board"></button>
        <div id="session-filters" class="session-filters"></div>
        <div id="session-list" data-testid="session-list" class="sessions-list" aria-live="off"></div>
        <div class="sidebar-bottom"><button type="button" class="button subtle" data-action="settings"><span class="button-label">${icon('settings')}${label('settings')}</span><span class="version">${h(state.version)}</span></button></div>
      </aside>
      <main class="main">
        <header class="topbar">
          ${iconButton('open-navigation','openSessions','menu','data-layout="mobile-only" data-testid="open-navigation" aria-controls="session-navigation"')}
          ${iconButton('toggle-navigation','toggleNavigation','sidebar','data-layout="desktop-only" data-testid="toggle-navigation"')}
          <img src="/icon.svg" class="mobile-brand" alt="">
          <div class="topbar-title"><strong id="session-name">EX Agent</strong><small id="session-context">${label('tagline')}</small></div>
          <div class="topbar-tools"><button type="button" id="connection-badge" class="connection-badge" data-action="refresh" aria-label="${label('refreshState')}"></button><span id="task-pill"></span><span class="topbar-separator"></span>
            ${iconButton('new-session','newSession','plus','data-testid="new-session"')}
            ${iconButton('find-conversation','findConversation','search','data-testid="find-conversation"')}
            ${iconButton('toggle-inspector','showInspector','panel','data-testid="toggle-inspector"')}
            ${iconButton('focus-conversation','focusConversation','focus','data-layout="desktop-only" data-testid="focus-conversation"')}
            ${iconButton('session-options','sessionOptions','more','data-testid="session-options"')}
            ${iconButton('settings','settings','settings','data-testid="settings"')}
          </div>
        </header>
        <div id="workspace" class="workspace">
          <section class="chat-column">
            <div id="conversation-find" class="conversation-find" role="search" aria-label="${label('findConversation')}" hidden><div class="search-field">${icon('search')}<input id="conversation-find-input" data-testid="conversation-find-input" type="search" aria-label="${label('findConversation')}" placeholder="${label('findPlaceholder')}" autocomplete="off"></div><span id="find-count" class="find-count" role="status"></span>${iconButton('find-prev','previousMatch','arrow')}${iconButton('find-next','nextMatch','down')}${iconButton('close-find','close','close')}<p id="find-scope" class="find-scope"></p></div>
            <div class="conversation-viewport"><div id="conversation" class="conversation-scroll" tabindex="-1" role="log" aria-label="${label('conversation')}"><div id="transcript" data-testid="transcript" class="conversation-inner"></div></div>
            <button id="jump-latest" class="jump-latest" data-action="jump-latest" hidden>${icon('down')}<span>${label('jumpLatest')}</span></button></div>
            <div class="composer-zone"><div class="composer-wrap"><div id="composer-banners"></div>
              <div id="composer-context" class="composer-context composer-scope" data-testid="composer-context"></div>
              <form id="composer-form" class="composer">
                <textarea id="prompt" data-testid="prompt" rows="2" spellcheck="true" placeholder="${label('promptPlaceholder')}" aria-label="${label('promptPlaceholder')}" aria-describedby="composer-input-hint"></textarea>
                <div class="composer-bottom">${iconButton('composer-actions','composerActions','plus','id="composer-actions" data-testid="composer-actions"')}<button type="button" class="context-control" data-action="composer-picker" data-kind="profile" id="profile-control" data-testid="composer-profile"></button><span class="spacer"></span><button type="button" class="model-control" data-action="composer-picker" data-kind="model" id="model-control" data-testid="model-control">${icon('spark')}<span>${label('chooseModel')}</span>${icon('chevronDown')}</button><div id="run-control"></div></div>
              </form>
              <div id="composer-footer" class="composer-footer"><span class="draft-label">${label('draftSaved')}</span><button type="button" id="composer-input-hint" class="shortcut-hint" data-action="show-shortcuts" data-testid="send-key-hint" title="${label('shortcuts')}"></button></div>
              <div id="demo-note" class="demo-note" hidden></div>
              <div id="composer-suggestions" class="composer-suggestions"></div>
            </div></div>
          </section>
          <div id="inspector-resizer" class="inspector-resizer" data-testid="resize-inspector" role="separator" aria-orientation="vertical" aria-label="${label('resizeInspector')}" tabindex="0"></div>
          <aside id="inspector" class="inspector" aria-label="${label('details')}">
            <div class="inspector-header"><strong>${label('details')}</strong>${iconButton('toggle-inspector','hideInspector','close','data-layout="desktop-only"')}</div>
            <div id="inspector-tabs" class="inspector-tabs"></div><div id="inspector-content" class="inspector-content"></div>
          </aside>
        </div>
      </main>
      <nav class="mobile-navigation" aria-label="${label('showNavigation')}">
        ${[['sessions','chat'],['conversation','spark'],['activity','activity'],['results','box']].map(([name,iconName])=>`<button type="button" data-action="mobile-tab" data-tab="${name}" data-testid="mobile-${name}">${icon(iconName)}<span>${label(name)}</span></button>`).join('')}
      </nav>
    </div>`;
    // Duplicate class attributes are avoided by applying layout classes after rendering.
    $('[data-action="open-navigation"]').classList.add('mobile-only');
    $('[data-action="toggle-navigation"]').classList.add('desktop-only','navigation-toggle');
    $('[data-action="focus-conversation"]').classList.add('desktop-only');
    $('#composer-actions').classList.add('command-trigger');
    $('#inspector [data-action="toggle-inspector"]').classList.add('desktop-only');
    $('#prompt').value=currentDraft();
    $('#conversation-find-input').value=state.find.query;
    $('#prompt').addEventListener('input',()=>{saveDraft();resizeComposer();updateSendAvailability();});
    $('#prompt').addEventListener('keydown',event=>{
      if(event.isComposing||event.keyCode===229||event.repeat)return;
      if(shouldSubmitComposer(event,interaction.sendMode)){event.preventDefault();submitTask();}
      else if(event.key==='ArrowUp'&&!event.metaKey&&!event.ctrlKey&&!event.altKey&&!event.shiftKey&&event.target.value===''){
        if(restorePrompt())event.preventDefault();
      }
    });
    $('#composer-form').addEventListener('submit',event=>{event.preventDefault();submitTask();});
    $('#session-search').addEventListener('input',event=>{state.query=event.target.value;renderSessions();});
    $('#conversation').addEventListener('scroll',()=>{
      if(state.adjustingScroll||state.pendingReading)return;
      const box=$('#conversation');state.followLatest=atLatest(box);
      if(state.followLatest)state.newContent=false;
      updateJump();saveReadingPosition();
    });
    for(const type of ['wheel','touchstart','pointerdown','keydown'])$('#conversation').addEventListener(type,()=>{state.pendingReading=null;},{passive:true});
    $('#conversation-find-input').addEventListener('input',event=>{state.find.query=event.target.value;state.find.key=null;renderFind(true);});
    $('#conversation-find-input').addEventListener('keydown',event=>{
      if(event.isComposing)return;
      if(event.key==='Enter'){event.preventDefault();moveFind(event.shiftKey?-1:1);}
      else if(event.key==='Escape'){event.preventDefault();event.stopPropagation();closeFind();}
    });
    setupInspectorResize();
    renderSessions();renderHeader();renderConversation(true);renderComposer();renderInspector();renderLayout();resizeComposer();
  }
  async function enterWorkspace() {
    state.homeCreate=null;state.createError=null;
    state.readingPositions.clear();resetReader(null);
    state.authEpoch++;state.connection='checking';state.loadError=null;state.catalog=null;state.view=null;state.events=[];state.cursor=0;state.cards=[];state.eventError=false;state.entries=[];state.pageCursor=null;state.hasMore=false;state.loadedPages=0;state.listLoading=false;state.lastListRefresh=0;state.syncing=false;state.busy=false;state.admittedRequests.clear();state.seenCursors.clear();
    renderShell();
    const epoch=state.authEpoch;
    try{
      const catalog=await request('/api/v1/catalog');
      if(epoch!==state.authEpoch)return;
      if(!catalog||!Array.isArray(catalog.connections)||!Array.isArray(catalog.profiles)||!Array.isArray(catalog.workspaces)||!Array.isArray(catalog.workers)||!Number.isSafeInteger(catalog.max_prompt_bytes))throw new RequestError('invalid_response',t('invalidResponse'));
      state.catalog=catalog;
      await reloadSessions();
      if(epoch!==state.authEpoch)return;
      state.connection='connected';
      if(state.selectedId){await selectSession(state.selectedId,false);const route=parseRoute(location.hash);if(epoch===state.authEpoch&&route.session===state.selectedId)applyRoutePane(route.view,true);}else renderConversation(true);
      renderHeader();renderComposer();
    }catch(error){if(error.code!=='stale_context'&&state.authenticated){state.connection='disconnected';state.loadError=failureText(error);renderConversation(true);renderHeader();renderComposer();notify(failureText(error));}}
  }
  function validateEntries(page) {
    if(!page||!Array.isArray(page.sessions)||typeof page.has_more!=='boolean'||(page.next_cursor!==null&&!safeId(page.next_cursor)))throw new RequestError('invalid_response',t('invalidResponse'));
    const seen=new Set();
    for(const item of page.sessions){if(!safeId(item?.config?.id)||item.view?.id!==item.config.id||!SESSION_STATES.has(item.view.state)||seen.has(item.config.id))throw new RequestError('invalid_response',t('invalidResponse'));seen.add(item.config.id);}
    return page;
  }
  async function reloadSessions(more=false) {
  if(state.listLoading||!state.authenticated||(more&&!state.hasMore))return;
  state.listLoading=true;const epoch=state.authEpoch;renderSessions();
  try{
    const wanted=more?1:Math.max(1,state.loadedPages);
    let cursor=more?state.pageCursor:null,loaded=0,last=null;
    const map=new Map(state.entries.map(item=>[item.config.id,item]));
    for(let index=0;index<wanted;index++){
      const path='/api/v1/sessions?limit=50'+(cursor?'&after='+encodeURIComponent(cursor):'');
      const page=validateEntries(await request(path));
      if(epoch!==state.authEpoch)return;
      if(page.has_more&&(!page.next_cursor||page.next_cursor===cursor))throw new RequestError('invalid_response',t('invalidResponse'));
      for(const item of page.sessions){
        map.set(item.config.id,item);
        if(!state.seenCursors.has(item.config.id)&&Number.isSafeInteger(item.event_cursor))state.seenCursors.set(item.config.id,item.event_cursor);
      }
      loaded++;last=page;cursor=page.next_cursor;
      if(!page.has_more)break;
    }
    state.entries=[...map.values()];
    state.loadedPages=more?state.loadedPages+loaded:loaded;
    state.pageCursor=last?.next_cursor??null;state.hasMore=last?.has_more??false;
    state.lastListRefresh=Date.now();state.connection='connected';renderSessions();renderHeader();
  }finally{if(epoch===state.authEpoch){state.listLoading=false;renderSessions();}}
}
  function renderSessions() {
    if(!$('#session-list'))return;
    $('#session-count').textContent=t('loadedCount',{count:state.entries.length});
    setHtml($('#session-filters'),['all','active','attention','archived'].map(name=>`<button type="button" class="filter ${state.filter===name?'active':''}" data-action="filter" data-filter="${name}" aria-pressed="${state.filter===name}">${label(name)}<span class="filter-count">${filterSessions(state.entries,state.query,name).length}</span></button>`).join(''));
    renderTaskBoardTrigger();renderTaskBoard();
    const entries=filterSessions(state.entries,state.query,state.filter);
    const row=item=>{
      const id=item.config.id,pinned=pinnedSessions.has(id),title=sessionTitle(item,t('newSession'));
      const unseen=Number.isSafeInteger(item.event_cursor)&&item.event_cursor>(state.seenCursors.get(id)??item.event_cursor);
      const status=item.view.state;
      const shortcut=status==='waiting_approval'?'review':status==='running'?'viewActivity':status==='completed'?'viewResults':['failed','unknown','cancelled'].includes(status)?'viewOutcome':null;
      return `<div class="session-row" data-testid="session-row" data-session="${h(id)}">
        <button type="button" class="session-item ${id===state.selectedId?'active':''}" data-action="select-session" data-session="${h(id)}" data-testid="session-item" aria-current="${id===state.selectedId?'page':'false'}" title="${h(title)}">
          <span class="session-title">${icon('chat')}<span class="session-title-text">${h(title)}</span>${unseen?`<span class="session-new-activity" title="${label('newActivity')}" aria-label="${label('newActivity')}">●</span>`:''}</span>
          <span class="session-meta"><span class="connection-name">${h(item.config.connection)}</span>${state.admittedRequests.has(id)?`<span class="pill">${label('phase_synchronizing')}</span>`:pill(status)}</span>
        </button>
        <div class="session-actions">${iconButton('pin-session',pinned?'unpinSession':'pinSession','pin',`data-testid="pin-session" data-session="${h(id)}" aria-pressed="${pinned}"`)}${shortcut?`<button type="button" class="session-indicator state-${h(status)}" data-action="session-status" data-testid="session-status-action" data-session="${h(id)}" title="${label(shortcut)}" aria-label="${h(t(shortcut)+': '+title)}">${icon(status==='waiting_approval'?'shield':status==='running'?'activity':status==='completed'?'box':'warning')}</button>`:''}</div>
      </div>`;
    };
    const pinned=entries.filter(item=>pinnedSessions.has(item.config.id));
    const others=entries.filter(item=>!pinnedSessions.has(item.config.id));
    state.environmentGroups=groupSessionsByEnvironment(others);
    const allEnvironments=groupSessionsByEnvironment(state.entries);
    const groups=state.environmentGroups.map(group=>{
      const expanded=Boolean(state.query.trim())||!collapsedGroups.has(group.key);
      const name=environmentName(group,allEnvironments),detail=group.value??t(group.kind==='unknown'?'unknownEnvironment':'generalConversations');
      return `<section class="environment-group" data-testid="environment-group" data-group-key="${h(group.key)}">
        <div class="environment-heading"><button type="button" data-action="toggle-environment-group" data-testid="toggle-environment-group" data-group-key="${h(group.key)}" aria-expanded="${expanded}" title="${h(detail)}">${icon('chevronDown',`class="chevron group-chevron ${expanded?'':'collapsed'}"`)}${icon(group.kind==='worker'?'globe':group.kind==='workspace'?'folder':'chat')}<span class="environment-name">${h(name)}</span><span class="environment-count">${group.entries.length}</span></button>${group.kind!=='unknown'?iconButton('new-environment-draft','newTask','plus',`data-group-key="${h(group.key)}"`):''}</div>
        <div class="environment-items" data-testid="environment-sessions" ${expanded?'':'hidden'}>${group.entries.map(row).join('')}</div>
      </section>`;
    }).join('');
    const list=(pinned.length?`<section data-testid="pinned-sessions" aria-label="${label('pinnedSessions')}"><div class="session-section-heading">${label('pinnedSessions')}<span>${pinned.length}</span></div>${pinned.map(row).join('')}</section>`:'')+groups;
    const empty=`<div class="sidebar-empty"><strong>${label(state.query?'searchEmpty':'emptySessions')}</strong><p>${label(state.query?'searchHint':'emptySessionsBody')}</p></div>`;
    const more=state.hasMore?`<button class="button subtle wide" type="button" data-action="load-more" ${state.listLoading?'disabled':''}>${label(state.listLoading?'loading':'loadMore')}</button>`:'';
    setHtml($('#session-list'),(list||empty)+more+`<p class="small muted session-list-scope">${h(t('loadedScope',{shown:entries.length,loaded:state.entries.length}))}</p>`);
  }
  function boardProjection(filter='work',environment=''){
    return projectTaskBoard(state.entries,{filter,environment,selectedId:state.selectedId,view:state.view,submissions:state.submissions,admitted:state.admittedRequests,uncertain:state.uncertainActions});
  }
  function renderTaskBoardTrigger(){
    const control=$('#task-board-trigger');if(!control)return;
    const board=boardProjection();
    setHtml(control,icon('activity')+'<span>'+label('taskBoard')+'</span><strong data-testid="task-board-count">'+board.workCount+'</strong>');
    control.title=t('taskBoardHint',{count:board.workCount});
    control.setAttribute('aria-label',control.title);
  }
  function taskBoard(){
    if(!state.authenticated)return;
    saveDraft();
    const context={auth:state.authEpoch,filter:'work',environment:'',refreshError:''};
    showModal('task-board',t('taskBoard'),'<p class="small muted task-board-scope">'+label('taskBoardScope')+'</p><div id="task-board-summary" class="task-board-summary"></div><div class="task-board-filters"><div class="field"><label for="task-board-filter">'+label('taskBoardFilter')+'</label><select id="task-board-filter" data-testid="task-board-filter"></select></div><div class="field"><label for="task-board-environment">'+label('environment')+'</label><select id="task-board-environment" data-testid="task-board-environment"></select></div></div><p id="task-board-freshness" class="small muted" role="status"></p><div id="task-board-list" class="task-board-list" data-testid="task-board-list"></div>',{footer:button('refresh-task-board','refreshState',{icon:'refresh',testId:'refresh-task-board'})+button('more-task-board','loadMore',{testId:'more-task-board'})+button('close-modal','close'),focus:'#task-board-filter',context});
    modal.classList.add('task-board-modal');
    $('#task-board-filter').addEventListener('change',event=>{if(state.modalContext!==context)return;context.filter=event.target.value;renderTaskBoard();});
    $('#task-board-environment').addEventListener('change',event=>{if(state.modalContext!==context)return;context.environment=event.target.value;renderTaskBoard();});
    renderTaskBoard();
    if(Date.now()-state.lastListRefresh>10000)refreshTaskBoard(false);
  }
  function renderTaskBoard(){
    const context=state.modalContext;
    if(!modal.open||modal.dataset.kind!=='task-board'||context?.auth!==state.authEpoch)return;
    const board=boardProjection(context.filter,context.environment);
    context.filter=board.filter;context.environment=board.environment;
    const filters=['work','running','attention','finished','all'];
    const option=(value,name)=>'<option value="'+h(value)+'">'+h(name)+'</option>';
    const filter=$('#task-board-filter'),environment=$('#task-board-environment');
    setHtml(filter,filters.map(key=>option(key,t(key==='work'?'taskBoardWork':key==='running'?'running':key)+' ('+board.counts[key]+')')).join(''));
    filter.value=board.filter;
    setHtml(environment,option('',t('taskBoardAllEnvironments'))+board.groups.map(group=>option(group.key,environmentName(group,board.groups)+' · '+group.working)).join(''));
    environment.value=board.environment;
    setHtml($('#task-board-summary'),'<div><strong>'+board.workCount+'</strong><span>'+label('taskBoardWork')+'</span></div><div><strong>'+board.attentionCount+'</strong><span>'+label('attention')+'</span></div><div><strong>'+state.entries.length+'</strong><span>'+label('taskBoardLoaded')+'</span></div>');
    $('#task-board-freshness').textContent=context.refreshError||t(state.listLoading?'loading':state.connection==='connected'?'taskBoardSnapshot':'taskBoardStale')+(state.hasMore?' · '+t('taskBoardMore'):'');
    $('[data-testid="refresh-task-board"]').disabled=state.listLoading;
    const more=$('[data-testid="more-task-board"]');more.hidden=!state.hasMore;more.disabled=state.listLoading;
    const list=$('#task-board-list'),focus=list.contains(document.activeElement)?document.activeElement?.dataset.session:null;
    const sections=new Map();
    for(const row of board.rows){
      if(!sections.has(row.environment.key))sections.set(row.environment.key,{environment:row.environment,rows:[]});
      sections.get(row.environment.key).rows.push(row);
    }
    const html=[...sections.values()].map(group=>{
      const environment=group.environment;
      const title=environmentName(environment,board.groups);
      return '<section class="task-board-group"><h3 title="'+h(environment.value??title)+'">'+icon(environment.kind==='worker'?'globe':environment.kind==='workspace'?'folder':'chat')+'<span>'+h(title)+'</span><small>'+group.rows.length+'</small></h3>'+group.rows.map(row=>{
        const item=row.entry,title=sessionTitle(item,row.id);
        const statusKey=row.status==='unconfirmed'?'taskBoardUnconfirmed':row.status==='synchronizing'?'phase_synchronizing':row.status==='finalizing'?'phase_finalizing':row.status;
        const status=SESSION_STATES.has(row.status)?pill(row.status):'<span class="pill board-pending">'+label(statusKey)+'</span>';
        return '<button type="button" class="task-board-row" data-action="open-board-session" data-testid="task-board-row" data-session="'+h(row.id)+'" data-status="'+h(row.status)+'" aria-current="'+(row.selected?'page':'false')+'" title="'+h(title)+'"><span class="task-board-row-main"><strong>'+h(title)+'</strong><small>'+h(item.config.connection)+' · '+h(t(item.config.profile??'basic'))+(item.metadata?.archived?' · '+label('archived'):'')+'</small></span>'+status+icon('chevron')+'</button>';
      }).join('')+'</section>';
    }).join('');
    setHtml(list,html||'<div class="empty-panel">'+icon('activity')+'<strong>'+label('taskBoardEmpty')+'</strong><p>'+label('taskBoardEmptyHelp')+'</p></div>');
    if(focus&&document.activeElement===document.body)[...list.querySelectorAll('[data-session]')].find(node=>node.dataset.session===focus)?.focus({preventScroll:true});
  }
  async function refreshTaskBoard(more=false){
    const context=state.modalContext;
    if(!modal.open||modal.dataset.kind!=='task-board'||context?.auth!==state.authEpoch||state.listLoading)return;
    context.refreshError='';
    try{await reloadSessions(more);}
    catch(error){if(state.modalContext===context&&context.auth===state.authEpoch&&error.code!=='stale_context')context.refreshError=failureText(error);}
    if(state.modalContext===context)renderTaskBoard();
  }
  function openBoardSession(id){
    if(!modal.open||modal.dataset.kind!=='task-board'||state.modalContext?.auth!==state.authEpoch||!safeId(id)||!state.entries.some(item=>item.config.id===id))return;
    // Only navigate. Approval, cancellation and receipt reconciliation still
    // require the existing explicitly scoped session controls.
    return selectSession(id);
  }
  function environmentName(group,peers=[]) {
    if(group.kind==='general')return t('generalConversations');
    if(group.kind==='unknown')return t('unknownEnvironment');
    if(group.kind==='worker')return group.value;
    const parts=group.value?.split(/[\\/]/).filter(Boolean)??[];
    for(let depth=1;depth<=parts.length;depth++){
      const suffix=parts.slice(-depth).join('/');
      if(!peers.some(peer=>peer.kind==='workspace'&&peer.key!==group.key&&peer.value.split(/[\\/]/).filter(Boolean).slice(-depth).join('/')===suffix))return suffix;
    }
    return group.value||t('localWorkspace');
  }
  function saveCollapsedGroups(){writeStorage('localStorage','ex-agent:collapsed-environments:v1',[...collapsedGroups]);}
  function toggleEnvironmentGroup(key) {
    if(!state.environmentGroups.some(group=>group.key===key))return;
    if(collapsedGroups.has(key))collapsedGroups.delete(key);else collapsedGroups.add(key);
    saveCollapsedGroups();renderSessions();
  }
  function environmentMenu() {
    showModal('environment-menu',t('projectDisplayOptions'),`<div class="picker-options">${button('collapse-groups','collapseAllGroups',{className:'subtle wide',testId:'collapse-groups'})}${button('expand-groups','expandAllGroups',{className:'subtle wide',testId:'expand-groups'})}</div><p class="small muted">${label('environmentGroupingHelp')}</p>`,{focus:'[data-action="collapse-groups"]',anchor:'[data-testid="environment-menu"]'});
  }
  function setGroupsExpanded(expanded) {
    for(const group of groupSessionsByEnvironment(state.entries)){if(expanded)collapsedGroups.delete(group.key);else collapsedGroups.add(group.key);}
    saveCollapsedGroups();closeModal();renderSessions();
  }
  function renderHeader() {
    if(!$('#session-name'))return;
    const current=entry(),config=current?.config;
    $('#session-name').textContent=state.selectedId?sessionTitle(current,state.selectedId):'EX Agent';
    $('#session-context').textContent=config?[t(config.profile),config.workspace||config.worker||t('noWorkspace')].join(' · '):t('tagline');
    setHtml($('#task-pill'),awaitingAdmissionView()?`<span class="pill">${label('phase_synchronizing')}</span>`:state.view?pill(state.view.state):'');
    const badge=$('#connection-badge');badge.className='connection-badge '+(state.connection==='connected'?'good':'bad');
    badge.title=t('connectionState')+': '+t(state.connection);
    badge.innerHTML=`<span class="status-dot"></span><span>${label(state.connection)}</span>`;
    $('[data-testid="session-options"]').disabled=!state.selectedId;
    $('[data-testid="find-conversation"]').disabled=!state.selectedId;
    for(const control of document.querySelectorAll('[data-action="new-session"]'))control.disabled=!state.catalog;
    renderTaskBoard();
  }
  function togglePin(id) {
    if(!safeId(id)||!state.entries.some(item=>item.config.id===id))return;
    if(pinnedSessions.has(id))pinnedSessions.delete(id);else pinnedSessions.add(id);
    writeStorage('localStorage','ex-agent:pins:v1',[...pinnedSessions]);renderSessions();
  }
  function showRunPanel(tab) {
    if(!state.selectedId||!isDetailView(tab))return;
    saveDraft();
    state.focusRestore=null;state.inspector=true;state.inspectorTab=tab;state.tab=tab;
    setNavigationOpen(false,false);saveLayout();setRoute(state.selectedId,tab);renderLayout();renderInspector();
  }
  function applyRoutePane(tab, preserveDefault=false) {
    state.tab=state.selectedId&&isDetailView(tab)?tab:'conversation';
    if(isDetailView(state.tab)){state.inspectorTab=state.tab;state.inspector=true;}
    else if(!preserveDefault)state.inspector=false;
    renderLayout();renderInspector();
  }
  function showConversation() {
    state.inspector=false;state.tab='conversation';
    setNavigationOpen(false,false);saveLayout();setRoute(state.selectedId,'conversation');renderLayout();renderInspector();
  }
  function setNavigationOpen(open, focus=true) {
    const shell=$('.shell');if(!shell)return;
    const effective=isMobile()&&open;
    shell.classList.toggle('navigation-open',effective);
    const sidebar=shell.querySelector('.sidebar'),main=shell.querySelector('.main'),nav=shell.querySelector('.mobile-navigation');
    sidebar.inert=isMobile()? !effective : state.navigationCollapsed;
    main.inert=effective;nav.inert=effective;
    $('[data-testid="open-navigation"]')?.setAttribute('aria-expanded',String(effective));
    for(const item of nav.querySelectorAll('[data-tab]')){
      const tab=item.dataset.tab,active=effective?tab==='sessions':tab===state.tab||(['changes','details'].includes(state.tab)&&tab==='results');
      item.classList.toggle('active',active);
      if(active)item.setAttribute('aria-current','page');else item.removeAttribute('aria-current');
    }
    if(focus)(effective?sidebar:$('[data-testid="open-navigation"]'))?.focus({preventScroll:true});
  }
  async function openSessionStatus(id) {
    if(!safeId(id))return;
    setNavigationOpen(false,false);
    const auth=state.authEpoch;
    const pending=id===state.selectedId?syncSession(true,true):selectSession(id);
    const selection=state.selectionEpoch;
    await pending;
    if(auth!==state.authEpoch||selection!==state.selectionEpoch||id!==state.selectedId||state.loadError)return;
    if(state.view?.pending&&!awaitingAdmissionView()){reviewAction();return;}
    if(state.view?.state==='completed'&&!awaitingAdmissionView())showRunPanel('results');
    else if(state.view&&state.view.state!=='idle'||awaitingAdmissionView())showRunPanel('activity');
  }
  function renderLayout() {
    const workspace=$('#workspace'),inspector=$('#inspector');
    if(!workspace)return;
    const layout=workspaceLayout(window.innerWidth,state.selectedId,state.tab,state.inspector,state.navigationCollapsed);
    const shell=$('.shell');
    workspace.classList.toggle('home',!state.selectedId);
    shell?.classList.toggle('navigation-collapsed',!layout.mobile&&state.navigationCollapsed);
    workspace.classList.toggle('inspector-open',layout.split);
    workspace.classList.toggle('mobile-detail',layout.mobileDetail);
    workspace.classList.toggle('compact-detail',layout.compactDetail);
    inspector.hidden=!layout.detailVisible;
    const resizer=$('#inspector-resizer');resizer.hidden=!layout.split;resizer.tabIndex=layout.split?0:-1;
    for(const item of document.querySelectorAll('.mobile-navigation [data-tab]'))item.disabled=!state.selectedId&&['activity','results'].includes(item.dataset.tab);
    const toggle=$('[data-testid="toggle-inspector"]');
    toggle.disabled=!state.selectedId;toggle.setAttribute('aria-expanded',String(layout.detailVisible));
    $('[data-testid="toggle-navigation"]').setAttribute('aria-expanded',String(!state.navigationCollapsed));
    $('[data-testid="focus-conversation"]').setAttribute('aria-pressed',String(Boolean(state.focusRestore)));
    if(isDetailView(state.tab))state.inspectorTab=state.tab;
    setNavigationOpen(layout.mobile&&shell?.classList.contains('navigation-open'),false);
    setInspectorWidth(state.inspectorWidth,false);
  }
  function saveLayout(){writeStorage('localStorage','ex-agent:layout:v1',{navigationCollapsed:state.navigationCollapsed,inspector:state.inspector,inspectorWidth:state.inspectorWidth});}
  function setInspectorWidth(width,persist=true) {
    const workspace=$('#workspace');if(!workspace)return;
    const maximum=Math.max(280,Math.min(720,workspace.clientWidth-360));
    const effective=Math.max(280,Math.min(maximum,Number.isFinite(width)?width:360));
    workspace.style.setProperty('--inspector-width',effective+'px');
    const separator=$('#inspector-resizer');separator.setAttribute('aria-valuemin','280');separator.setAttribute('aria-valuemax',String(maximum));separator.setAttribute('aria-valuenow',String(Math.round(effective)));
    if(persist){state.inspectorWidth=effective;saveLayout();}
  }
  function setupInspectorResize() {
    const separator=$('#inspector-resizer');
    separator.addEventListener('pointerdown',event=>{
      if(event.button!==0||isMobile()||!state.inspector)return;
      event.preventDefault();separator.setPointerCapture(event.pointerId);separator.dataset.dragging='true';
    });
    separator.addEventListener('pointermove',event=>{if(separator.dataset.dragging==='true')setInspectorWidth($('#workspace').getBoundingClientRect().right-event.clientX);});
    const finish=()=>{delete separator.dataset.dragging;};
    separator.addEventListener('pointerup',finish);separator.addEventListener('lostpointercapture',finish);separator.addEventListener('pointercancel',finish);
    separator.addEventListener('keydown',event=>{
      if(!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
      event.preventDefault();const width=Number(separator.getAttribute('aria-valuenow'));
      setInspectorWidth(event.key==='Home'?280:event.key==='End'?Number(separator.getAttribute('aria-valuemax')):width+(event.key==='ArrowLeft'?24:-24));
    });
  }
  function focusConversation() {
    saveDraft();
    if(state.focusRestore){Object.assign(state,state.focusRestore);state.focusRestore=null;}
    else{state.focusRestore={navigationCollapsed:state.navigationCollapsed,inspector:state.inspector,tab:state.tab};state.navigationCollapsed=true;state.inspector=false;state.tab='conversation';}
    saveLayout();setRoute(state.selectedId,state.tab,true);renderLayout();renderInspector();$('#prompt')?.focus();
  }
  function setRoute(id,tab=state.tab,replace=false) {
    const params=new URLSearchParams();if(id)params.set('session',id);if(tab!=='conversation')params.set('view',tab);
    const hash=params.toString(),next=location.pathname+location.search+(hash?'#'+hash:'');
    if(next!==location.pathname+location.search+location.hash)history[replace?'replaceState':'pushState'](null,'',next);
  }
  async function selectSession(id,navigate=true) {
    if(!safeId(id))return;
    saveDraft();saveReadingPosition();resetReader(id);state.selectionEpoch++;state.selectedId=id;state.view=entry()?.view??null;state.events=[];state.cursor=0;state.eventError=false;state.historyLimited=false;state.loadError=null;state.syncing=false;state.tab='conversation';
    state.createError=null;collapsedGroups.delete(sessionEnvironment(entry()).key);saveCollapsedGroups();
    closeModal(false);setNavigationOpen(false,false);
    if(navigate)setRoute(id,'conversation');
    if($('#prompt'))$('#prompt').value=currentDraft();
    renderHeader();renderComposer();renderConversation(true);renderInspector();renderLayout();renderSessions();resizeComposer();
    await syncSession(true);
  }
  function validateView(view,id) {
    if(!view||view.id!==id||!SESSION_STATES.has(view.state)||typeof view.cleanup_confirmed!=='boolean')throw new RequestError('invalid_response',t('invalidResponse'));
    return view;
  }
  async function syncSession(manual=false,fresh=false) {
    if(!state.authenticated||!state.selectedId||(state.syncing&&!fresh))return;
    const id=state.selectedId,epoch=state.selectionEpoch,auth=state.authEpoch,sync=++state.syncEpoch,cursor=state.cursor;
    const admitted=state.admittedRequests.get(id);state.syncing=true;
    try{
      const [view,page]=await Promise.all([
        request('/api/v1/sessions/'+id),
        state.eventError?Promise.resolve(null):request('/api/v1/sessions/'+id+'/events?after='+cursor+'&limit=500')
      ]);
      if(epoch!==state.selectionEpoch||auth!==state.authEpoch||sync!==state.syncEpoch)return;
      state.view=validateView(view,id);const current=entry();if(current)current.view=view;
      // This GET began after the accepted receipt. A different request can be a
      // newer admission from another client; never wait forever for an old ID.
      if(admitted&&state.admittedRequests.get(id)===admitted){
        state.admittedRequests.delete(id);
        if(view.request_id!==admitted.requestId)notify(t('sessionAdvanced'));
      }
      state.connection='connected';state.loadError=null;
      let more=false;
      if(page){
        try{
          const next=validateEventPage(page,id,cursor);more=page.has_more;state.historyHasMore=more;
          state.events.push(...page.events);state.cursor=next;
          if(state.events.length>12000){state.events.splice(0,state.events.length-12000);state.historyLimited=true;}
        }catch{state.eventError=true;notify(t('eventGap'));}
      }
      if(!document.hidden)state.seenCursors.set(id,state.cursor);
      const control=state.uncertainActions.get(id);
      if(control&&view.request_id===control.requestId&&((control.action==='cancel'&&view.cleanup_confirmed&&!['running','waiting_approval','unknown'].includes(view.state))||((control.action==='approve'||control.action==='deny')&&view.pending?.fingerprint!==control.fingerprint)||control.action==='resume'&&view.state!=='unknown'))state.uncertainActions.delete(id);
      renderHeader();renderSessions();renderConversation(false);renderComposer();renderInspector();
      if(more&&!state.eventError){state.syncing=false;setTimeout(()=>{if(epoch===state.selectionEpoch&&auth===state.authEpoch&&sync===state.syncEpoch)syncSession();},20);}
    }catch(error){
      if(epoch!==state.selectionEpoch||auth!==state.authEpoch||sync!==state.syncEpoch||error.code==='stale_context')return;
      state.connection='disconnected';state.loadError=failureText(error);renderHeader();renderComposer();
      if(!state.events.length)renderConversation(true);
      if(manual)notify(failureText(error));
    }finally{if(epoch===state.selectionEpoch&&auth===state.authEpoch&&sync===state.syncEpoch)state.syncing=false;}
  }
  function welcomeHtml() {
    return `<div class="welcome"><img class="welcome-emblem" src="/icon.svg" alt=""><h1>${label('welcomeTitle')}</h1><p>${label('welcomeBody')}</p></div>`;
  }
  function toolHtml(card) {
    const partHtml=part=>{
      const text=toolPartText(card,part);if(text===undefined)return '';
      const attributes=`data-card-key="${h(card.key)}" data-part="${part}"`;
      return `<div class="tool-output"><div class="tool-part-head"><h4 class="tool-detail-label">${label(part==='arguments'?'arguments':'viewOriginal')}</h4><div class="tool-part-actions">${iconButton('copy-tool-part',part==='arguments'?'copyArguments':'copyOutput','copy',attributes)}${iconButton('open-tool-part','readFullText','focus',attributes)}</div></div><pre tabindex="0" data-tool-part="${part}">${h(text)}</pre></div>`;
    };
    const output=partHtml('output'),args=partHtml('arguments');
    const status=card.status??'planned';
    let argumentsValue=card.arguments;
    if(typeof argumentsValue==='string')try{argumentsValue=JSON.parse(argumentsValue);}catch{argumentsValue=null;}
    const target=argumentsValue&&typeof argumentsValue==='object'&&!Array.isArray(argumentsValue)?(typeof argumentsValue.path==='string'?argumentsValue.path:typeof argumentsValue.command==='string'?argumentsValue.command:Array.isArray(argumentsValue.argv)&&argumentsValue.argv.every(value=>typeof value==='string')?argumentsValue.argv.join(' '):''):'';
    const actual=card.output;
    const value=actual&&typeof actual==='object'&&!Array.isArray(actual)?(Object.hasOwn(actual,'value')?actual.value:typeof actual.error==='string'?actual.error:actual):actual;
    const brief=actual===undefined?'':String(typeof value==='string'?value:formatJson(value)??'').replace(/\s+/g,' ').slice(0,180);
    return `<details class="tool-card" data-tool-id="${h(String(card.runId)+':'+card.callId)}" data-tool-run-id="${h(card.runId)}"><summary>${icon('tool')}<span class="tool-summary"><strong>${h(card.name??t('tool'))}</strong>${target?`<small>${h(target.replace(/\s+/g,' ').slice(0,180))}</small>`:''}${brief?`<small>${h(brief)}</small>`:''}</span><span class="pill state-${status==='error'?'error':status}">${h(t(status))}</span>${icon('chevron','class="chevron"')}</summary>${args}${output}</details>`;
  }
  function resetReader(id) {
    closeFind(false);state.find.query='';state.find.key=null;state.find.matches=[];
    if($('#conversation-find-input'))$('#conversation-find-input').value='';
    state.pendingReading=id?state.readingPositions.get(id)??null:null;
    state.followLatest=state.pendingReading?.following??true;state.newContent=false;state.historyHasMore=true;
  }
  function readingPosition() {
    const box=$('#conversation'),target=$('#transcript');
    if(!box||!target||!box.clientHeight||target.dataset.session!==state.selectedId)return null;
    const top=box.getBoundingClientRect().top;
    const card=[...target.children].find(node=>node.getBoundingClientRect().bottom>top+1);
    return {key:card?.dataset.cardKey??null,offset:card?card.getBoundingClientRect().top-top:0,top:box.scrollTop,following:state.followLatest&&atLatest(box)};
  }
  function saveReadingPosition() {
    if(!state.selectedId||state.pendingReading)return;
    const position=readingPosition();if(position)state.readingPositions.set(state.selectedId,position);
  }
  function adjustScroll(action) {
    state.adjustingScroll=true;action();
    requestAnimationFrame(()=>{state.adjustingScroll=false;updateJump();});
  }
  function updateJump() {
    const box=$('#conversation'),button=$('#jump-latest');if(!box||!button)return;
    button.hidden=!state.selectedId||atLatest(box);
    const text=button.querySelector('span');if(text)text.textContent=t(state.newContent?'newContent':'jumpLatest');
  }
  function jumpLatest() {
    const box=$('#conversation');if(!box)return;
    state.pendingReading=null;state.followLatest=true;state.newContent=false;
    adjustScroll(()=>{box.scrollTop=box.scrollHeight;});saveReadingPosition();
  }
  // Reuse each session-scoped card and unchanged descendants. Appending events
  // must not replace earlier log scrollers, selection nodes or focused controls.
  function patchTranscriptNode(node,next) {
    if(node.nodeType!==next.nodeType||node.nodeType===1&&node.tagName!==next.tagName){node.replaceWith(next);return next;}
    if(node.nodeType===3){
      if(node.data!==next.data){if(next.data.startsWith(node.data))node.appendData(next.data.slice(node.data.length));else node.data=next.data;}
      return node;
    }
    if(node.nodeType!==1)return node;
    for(const attr of [...node.attributes])if(!['open','data-rendered'].includes(attr.name)&&!next.hasAttribute(attr.name))node.removeAttribute(attr.name);
    for(const attr of next.attributes)if(attr.name!=='open'&&node.getAttribute(attr.name)!==attr.value)node.setAttribute(attr.name,attr.value);
    let child=node.firstChild;
    for(const incoming of [...next.childNodes]){
      if(child){const after=child.nextSibling;patchTranscriptNode(child,incoming);child=after;}
      else node.appendChild(incoming);
    }
    while(child){const after=child.nextSibling;child.remove();child=after;}
    return node;
  }
  function renderConversation(force=false) {
    const box=$('#conversation'),target=$('#transcript');if(!box||!target)return;
    const session=state.selectedId??'';
    const hadContent=target.dataset.session===session&&state.cards.length>0,wasRestoring=Boolean(state.pendingReading);
    const position=state.pendingReading??readingPosition();
    if(target.dataset.session!==session){target.replaceChildren();target.dataset.session=session;}
    const selection=window.getSelection();
    const reviewing=Boolean(selection&&!selection.isCollapsed&&target.contains(selection.anchorNode))||target.contains(document.activeElement);
    const following=(position?.following??state.followLatest)&&!reviewing&&!state.find.open;
    if(!following)state.followLatest=false;
    const records=[];
    const add=(key,html)=>records.push({key,html});
    state.cards=state.selectedId?projectEvents(state.events):[];
    if(state.loadError&&!state.events.length)add('@load-error',`<div class="notice danger">${icon('warning')}<div><strong>${h(state.loadError)}</strong>${button('refresh','retryConnection',{icon:'refresh'})}</div></div>`);
    if(!state.selectedId)add('@welcome',welcomeHtml());
    else {
      if(state.historyLimited)add('@limited',`<div class="event-truncated">${h(t('eventsLimited',{count:state.events.length}))}</div>`);
      if(state.eventError)add('@event-error',`<div class="notice danger">${icon('warning')}<div><strong>${label('syncPaused')}</strong><p>${label('eventGap')}</p>${button('reload-history','reloadHistory')}<p>${label('noHistoryReplay')}</p></div></div>`);
      if(!state.cards.length&&!state.loadError)add('@empty',`<div class="empty-conversation"><img src="/icon.svg" alt=""><h2>${label('noMessages')}</h2><p>${label('noMessagesBody')}</p></div>`);
      for(const card of state.cards){
        if(card.kind==='tool'){add(card.key,toolHtml(card));continue;}
        if(card.kind==='notice'){add(card.key,`<div class="notice danger">${icon('warning')}<div>${h(card.text)}</div></div>`);continue;}
        const user=card.kind==='user',attributes=`data-card-key="${h(card.key)}"`;
        add(card.key,`<article class="message ${card.kind}" data-message-sequence="${card.sequence}"><div class="message-head"><span class="avatar">${user?(language==='zh'?'你':'Y'):'<img src="/icon.svg" alt="">'}</span><strong>${label(user?'you':'assistant')}</strong><div class="message-actions">${user?iconButton('reuse-message','addToDraft','edit',attributes):''}${iconButton('copy-message','copy','copy',attributes)}</div></div><div class="message-body">${user?h(card.text):markdown(card.text,t('copyCode'))}</div></article>`);
      }
    }
    const existing=new Map([...target.children].map(node=>[node.dataset.cardKey,node]));
    let cursor=target.firstChild,changed=false;
    for(const {key,html} of records){
      let node=existing.get(key);existing.delete(key);
      if(!node||node.dataset.rendered!==html){
        const template=document.createElement('template');template.innerHTML=html;const next=template.content.firstElementChild;
        next.dataset.cardKey=key;node=node?patchTranscriptNode(node,next):next;node.dataset.rendered=html;changed=true;
      }
      if(node===cursor)cursor=node.nextSibling;else target.insertBefore(node,cursor);
    }
    for(const node of existing.values()){node.remove();changed=true;}
    if(changed||force||state.pendingReading&&!state.historyHasMore){
      const anchor=position?.key?[...target.children].find(node=>node.dataset.cardKey===position.key):null;
      adjustScroll(()=>{
        if(following){box.scrollTop=box.scrollHeight;state.pendingReading=null;state.newContent=false;}
        else if(anchor){box.scrollTop+=anchor.getBoundingClientRect().top-box.getBoundingClientRect().top-position.offset;if(!state.historyHasMore)state.pendingReading=null;}
        else if(!state.historyHasMore){box.scrollTop=position?.top??box.scrollTop;state.pendingReading=null;}
      });
      if(changed&&hadContent&&!following&&!wasRestoring)state.newContent=true;
    }
    renderFind(false);updateJump();saveReadingPosition();
  }
  function openFind() {
    if(!state.selectedId)return;
    if(!state.find.open)state.find.opener=document.activeElement;
    state.find.open=true;state.followLatest=false;state.pendingReading=null;
    state.tab='conversation';setRoute(state.selectedId,'conversation');renderLayout();
    $('#conversation-find').hidden=false;renderFind(false);$('#conversation-find-input').focus();$('#conversation-find-input').select();
  }
  function closeFind(restore=true) {
    state.find.open=false;if($('#conversation-find'))$('#conversation-find').hidden=true;
    for(const node of document.querySelectorAll('#transcript > .search-hit'))node.classList.remove('search-hit','search-current');
    if(restore){const opener=state.find.opener?.isConnected&&state.find.opener.getClientRects().length?state.find.opener:$('[data-testid="find-conversation"]');opener?.focus({preventScroll:true});}state.find.opener=null;
  }
  function renderFind(scroll=false) {
    const bar=$('#conversation-find');if(!bar)return;
    bar.hidden=!state.find.open||!state.selectedId;
    if(bar.hidden)return;
    const matches=findTranscriptMatches(state.cards,state.find.query);state.find.matches=matches;
    let index=matches.findIndex(item=>item.key===state.find.key);if(index<0)index=matches.length?0:-1;
    state.find.key=matches[index]?.key??null;
    $('#find-count').textContent=state.find.query.trim()?t('findCount',{current:index+1,total:matches.length}):'';
    $('#find-scope').textContent=(state.find.query.trim()&&!matches.length?t('noFindMatches')+' · ':'')+t('findScope',{count:state.cards.length});
    for(const action of ['find-prev','find-next'])bar.querySelector('[data-action="'+action+'"]').disabled=!matches.length;
    const keys=new Set(matches.map(item=>item.key));
    for(const node of $('#transcript').children){node.classList.toggle('search-hit',keys.has(node.dataset.cardKey));node.classList.toggle('search-current',node.dataset.cardKey===state.find.key);}
    if(scroll)scrollToFind();
  }
  function scrollToFind() {
    const target=[...$('#transcript').children].find(node=>node.dataset.cardKey===state.find.key);if(!target)return;
    if(target.tagName==='DETAILS')target.open=true;
    const box=$('#conversation');state.followLatest=false;state.pendingReading=null;
    adjustScroll(()=>{box.scrollTop+=target.getBoundingClientRect().top-box.getBoundingClientRect().top-14;});saveReadingPosition();
  }
  function moveFind(direction) {
    const matches=state.find.matches;if(!matches.length)return;
    const current=matches.findIndex(item=>item.key===state.find.key);
    state.find.key=matches[(current+direction+matches.length)%matches.length].key;renderFind(true);
  }
  function cardByKey(key){return state.cards.find(card=>card.key===key);}
  function addPromptToDraft(text) {
    const input=$('#prompt');if(!input||input.disabled||typeof text!=='string')return false;
    const next=input.value?input.value+'\n\n'+text:text;
    if(utf8Length(next)>(state.catalog?.max_prompt_bytes??0)){notify(t('promptTooLarge'));return false;}
    input.value=next;saveDraft();resizeComposer();updateSendAvailability();
    state.tab='conversation';setRoute(state.selectedId,'conversation');renderLayout();
    input.focus({preventScroll:true});input.setSelectionRange(next.length,next.length);notify(t('addedToDraft'));return true;
  }
  function applySuggestion(kind) {
    if(!['code','office','ask'].includes(kind)||!addPromptToDraft(t(kind+'Prompt')))return;
    if(!state.selectedId)storeComposerContext(availableContext(kind==='code'?'coding':kind==='office'?'office':'basic',state.composerContext??rememberedContext).config);
    renderComposer();resizeComposer();
  }
  function restorePrompt() {
    if(!state.selectedId||state.historyHasMore||state.eventError||$('#prompt')?.value)return false;
    const card=state.cards.findLast(item=>item.kind==='user');return card?addPromptToDraft(card.text):false;
  }
  function openToolPart(key,part,source) {
    const card=cardByKey(key),text=toolPartText(card,part);if(text===undefined)return;
    textPreview('tool-output',part==='arguments'?'arguments':'viewOriginal',text,t('toolTextScope'));
    state.modalContext.returnControl={id:state.selectedId,auth:state.authEpoch,key,part,scope:source?.closest('#inspector-content')?'#inspector-content':'#transcript'};
    modal.classList.add('tool-output-modal');
  }
  function effortText(connection) {
    const effort=configuredReasoningEffort(connection);
    return effort?t('effort_'+effort):t('effortDefault');
  }
  function modelVariants(connection) {
    if(connection?.provider!=='openai_responses')return [];
    const matching=(state.catalog?.connections??[]).filter(item=>item.provider===connection.provider&&item.model===connection.model);
    return matching.some(configuredReasoningEffort)?matching:[];
  }
  function modelConnectionLabel(connection) {
    return connection.model+' · '+connection.id+(connection.provider==='mock'?' · '+t('demoModel'):connection.provider==='openai_responses'?' · '+effortText(connection):'');
  }
  function renderComposer() {
    if(!$('#prompt'))return;
    const current=entry(),config=current?.config,selected=Boolean(state.selectedId);
    const suggested=selected?config:availableContext(null,state.composerContext??rememberedContext).config;
    const connection=state.catalog?.connections.find(c=>c.id===suggested?.connection);
    const model=connection?.model||suggested?.connection||t('chooseModel');
    const effort=configuredReasoningEffort(connection);
    setHtml($('#model-control'),`${icon('spark')}<span>${h(model)}</span>${icon('chevronDown')}`);
    $('#model-control').disabled=!state.catalog||state.busy||(selected&&!config);$('#model-control').title=model+' · '+t(selected?'newWithSettings':'chooseModel');
    $('#model-control').setAttribute('aria-label',t(selected?'newWithSettings':'chooseModel')+': '+model+(effort?' · '+effortText(connection):''));
    const profileControl=$('#profile-control');
    setHtml(profileControl,`${icon(suggested?.profile==='coding'?'code':suggested?.profile==='office'?'file':'chat')}<span>${h(suggested?.profile?t(suggested.profile):t('chooseProfile'))}</span>${icon('chevronDown')}`);
    profileControl.disabled=!state.catalog||state.busy||(selected&&!config);profileControl.title=t(selected?'newWithSettings':'chooseProfile');
    profileControl.setAttribute('aria-label',t('chooseProfile')+': '+t(suggested?.profile??'chooseProfile'));
    const input=$('#prompt');input.placeholder=t(selected?'promptPlaceholder':'startPlaceholder');input.disabled=Boolean(currentSubmission())||state.busy;
    for(const control of document.querySelectorAll('#transcript [data-action="reuse-message"]'))control.disabled=input.disabled;
    const running=state.view?.state==='running'&&!awaitingAdmissionView();
    setHtml($('#run-control'),running?button('stop','stop',{className:'danger send-button',icon:'stop',disabled:state.busy,testId:'stop-task'}):`<button type="submit" class="button primary send-button" data-testid="send-task" id="send-task" aria-label="${label(state.busy?'sending':'send')}">${label(state.busy?'sending':'send')}${icon('arrow')}</button>`);
    let banners='';
    if(state.createError&&!selected)banners+=`<div class="notice danger" role="alert">${icon('warning')}<span>${h(state.createError)}</span></div>`;
    if(state.homeCreate&&!selected)banners+=`<div class="run-progress" role="status">${icon('activity')}<span>${label('creatingTask')}</span></div>`;
    if(running){const projection=currentProjection(),tool=projection.tools.findLast(item=>item.status==='running');banners+=`<div class="run-progress" data-testid="run-progress" role="status">${icon(projection.phase==='tool'?'tool':'activity')}<strong>${h(t('phase_'+projection.phase))}</strong>${tool?`<span>${h(tool.name)}</span>`:''}<small>${h(t('currentToolCount',{count:projection.tools.length}))}</small><button type="button" class="text-button run-activity-link" data-action="open-run-activity" data-testid="open-run-activity">${label('activity')}${icon('chevron')}</button></div>`;}
    if(['disconnected','reconnecting'].includes(state.connection))banners+=`<div class="connection-notice">${icon('warning')}<div><strong>${label('connectionInterrupted')}</strong><p>${label('connectionDoesNotStop')}</p></div>${button('refresh','reconnectCheck',{icon:'refresh',testId:'reconnect-check',disabled:state.connection==='reconnecting'})}</div>`;
    const submission=currentSubmission();
    if(submission)banners+=`<div class="notice warning" data-testid="uncertain-submission">${icon('warning')}<div><strong>${label('uncertainTitle')}</strong><p>${label('uncertainBody')}</p>${button('check-receipt','checkReceipt',{icon:'refresh',testId:'check-receipt',disabled:state.busy})}</div></div>`;
    if(awaitingAdmissionView())banners+=`<div class="notice">${icon('refresh')}<div><strong>${label('acceptedSynchronizing')}</strong><p>${label('acceptedSynchronizingBody')}</p></div></div>`;
    if(state.view?.pending&&!awaitingAdmissionView())banners+=`<div class="approval-banner">${icon('shield')}<div><strong>${label('approvalTitle')}</strong><small>${h(state.view.pending.tool_name)}</small></div>${button('review','review',{testId:'review-action'})}</div>`;
    if(state.uncertainActions.has(state.selectedId))banners+=`<div class="notice warning">${icon('warning')}<div><strong>${label('uncertainAction')}</strong>${button('refresh','refreshState',{icon:'refresh'})}</div></div>`;
    if(state.view?.state==='unknown'&&!state.view?.pending&&!awaitingAdmissionView())banners+=`<div class="notice warning">${icon('warning')}<div><strong>${label('unknown')}</strong><p>${label(state.view.cleanup_confirmed?'cleanupConfirmed':'cleanupPending')}</p>${button('resume','resume',{disabled:state.busy||Boolean(submission)})}</div></div>`;
    setHtml($('#composer-banners'),banners);
    const environment=sessionEnvironment({config:suggested}),environmentLabel=suggested?.workspace||suggested?.worker||t('noWorkspace');
    const context=`<button type="button" id="environment-control" class="context-control" data-action="composer-picker" data-kind="environment" data-testid="composer-environment" title="${h(environmentLabel+' · '+t(selected?'newWithSettings':'chooseEnvironment'))}" aria-label="${h(t('chooseEnvironment')+': '+environmentLabel)}" ${!state.catalog||state.busy||(selected&&!config)?'disabled':''}>${icon(suggested?.worker?'globe':'folder')}<span>${h(environment.kind==='general'?t('noWorkspace'):environmentName(environment))}</span>${icon('chevronDown')}</button><span class="execution-location" title="${h(suggested?.worker||location.origin)}">${icon(suggested?.worker?'globe':'monitor')}<span>${label(suggested?.worker?'worker':'currentService')}</span></span>`;
    setHtml($('#composer-context'),context);
    const variants=modelVariants(connection);
    const contextNode=$('#composer-context');
    if(variants.length){
      const effortControl=document.createElement('button');
      effortControl.type='button';effortControl.className='context-control effort-control';effortControl.id='effort-control';effortControl.dataset.action='composer-picker';effortControl.dataset.kind='effort';effortControl.dataset.testid='effort-control';
      effortControl.disabled=state.busy;effortControl.title=t('reasoningEffort')+': '+effortText(connection)+' · '+connection.id;
      effortControl.setAttribute('aria-label',effortControl.title);
      effortControl.innerHTML=icon('spark')+'<span>'+h(effortText(connection))+'</span>'+icon('chevronDown');
      // The context HTML cache is owned by setHtml. Replace only the control
      // from an unchanged base render, never duplicate it.
      const existing=contextNode.querySelector('#effort-control');
      if(existing){if(existing.outerHTML!==effortControl.outerHTML)existing.replaceWith(effortControl);}
      else contextNode.insertBefore(effortControl,contextNode.querySelector('.execution-location'));
    }else contextNode.querySelector('#effort-control')?.remove();
    if(selected&&!contextNode.querySelector('#usage-control')){
      const usageControl=document.createElement('button');
      usageControl.type='button';usageControl.id='usage-control';usageControl.className='context-control usage-control';usageControl.dataset.action='run-usage';usageControl.dataset.testid='usage-control';usageControl.title=t('contextUsage');
      usageControl.setAttribute('aria-label',t('contextUsage'));
      usageControl.innerHTML=icon('activity')+'<span>'+label('usageShort')+'</span>';
      contextNode.append(usageControl);
    }else if(!selected)contextNode.querySelector('#usage-control')?.remove();
    const demo=$('#demo-note');demo.hidden=connection?.provider!=='mock';demo.textContent=t('demoNotice');
    setHtml($('#composer-suggestions'),selected?'':[['code','code'],['office','file'],['ask','spark']].map(([kind,iconName])=>`<button type="button" class="suggestion" data-action="suggestion" data-kind="${kind}" title="${label(kind+'SuggestionBody')}">${icon(iconName)}<span>${label(kind+'Suggestion')}</span></button>`).join(''));
    updateComposerHints();updateSendAvailability();
  }
  function updateComposerHints() {
    const hint=$('#composer-input-hint');
    if(hint)hint.textContent=t('sendKeyHint',{key:sendKey()})+' · '+t(interaction.sendMode==='enter'?'shiftNewlineHint':'newlineHint');
    const input=$('#prompt');
    if(input){input.setAttribute('enterkeyhint',interaction.sendMode==='enter'?'send':'enter');input.setAttribute('aria-keyshortcuts',interaction.sendMode==='enter'?'Enter Control+Enter Meta+Enter':'Control+Enter Meta+Enter');}
  }
  function updateSendAvailability() {
    const send=$('#send-task'),input=$('#prompt');
    if(!send||!input)return;
    const home=availableContext(null,state.composerContext??rememberedContext).config;
    const ready=state.selectedId?state.view&&['idle','completed','failed','cancelled'].includes(state.view.state)&&state.view.cleanup_confirmed:Boolean(home&&home.connection&&(home.profile==='basic'||home.workspace||home.worker));
    const length=utf8Length(input.value);
    send.disabled=!ready||state.busy||Boolean(currentSubmission())||Boolean(awaitingAdmissionView())||state.uncertainActions.has(state.selectedId)||!input.value.trim()||length>(state.catalog?.max_prompt_bytes??0);
    send.title=length>(state.catalog?.max_prompt_bytes??0)?t('promptTooLarge'):t('sendKeyHint',{key:sendKey()});
  }
  function resizeComposer(){const input=$('#prompt');if(!input)return;input.style.height='auto';input.style.height=Math.min(input.scrollHeight,Math.min(isMobile()?window.innerHeight*.25:250,window.innerHeight*.3))+'px';}
  function friendlyEvent(envelope) {
    const e=envelope.event;
    const names=language==='zh'?{run_started:'开始执行',user_message:'收到任务',model_requested:'请求模型',model_turn_received:'收到模型回复',run_resumed:'继续检查点',tool_started:'执行工具',tool_finished:'工具返回',tool_unknown:'工具结果待确认',run_finished:'执行结束',run_paused:'执行暂停',authorization_checked:'检查操作授权',context_prepared:'准备上下文',retry_waiting:'等待模型重试',model_failed:'模型请求失败'}:{run_started:'Run started',user_message:'Task received',model_requested:'Requesting model',model_turn_received:'Model response received',run_resumed:'Checkpoint resumed',tool_started:'Executing tool',tool_finished:'Tool result received',tool_unknown:'Tool outcome unknown',run_finished:'Run ended',run_paused:'Run paused',authorization_checked:'Action authorization checked',context_prepared:'Context prepared',retry_waiting:'Waiting to retry model',model_failed:'Model request failed'};
    return names[e.kind]??eventLabel(e);
  }
  function runDiagnostics(projection) {
    const requestId=awaitingAdmissionView()?.requestId??currentSubmission()?.requestId??state.view?.request_id;
    return `<details class="diagnostics" data-diagnostic-key="run"><summary>${label('technicalDetails')}</summary><div class="info-label">${label('sessionId')}</div><div class="info-value mono">${h(state.selectedId)}</div>${requestId?`<div class="info-label">${label('requestId')}</div><div class="info-value mono">${h(requestId)}</div>`:''}${projection.runId!==null?`<div class="info-label">${label('runId')}</div><div class="info-value mono">${h(projection.runId)}</div>`:''}</details>`;
  }
  function runOverview(projection) {
    const prompt=projection.events.find(item=>item.event.kind==='user_message')?.event.text??awaitingAdmissionView()?.prompt??currentSubmission()?.prompt;
    const report=projection.report,phase=projection.phase;
    const reason=report?.reason??projection.events.filter(item=>item.event.kind==='run_paused'||item.event.kind==='run_finished').at(-1)?.event.reason;
    const duration=Number.isFinite(report?.elapsed_ms)&&report.elapsed_ms>=0?(report.elapsed_ms/1000).toFixed(1)+' s':null;
    const stageIcon=['failed','unknown'].includes(phase)?'warning':phase==='completed'?'check':phase==='approval'?'shield':'activity';
    return `<section class="run-overview" data-testid="current-run-summary" data-run-id="${projection.runId??''}">
      <div class="run-overview-heading"><strong>${label('currentTask')}</strong>${icon(stageIcon)}</div>
      ${typeof prompt==='string'&&prompt?`<p class="small readable">${h(prompt.slice(0,600))}${prompt.length>600?'…':''}</p>`:`<p class="small muted">${label(phase==='idle'?'noTaskYet':'taskSummaryPending')}</p>`}
      <div class="run-stage" data-testid="current-run-stage">${icon(stageIcon)}<strong>${h(t('phase_'+phase))}</strong></div>
      ${reason&&['failed','cancelled','unknown','approval'].includes(phase)?`<p class="small readable">${label('outcomeReason')}: ${h(reason)}</p>`:''}
      ${phase==='unknown'?`<p class="small muted">${label(currentSubmission()?'uncertainBody':'unknownOutcomeHelp')}</p>`:''}
      ${phase==='synchronizing'?`<p class="small muted">${label('runSynchronizingHelp')}</p>`:''}
      <div class="run-stats"><span>${h(t('currentToolCount',{count:projection.tools.length}))}</span>${duration?`<span>${label('time')} <strong>${h(duration)}</strong></span>`:''}${Number.isSafeInteger(report?.stats?.attempts)?`<span>${label('requests')} <strong>${report.stats.attempts}</strong></span>`:''}</div>
      ${runDiagnostics(projection)}
    </section>`;
  }
  function usageHtml(projection) {
    const usage=projectRunUsage(projection),plan=usage.planning,latest=usage.latest,total=usage.runTotal;
    const number=value=>Number.isSafeInteger(value)&&value>=0?new Intl.NumberFormat(language).format(value):t('usageUnknown');
    const row=(name,value,testId='')=>'<div class="info-row"><span>'+label(name)+'</span><span'+(testId?' data-testid="'+testId+'"':'')+'>'+h(number(value))+'</span></div>';
    const ratio=plan?.ratio;
    const percentage=Number.isFinite(ratio)?Math.round(ratio*1000)/10:null;
    const bar=percentage!==null?'<div class="usage-meter" role="meter" aria-label="'+label('planningOccupancy')+'" aria-valuemin="0" aria-valuemax="100" aria-valuenow="'+Math.min(100,Math.max(0,percentage))+'"><span style="width:'+Math.min(100,Math.max(0,percentage))+'%"></span></div><div class="usage-percent" data-testid="planning-percent">'+h(percentage.toFixed(1))+'%</div>':'';
    return '<div class="usage-section" data-testid="run-usage-summary" data-run-id="'+h(projection.runId??'')+'"><h3>'+label('planningContext')+'</h3>'+
      (plan?row('estimatedInput',plan.tokens,'estimated-input')+row('planningWindow',plan.window,'planning-window')+row('reservedOutput',plan.reserve)+row('planningInputBudget',plan.inputBudget)+bar+row('compactedTurns',plan.compactedTurns)+(plan.method?'<p class="small muted usage-method">'+h(plan.method)+'</p>':''):'<p class="small muted">'+label('usageNoEstimate')+'</p>')+
      '<p class="small muted">'+label('planningScope')+'</p><h3>'+label('latestAttemptUsage')+(usage.attempt!==null?' · #'+h(usage.attempt):'')+'</h3>'+
      (latest?row('inputTokens',latest.input,'latest-input-tokens')+row('outputTokens',latest.output,'latest-output-tokens')+row('totalTokens',latest.total,'latest-total-tokens')+row('cachedTokens',latest.cached)+row('reasoningTokens',latest.reasoning):'<p class="small muted">'+label('usageNoReported')+'</p>')+
      '<p class="small muted">'+label('usageSubsets')+'</p><h3>'+label('runReportedTotal')+'</h3>'+
      (total?row(total.partial?'partialReportedTotal':'totalTokens',total.tokens,'run-total-tokens')+(total.partial?'<p class="small muted">'+h(t('usagePartial',{missing:total.missing,incomplete:total.incomplete}))+'</p>':''):'<p class="small muted">'+label('usageNoRunTotal')+'</p>')+'</div>';
  }
  function showRunUsage() {
    if(!state.selectedId)return;
    const context={id:state.selectedId,auth:state.authEpoch,selection:state.selectionEpoch};
    showModal('run-usage',t('contextUsage'),'<div id="run-usage-modal-content"></div>',{footer:button('close-modal','close'),focus:'.modal-header [data-action="close-modal"]',context});
    modal.classList.add('run-usage-modal');renderRunUsage();
  }
  function renderRunUsage() {
    if(!modal.open||modal.dataset.kind!=='run-usage')return;
    const context=state.modalContext;
    if(context?.id!==state.selectedId||context.auth!==state.authEpoch||context.selection!==state.selectionEpoch){closeModal(false);return;}
    setHtml($('#run-usage-modal-content'),usageHtml(currentProjection()));
  }
  function showCapabilityCenter() {
    if(!state.authenticated||!state.catalog)return;
    saveDraft();
    const context={id:state.selectedId,auth:state.authEpoch,selection:state.selectionEpoch,tab:state.selectedId?'tools':'mcp',query:'',filter:'all',loading:false,error:'',inventory:null};
    const body='<p class="small muted capability-scope">'+label('capabilityScope')+'</p><div class="capability-tabs" role="group" aria-label="'+label('capabilityCenter')+'">'+['tools','skills','mcp','permissions'].map(tab=>'<button type="button" data-action="capability-tab" data-testid="capability-tab-'+tab+'" data-tab="'+tab+'" aria-pressed="false">'+label('capability_'+tab)+'</button>').join('')+'</div><div id="capability-filter-row" class="capability-filters"><div class="field"><label for="capability-search">'+label('capabilitySearch')+'</label><input id="capability-search" data-testid="capability-search" type="search" autocomplete="off"></div><div class="field"><label for="capability-filter">'+label('capabilityEffect')+'</label><select id="capability-filter" data-testid="capability-filter">'+['all','selected','pure','read_only','side_effect'].map(filter=>'<option value="'+filter+'">'+label(filter==='all'?'all':filter==='selected'?'capabilitySelected':'effect_'+filter)+'</option>').join('')+'</select></div></div><div id="capability-content" data-testid="capability-content"></div>';
    showModal('capability-center',t('capabilityCenter'),body,{footer:button('refresh-capabilities','refreshState',{icon:'refresh',testId:'refresh-capabilities'})+button('close-modal','close'),focus:'.modal-header [data-action="close-modal"]',context});
    modal.classList.add('capability-modal');
    $('#capability-search').addEventListener('input',event=>{if(state.modalContext===context){context.query=event.target.value;renderCapabilityCenter();}});
    $('#capability-filter').addEventListener('change',event=>{if(state.modalContext===context){context.filter=event.target.value;renderCapabilityCenter();}});
    renderCapabilityCenter();
    if(context.id)refreshCapabilities();
  }
  function ownsCapabilities(context) {
    return modal.open&&modal.dataset.kind==='capability-center'&&state.modalContext===context&&context?.auth===state.authEpoch&&context.selection===state.selectionEpoch&&context.id===state.selectedId;
  }
  async function refreshCapabilities() {
    const context=state.modalContext;
    if(!ownsCapabilities(context)||!context.id||context.loading)return;
    context.loading=true;context.error='';context.inventory=null;renderCapabilityCenter();
    try{
      const value=await request('/api/v1/sessions/'+context.id+'/capabilities');
      if(!ownsCapabilities(context))return;
      context.inventory=capabilityInventory(value,context.id);
      if(!context.inventory)throw new RequestError('invalid_response',t('invalidResponse'));
    }catch(error){
      if(ownsCapabilities(context)&&error.code!=='stale_context')context.error=error.status===404?t('capabilityUnavailable'):failureText(error);
    }finally{
      if(ownsCapabilities(context)){context.loading=false;renderCapabilityCenter();}
    }
  }
  function renderCapabilityCenter(){
    const context=state.modalContext;
    if(!ownsCapabilities(context))return;
    const configured=capabilityConfig(state.catalog?.capability_config),inventory=context.inventory,tab=context.tab;
    for(const node of modal.querySelectorAll('[data-action="capability-tab"]'))node.setAttribute('aria-pressed',String(node.dataset.tab===tab));
    $('#capability-filter-row').hidden=tab!=='tools';
    $('[data-testid="refresh-capabilities"]').hidden=!context.id;
    $('[data-testid="refresh-capabilities"]').disabled=context.loading;
    const notice=message=>'<p class="small muted capability-notice">'+label(message)+'</p>';
    const textRow=(title,description,extra='',testId='')=>'<div class="capability-row"'+(testId?' data-testid="'+testId+'"':'')+'><div><strong>'+h(title)+'</strong><small>'+h(description)+'</small></div>'+extra+'</div>';
    const tag=text=>'<span class="pill capability-tag">'+h(text)+'</span>';
    const profile=inventory?.profile??entry()?.config?.profile;
    const profileConfig=configured?.profiles.find(item=>item.id===profile);
    let html='';
    if(tab==='mcp'){
      html='<h3>'+label('capabilityMcpConfigured')+'</h3>'+notice('capabilityMcpScope');
      if(!configured)html+=notice('capabilityUnavailable');
      else if(!configured.mcp.length)html+=notice('capabilityNoMcp');
      else html+=configured.mcp.map(server=>textRow(server.id,server.transport.toUpperCase(),tag(t(server.enabled?'capabilityMcpEnabled':'capabilityMcpDisabled')),'capability-mcp-row')).join('');
    }else if(tab==='permissions'){
      const projection=currentProjection(),decisions=projectAuthorizationHistory(projection);
      html='<h3>'+label('capabilityPermissionHistory')+'</h3>'+notice('capabilityPermissionScope');
      if(!context.id)html+=notice('capabilitySelectSession');
      else if(!decisions.length)html+=notice('capabilityNoDecisions');
      else html+='<p class="small muted">'+h(t('capabilityDecisionCount',{count:decisions.length}))+'</p>'+decisions.slice(0,100).map(decision=>textRow(decision.name,'#'+decision.sequence+' · step '+decision.step+' · attempt '+decision.attempt,tag(t('authorization_'+decision.status)),'capability-decision-row')).join('');
    }else{
      if(!context.id)html+=notice('capabilitySelectSession');
      else if(context.loading)html+=notice('loading');
      else if(context.error)html+='<p class="small muted capability-notice" role="status">'+h(context.error)+'</p>';
      else if(!inventory)html+=notice('capabilityUnavailable');
      else if(inventory.status!=='loaded')html+=notice(inventory.status==='configuration_mismatch'?'capabilityMismatch':'capabilityUnloaded');
      else if(tab==='tools'){
        const tools=filterCapabilityTools(inventory,context.query,context.filter);
        html+='<h3>'+label('capabilitySessionTools')+'</h3>'+notice('capabilityToolScope')+'<p class="small muted" data-testid="capability-tool-count">'+h(t('capabilityToolCount',{shown:tools.length,total:inventory.tools.length}))+'</p>';
        html+=tools.length?tools.map(tool=>textRow(tool.name,t('effect_'+tool.effect)+' · '+t(tool.parallelSafe?'capabilityParallel':'capabilitySerial'),tag(t(tool.selected?'capabilitySelected':'capabilityNotSelected')),'capability-tool-row')).join(''):notice('capabilityNoMatches');
      }else{
        html+='<h3>'+label('capabilityLoadedSkills')+'</h3>'+notice('capabilitySkillScope')+'<p class="small muted">'+h(t('capabilitySourceCount',{count:inventory.sourceCount}))+'</p>';
        html+=inventory.skills.length?inventory.skills.map(id=>textRow(id,t('capabilitySkillLoaded'),'', 'capability-loaded-skill')).join(''):notice('capabilityNoSkills');
      }
      if(tab==='skills'){
        html+='<h3>'+label('capabilityConfiguredSkills')+'</h3>'+notice('capabilityConfiguredScope');
        const profiles=context.id?(profileConfig?[profileConfig]:[]):configured?.profiles??[];
        if(!configured)html+=notice('capabilityUnavailable');
        else if(!profiles.some(item=>item.skills.length))html+=notice('capabilityNoConfiguredSkills');
        else html+=profiles.flatMap(item=>item.skills.map(skill=>textRow(skill,t(item.id),tag(t('capabilityConfigured')),'capability-configured-skill'))).join('');
      }else if(!context.id&&configured){
        html+='<h3>'+label('capabilityConfiguredTools')+'</h3>'+notice('capabilityConfiguredScope');
        html+=configured.profiles.map(item=>'<h4>'+label(item.id)+'</h4>'+item.tools.map(name=>textRow(name,t('capabilityConfigured'))).join('')).join('');
      }
    }
    setHtml($('#capability-content'),html);
  }
  function renderInspector() {
    renderRunUsage();renderCapabilityCenter();
    const target=$('#inspector-content');if(!target)return;
    const openDetails=new Set([...target.querySelectorAll('details[open]')].map(node=>node.dataset.toolId??node.dataset.diagnosticKey));
    const show=html=>{setHtml(target,html);for(const node of target.querySelectorAll('details:not(.change-record)'))if(openDetails.has(node.dataset.toolId??node.dataset.diagnosticKey))node.open=true;};
    setHtml($('#inspector-tabs'),['details','activity','results','changes'].map(name=>`<button type="button" class="inspector-tab ${state.inspectorTab===name?'active':''}" data-action="inspector-tab" data-tab="${name}" aria-pressed="${state.inspectorTab===name}">${label(name)}</button>`).join(''));
    const current=entry(),view=awaitingAdmissionView()?null:state.view,projection=currentProjection();
    const changeScope=JSON.stringify([state.authEpoch,state.selectedId,projection.runId]);
    if(state.changeReview.scope===changeScope)for(const node of target.querySelectorAll('.change-record'))state.changeReview.openById.set(node.dataset.changeId,node.open);
    if(!state.selectedId){show(`<div class="empty-panel">${icon('panel')}${label('selectSession')}</div>`);return;}
    if(state.inspectorTab==='changes'){
      if(state.changeReview.scope!==changeScope)state.changeReview={scope:changeScope,kind:'all',file:'',openById:new Map()};
      const review=state.changeReview,changes=projectChanges(projection.tools);
      const selection=filterChangeRecords(changes,review.kind,review.file);
      review.kind=selection.kind;review.file=selection.file;
      const focused=target.contains(document.activeElement)?document.activeElement.dataset.testid:null;
      const option=(value,name,selected)=>'<option value="'+h(value)+'"'+(selected?' selected':'')+'>'+h(name)+'</option>';
      const filters=changes.length?'<div class="diff-filters"><label for="change-kind-filter">'+label('diffFilterKind')+'</label><select id="change-kind-filter" data-testid="change-kind-filter">'+['all','applied','preview','snapshot'].map(kind=>option(kind,t(kind==='all'?'activity_all':'diff_'+kind)+' ('+selection.counts[kind]+')',review.kind===kind)).join('')+'</select><label for="change-file-filter">'+label('diffFilterFile')+'</label><select id="change-file-filter" data-testid="change-file-filter">'+option('',t('diffAllFiles'),!review.file)+selection.files.map(file=>option(file,file,review.file===file)).join('')+'</select></div><p class="diff-filter-range" data-testid="change-filter-range">'+h(t('diffFilterRange',{shown:selection.records.length,total:changes.length}))+'</p>':'';
      const records=selection.records.map((change,index)=>{
        const path=change.path??(change.paths.length?t('diffFiles',{count:change.paths.length}):change.source);
        const diff=projectDiffLines(change);
        const gutterWidth=diff.rows.reduce((width,row)=>Math.max(width,String(row.old??'').length,String(row.next??'').length),4);
        const preview=diff.rows.map(row=>'<span class="diff-'+row.kind+'" data-old-line="'+h(row.old??'')+'" data-new-line="'+h(row.next??'')+'" data-gutter="'+h(String(row.old??'').padStart(gutterWidth)+' '+String(row.next??'').padStart(gutterWidth))+'">'+h(row.text)+'</span>').join('');
        const open=review.openById.get(change.id)??index===0;
        const stats=change.statsComplete?'<span class="change-stats" aria-label="'+h(t('diffLineStats',{added:change.added,removed:change.removed}))+'"><span class="diff-added-count">+'+change.added+'</span><span class="diff-removed-count">−'+change.removed+'</span></span>':'';
        const actions='<button type="button" class="text-button" data-action="open-change" data-testid="open-change" data-change-id="'+h(change.id)+'">'+icon('file')+label('diffOpenFull')+'</button><button type="button" class="text-button" data-action="copy-change" data-testid="copy-change" data-change-id="'+h(change.id)+'">'+icon('copy')+label('copyDiff')+'</button>';
        return '<details class="change-record" data-testid="change-record" data-change-id="'+h(change.id)+'" data-change-kind="'+h(change.kind)+'" '+(open?'open':'')+'><summary>'+icon('file')+'<span class="change-path" title="'+h(change.paths.join('\n'))+'">'+h(path)+'</span>'+stats+icon('chevron','class="chevron"')+'</summary><div class="change-meta"><span class="change-kind kind-'+h(change.kind)+'">'+label('diff_'+change.kind)+'</span><span>'+h(change.source)+'</span><div class="diff-review-actions">'+actions+'</div></div>'+
          (change.paths.length>1?'<div class="diff-file-list">'+change.paths.map(file=>'<span>'+h(file)+'</span>').join('')+'</div>':'')+
          (change.truncated?'<p class="diff-notice">'+label('diffTruncated')+'</p>':'')+(!change.statsComplete?'<p class="diff-notice">'+label('diffStatsUnknown')+'</p>':'')+
          (diff.numbered?'<div class="diff-gutter-label" aria-hidden="true"><span>'+label('diffOld')+'</span><span>'+label('diffNew')+'</span></div>':'')+
          '<pre class="change-diff'+(diff.numbered?' diff-numbered':'')+'" data-testid="change-diff" tabindex="0" aria-label="'+h(t('changes')+': '+path)+'"><code>'+preview+'</code></pre>'+(diff.limited?'<p class="diff-notice">'+h(t('diffDisplayLimited',{count:2000}))+'</p>':'')+'</details>';
      }).join('');
      show('<div class="change-toolbar"><strong>'+label('changesHeading')+'</strong><span>'+h(t('diffRecordCount',{count:changes.length}))+'</span>'+(selection.records.length?iconButton('collapse-diffs','collapseAllDiffs','chevronDown')+iconButton('expand-diffs','expandAllDiffs','plus'):'')+'</div><p class="result-scope">'+label('changesScope')+'</p>'+filters+'<div class="change-list">'+(records||'<div class="empty-panel">'+icon('diff')+'<strong>'+label(changes.length?'diffNoMatches':'noChangeRecords')+'</strong><p>'+label(changes.length?'diffFilterHelp':'noChangeRecordsHelp')+'</p></div>')+'</div>');
      if(['change-kind-filter','change-file-filter'].includes(focused))target.querySelector('[data-testid="'+focused+'"]')?.focus({preventScroll:true});
      return;
    }
    if(state.inspectorTab==='activity'){
      const scope=JSON.stringify([state.authEpoch,state.selectedId,projection.runId]);
      if(state.activityScope!==scope){state.activityScope=scope;state.activityFilter='all';}
      const activity=projectRunActivity(projection,state.activityFilter);
      const focused=target.contains(document.activeElement)&&document.activeElement?.dataset.action==='activity-filter'?document.activeElement.dataset.filter:null;
      const filters=['all','tools','model','control'].map(filter=>'<button type="button" class="activity-filter" data-action="activity-filter" data-testid="activity-filter-'+filter+'" data-filter="'+filter+'" aria-pressed="'+(activity.filter===filter)+'">'+label('activity_'+filter)+' <span>'+activity.totals[filter]+'</span></button>').join('');
      const summary='<div class="activity-metrics" data-testid="activity-metrics"><div class="activity-metric"><span>'+label('activityRequests')+'</span><strong>'+activity.requests+'</strong></div><div class="activity-metric"><span>'+label('activityRetries')+'</span><strong>'+activity.retries+'</strong></div></div><div class="activity-tool-states" data-testid="activity-tool-states">'+Object.entries(activity.counts).filter(([,count])=>count>0).map(([status,count])=>'<span class="activity-state state-'+status+'" data-testid="activity-count-'+status+'">'+label(status)+' <strong>'+count+'</strong></span>').join('')+'</div>';
      const events=activity.rows;
      const rows=events.map(({envelope:item,category,status,detail})=>
        '<li class="activity-item" data-testid="activity-row" data-category="'+category+'" data-run-id="'+h(item.run_id)+'" data-sequence="'+h(item.sequence)+'"><div class="activity-row-heading"><strong>'+h(friendlyEvent(item))+'</strong>'+
        (status?'<span class="activity-state state-'+status+'">'+label(status)+'</span>':'')+'</div>'+
        (detail?'<span class="activity-detail">'+h(detail)+'</span>':'')+
        (item.event.kind==='retry_waiting'&&Number.isSafeInteger(item.event.delay_ms)&&item.event.delay_ms>=0?'<span>'+h(t('activityRetryDelay',{ms:item.event.delay_ms}))+'</span>':'')+
        '<details class="diagnostics" data-diagnostic-key="event-'+item.sequence+'"><summary>'+label('technicalDetails')+'</summary><span>#'+h(item.sequence)+' · run '+h(item.run_id)+' · turn '+h(item.turn_id)+' · step '+h(item.step)+' · attempt '+h(item.attempt)+'</span></details></li>').join('');
      show(runOverview(projection)+summary+'<p class="result-scope">'+label('activityLoadedScope')+'</p><div class="activity-filters" role="group" aria-label="'+label('activity')+'">'+filters+'</div><p class="activity-range" data-testid="activity-range">'+h(t('activityRange',{shown:events.length,total:activity.matched}))+'</p>'+
        (rows?'<ol class="activity-list">'+rows+'</ol>':'<div class="empty-panel">'+icon('activity')+label(activity.totals.all?'activityNoMatches':'noActivity')+'</div>'));
      if(focused)target.querySelector('[data-testid="activity-filter-'+focused+'"]')?.focus({preventScroll:true});
      return;
    }
    if(state.inspectorTab==='results'){
      const answer=projection.report?.final_answer;
      show(runOverview(projection)+`<p class="result-scope">${label('currentRunScope')}</p><div class="result-output">${answer?`<div class="kicker section-kicker">${label('finalAnswer')}</div><div class="message-body" data-testid="current-run-answer">${markdown(answer,t('copyCode'))}</div><div class="result-actions">${button('copy-result','copyAnswer',{icon:'copy',testId:'copy-result'})}</div>`:''}<div data-testid="current-run-tools">${projection.tools.length?`<div class="kicker result-kicker">${label('toolResults')}</div>${projection.tools.map(toolHtml).join('')}`:''}</div>${!projection.tools.length&&!answer?`<div class="empty-panel">${icon('box')}${label('noResults')}</div>`:''}</div>`);
      return;
    }
    const config=current?.config;
    const report=projection.report;
    const stats=report?.stats??{};
    const statNumber=value=>Number.isSafeInteger(value)?new Intl.NumberFormat(language).format(value):t('usageUnknown');

    show(`${runOverview(projection)}<div class="info-card"><h3>${label('taskState')}</h3>${view?pill(view.state):label('phase_synchronizing')}<p>${label(view?.cleanup_confirmed?'cleanupConfirmed':'cleanupPending')}</p></div>
      <div class="info-card"><h3>${label('scopeDetails')}</h3><div class="info-label">${label('model')}</div><div class="info-value">${h(config?.connection??t('usageUnknown'))}</div><div class="info-label">${label('profile')}</div><div class="info-value">${h(config?t(config.profile):t('usageUnknown'))}</div><div class="info-label">${label('environment')}</div><div class="info-value mono">${h(config?.workspace||config?.worker||t('noWorkspace'))}</div></div>
      <div class="info-card"><h3>${label('results')}</h3>${report?`<div class="info-row"><span>${label('time')}</span><span>${Number.isFinite(Number(report.elapsed_ms))?(Number(report.elapsed_ms)/1000).toFixed(1)+' s':label('usageUnknown')}</span></div><div class="info-row"><span>${label('requests')}</span><span>${h(statNumber(stats.attempts))}</span></div>`:`<p>${label('noReport')}</p>`}</div>
      ${usageHtml(projection)}
      <p class="result-scope">${label('fixedBinding')}</p>`);
  }
  function showModal(kind,title,body,{subtitle='',footer='',focus,context=null,anchor=null}={}) {
    const opener=modal.open?state.opener:document.activeElement;
    if(modal.open)closeModal(false);
    state.modalVersion++;
    state.opener=opener;
    state.modalContext=context;
    state.popoverAnchor=anchor;
    modal.dataset.kind=kind;
    modal.className='modal'+(kind==='command'?' command-modal':'')+(anchor?' context-popover':'');
    modal.innerHTML=`<div class="modal-shell"><div class="modal-header"><div><h2 id="modal-title">${h(title)}</h2>${subtitle?`<p>${h(subtitle)}</p>`:''}</div>${iconButton('close-modal','close','close')}</div><div class="modal-body">${body}</div>${footer?`<div class="modal-footer">${footer}</div>`:''}</div>`;
    modal.setAttribute('aria-labelledby','modal-title');
    modal.removeAttribute('aria-label');
    let node=focus?modal.querySelector(focus):modal.querySelector('input,select,button');
    if(node?.tagName==='SELECT'&&matchMedia('(pointer: coarse)').matches){
      // Choose focus before opening so iOS does not present its native select menu.
      node=modal.querySelector('#modal-title');node.tabIndex=-1;node.setAttribute('autofocus','');
    }
    modal.showModal();
    node?.focus();
    if(anchor)positionContextPopover();
  }
  function positionContextPopover() {
    if(!modal.open||!state.popoverAnchor)return;
    const anchor=$(state.popoverAnchor);if(!anchor)return;
    const viewport=window.visualViewport,viewportHeight=viewport?.height??window.innerHeight;
    const top=viewport?.offsetTop??0,left=viewport?.offsetLeft??0,width=viewport?.width??window.innerWidth;
    modal.style.setProperty('--popover-max-height',Math.max(120,viewportHeight-24)+'px');
    const source=anchor.getBoundingClientRect(),box=modal.getBoundingClientRect();
    const x=Math.max(left+12,Math.min(left+width-box.width-12,source.left));
    const below=source.bottom+8,above=source.top-box.height-8;
    const preferred=modal.dataset.kind==='environment-menu'?below:above>=top+12?above:below;
    const y=Math.max(top+12,Math.min(top+viewportHeight-box.height-12,preferred));
    modal.style.setProperty('--popover-x',x+'px');modal.style.setProperty('--popover-y',y+'px');
  }
  function closeModal(restore=true) {
    if(!modal.open)return;
    const active=document.activeElement;
    const shouldRestore=restore&&(!active||active===document.body||modal.contains(active));
    const returnControl=state.modalContext?.returnControl,returnChange=state.modalContext?.returnChange;
    modal.close();state.modalVersion++;state.modalContext=null;state.popoverAnchor=null;
    if(shouldRestore){
      let opener=state.opener;
      if(!opener?.isConnected&&returnControl?.id===state.selectedId&&returnControl.auth===state.authEpoch){
        opener=[...document.querySelectorAll(returnControl.scope+' [data-action="open-tool-part"]')].find(node=>node.dataset.cardKey===returnControl.key&&node.dataset.part===returnControl.part);
      }
      if(!opener?.isConnected&&returnChange?.id===state.selectedId&&returnChange.auth===state.authEpoch&&returnChange.runId===currentProjection().runId){
        opener=[...document.querySelectorAll('#inspector-content [data-action="open-change"]')].find(node=>node.dataset.changeId===returnChange.key);
      }
      if(!opener?.isConnected||opener===document.body||modal.contains(opener)||!opener.getClientRects().length){const prompt=$('#prompt');opener=prompt&&!prompt.disabled&&prompt.getClientRects().length?prompt:$('[data-testid="find-conversation"]');}
      opener?.focus({preventScroll:true});
    }
    state.opener=null;
  }
  function availableContext(preferredProfile=null,base=rememberedContext) {
    const catalog=state.catalog;
    if(!catalog)return {config:null,environment:'',fallback:false};
    const source=base&&typeof base==='object'?base:null;
    const connection=catalog.connections.some(item=>item.id===source?.connection)?source.connection:catalog.connections[0]?.id;
    const profile=catalog.profiles.includes(preferredProfile)?preferredProfile:catalog.profiles.includes(source?.profile)?source.profile:catalog.profiles[0];
    let environment='';
    if(typeof source?.workspace==='string'&&catalog.workspaces.includes(source.workspace))environment='workspace:'+source.workspace;
    else if(typeof source?.worker==='string'&&catalog.workers.includes(source.worker))environment='worker:'+source.worker;
    else if(profile==='basic')environment='none';
    else if(catalog.workspaces.length)environment='workspace:'+catalog.workspaces[0];
    else if(catalog.workers.length)environment='worker:'+catalog.workers[0];
    const fallback=Boolean(source&&(connection!==source.connection||(!preferredProfile&&profile!==source.profile)||(source.workspace&&!catalog.workspaces.includes(source.workspace))||(source.worker&&!catalog.workers.includes(source.worker))));
    return {config:{connection,profile,workspace:environment.startsWith('workspace:')?environment.slice(10):null,worker:environment.startsWith('worker:')?environment.slice(7):null},environment,fallback};
  }
  function storeComposerContext(config) {
    state.composerContext=config;state.createError=null;
    writeStorage('sessionStorage','ex-agent:composer-context:v1',config);
  }
  function newDraft(groupKey=null) {
    saveDraft();saveReadingPosition();resetReader(null);
    const retained=state.drafts['@new']?.trim()?state.composerContext:null;
    let base=retained??entry()?.config??state.composerContext??rememberedContext;
    if(groupKey){
      const group=groupSessionsByEnvironment(state.entries).find(item=>item.key===groupKey);
      if(!group||group.kind==='unknown')return;
      base={...availableContext(null,base).config,workspace:group.kind==='workspace'?group.value:null,worker:group.kind==='worker'?group.value:null};
      if(group.kind==='general')base.profile='basic';
    }
    const defaults=availableContext(null,base);storeComposerContext(defaults.config);
    state.selectionEpoch++;state.syncEpoch++;state.selectedId=null;state.view=null;state.events=[];state.cursor=0;state.cards=[];state.eventError=false;state.historyLimited=false;state.loadError=null;state.syncing=false;state.tab='conversation';
    closeModal(false);setNavigationOpen(false,false);setRoute(null,'conversation');
    if($('#prompt'))$('#prompt').value=currentDraft();
    if(defaults.fallback)state.createError=t('contextUnavailable');
    renderHeader();renderComposer();renderConversation(true);renderSessions();renderLayout();renderInspector();resizeComposer();$('#prompt')?.focus();
  }
  function showComposerPicker(kind) {
    if(!['model','profile','environment','effort'].includes(kind)||!state.catalog||state.busy)return;
    if(state.selectedId&&kind!=='effort'){createOptions(null,{inheritCurrent:true});return;}
    saveDraft();const defaults=availableContext(null,state.composerContext??rememberedContext),config=state.selectedId?entry()?.config:defaults.config;
    if(!config)return;
    const currentConnection=state.catalog.connections.find(connection=>connection.id===config.connection);
    const pickerTitle=kind==='model'?'chooseModel':kind==='profile'?'chooseProfile':kind==='effort'?'reasoningEffort':'chooseEnvironment';
    const options=kind==='model'?state.catalog.connections.map(connection=>({value:connection.id,title:connection.model,description:modelConnectionLabel(connection),icon:'spark'}))
      :kind==='effort'?modelVariants(currentConnection).map(connection=>({value:connection.id,title:effortText(connection),description:connection.model+' · '+connection.id,icon:'spark'}))
      :kind==='profile'?state.catalog.profiles.map(profile=>({value:profile,title:t(profile),description:t('profileHelp_'+profile),icon:profile==='coding'?'code':profile==='office'?'file':'chat'}))
      :[...(config.profile==='basic'?[{value:'none',title:t('noWorkspace'),description:t('noWorkspaceHelp'),icon:'chat'}]:[]),...state.catalog.workspaces.map(path=>({value:'workspace:'+path,title:environmentName({kind:'workspace',value:path}),description:path,icon:'folder'})),...state.catalog.workers.map(worker=>({value:'worker:'+worker,title:worker,description:t('workerLocationHelp'),icon:'globe'}))];
    const selected=['model','effort'].includes(kind)?config.connection:kind==='profile'?config.profile:defaults.environment;
    const context={kind,config,options,selected,auth:state.authEpoch,selection:state.selectionEpoch,sourceSessionId:state.selectedId};
    const searchable=kind!=='profile';
    showModal('composer-picker',t(pickerTitle),`${searchable?`<div class="picker-search">${icon('search')}<input id="picker-search" data-testid="composer-picker-search" type="search" aria-label="${label('contextSearch')}" placeholder="${label('contextSearch')}" autocomplete="off" aria-controls="picker-options"></div>`:''}<div id="picker-options" class="picker-options" role="listbox" aria-label="${label(pickerTitle)}"></div><p class="small muted picker-help">${label('hostConfiguration')}</p>`,{focus:'.modal-header [data-action="close-modal"]',context,anchor:kind==='model'?'#model-control':kind==='profile'?'#profile-control':kind==='effort'?'#effort-control':'#environment-control'});
    const render=()=>{
      if(state.modalContext!==context)return;
      const needle=$('#picker-search')?.value.trim().toLocaleLowerCase()??'';
      const matching=options.filter(option=>!needle||(option.title+' '+option.description).toLocaleLowerCase().includes(needle));
      setHtml($('#picker-options'),matching.length?matching.map(option=>`<button type="button" class="picker-option" data-action="choose-composer-option" data-testid="composer-option" data-kind="${kind}" data-value="${h(option.value)}" role="option" aria-selected="${option.value===selected}">${icon(option.icon)}<span><strong>${h(option.title)}</strong><small>${h(option.description)}</small></span>${option.value===selected?icon('check'):''}</button>`).join(''):`<p class="empty-options">${label('noContextMatches')}</p>`);
      positionContextPopover();
    };
    $('#picker-search')?.addEventListener('input',render);
    modal.querySelector('.modal-shell').addEventListener('keydown',event=>{
      if(event.isComposing||!['ArrowDown','ArrowUp','Home','End'].includes(event.key))return;
      if((event.key==='Home'||event.key==='End')&&event.target.tagName==='INPUT')return;
      const buttons=[...modal.querySelectorAll('[data-testid="composer-option"]')];if(!buttons.length)return;
      const at=buttons.indexOf(document.activeElement);event.preventDefault();
      const next=event.key==='Home'?0:event.key==='End'?buttons.length-1:at<0?(event.key==='ArrowDown'?0:buttons.length-1):Math.max(0,Math.min(buttons.length-1,at+(event.key==='ArrowDown'?1:-1)));
      buttons[next].focus();buttons[next].scrollIntoView({block:'nearest'});
    });
    render();
  }
  function chooseComposerOption(value) {
    const context=state.modalContext;
    if(!modal.open||modal.dataset.kind!=='composer-picker'||!context||state.busy||context.auth!==state.authEpoch||context.selection!==state.selectionEpoch||state.selectedId!==context.sourceSessionId||!context.options.some(option=>option.value===value))return;
    const candidate={...context.config};
    if(context.kind==='effort'&&state.selectedId){
      if(value===candidate.connection){closeModal();return;}
      closeModal();
      createOptions(null,{inheritCurrent:true,preferredConnection:value});
      return;
    }
    if(['model','effort'].includes(context.kind))candidate.connection=value;
    else if(context.kind==='profile')candidate.profile=value;
    else{candidate.workspace=value.startsWith('workspace:')?value.slice(10):null;candidate.worker=value.startsWith('worker:')?value.slice(7):null;}
    storeComposerContext(availableContext(null,candidate).config);
    closeModal();renderComposer();resizeComposer();
  }
  function createOptions(preferredProfile=null,{submitDraft=false,inheritCurrent=false,preferredConnection=null}={}) {
    const catalog=state.catalog;if(!catalog){notify(t('networkError'));return;}
    if(!catalog.connections.length){notify(t('noAvailableModel'));return;}
    saveDraft();
    const sourceKey=inheritCurrent&&state.selectedId?state.selectedId:'@new';
    const draft=typeof state.drafts[sourceKey]==='string'?state.drafts[sourceKey]:'';
    const source=entry()?.config??state.composerContext??rememberedContext;
    const defaults=availableContext(preferredProfile,source),chosen=defaults.config;
    if(preferredConnection&&catalog.connections.some(c=>c.id===preferredConnection))chosen.connection=preferredConnection;
    const context={id:newId('session'),auth:state.authEpoch,selection:state.selectionEpoch,sourceSessionId:state.selectedId,sourceKey,draft,submitDraft:submitDraft&&Boolean(draft.trim()),submitAttempted:false};
    const body=`<form id="new-session-form">
      ${draft?`<div class="task-preview" data-testid="task-preview"><strong>${label(context.submitDraft?'taskToSend':'draftForNewSession')}</strong><pre>${h(draft.slice(0,4000))}</pre>${draft.length>4000?`<p class="small muted">${label('previewTruncated')}</p>`:''}</div>`:''}
      ${source?`<p class="small muted readable" data-testid="context-defaults">${label(defaults.fallback?'contextUnavailable':'contextRemembered')}</p>`:''}
      <div class="field"><label for="session-model">${label('model')}</label><select id="session-model" data-testid="session-model">${catalog.connections.map(c=>`<option value="${h(c.id)}" ${c.id===chosen.connection?'selected':''}>${h(modelConnectionLabel(c))}</option>`).join('')}</select></div>
      <div class="field"><label for="session-profile">${label('profile')}</label><select id="session-profile" data-testid="session-profile">${catalog.profiles.map(profile=>`<option value="${h(profile)}" ${profile===chosen.profile?'selected':''}>${h(t(profile))}</option>`).join('')}</select></div>
      <div class="field"><label for="session-environment">${label('environment')}</label><select id="session-environment" data-testid="session-environment"></select><small id="environment-help"></small></div>
      <div id="create-error" class="form-error" role="alert" hidden></div>
      <p class="small muted">${label('sessionBinding')}</p>
    </form>`;
    showModal('new-session',t('newSession'),body,{subtitle:t(context.submitDraft?'confirmTaskContext':'newSessionHint'),footer:button('close-modal','cancel')+button('create-session',context.submitDraft?'createAndSend':'createSession',{className:'primary',testId:'create-session'}),focus:'.modal-header [data-action="close-modal"]',context});
    const updateEnvironments=(initial=false)=>{
      const profile=$('#session-profile').value,select=$('#session-environment');
      const previous=initial?defaults.environment:select.value;
      const options=[];
      if(profile==='basic')options.push({value:'none',text:t('noWorkspace')});
      catalog.workspaces.forEach(path=>options.push({value:'workspace:'+path,text:t('localWorkspace')+' · '+path}));
      catalog.workers.forEach(worker=>options.push({value:'worker:'+worker,text:t('worker')+' · '+worker}));
      select.innerHTML=options.map(item=>`<option value="${h(item.value)}">${h(item.text)}</option>`).join('');
      if(options.some(item=>item.value===previous))select.value=previous;
      $('#environment-help').textContent=options.length?t('hostConfiguration'):t('noAvailableEnvironment');
      $('[data-testid="create-session"]').disabled=!options.length;
    };
    $('#session-profile').addEventListener('change',()=>updateEnvironments());
    $('#new-session-form').addEventListener('submit',event=>{event.preventDefault();createSession();});updateEnvironments(true);
  }
  async function createSession() {
    const context=state.modalContext;
    if(!modal.open||modal.dataset.kind!=='new-session'||!context||context.auth!==state.authEpoch||context.selection!==state.selectionEpoch||state.busy)return;
    const connection=$('#session-model').value,profile=$('#session-profile').value,value=$('#session-environment').value;
    const catalog=state.catalog;if(!catalog.connections.some(c=>c.id===connection)||!catalog.profiles.includes(profile))return;
    let workspace=null,worker=null;
    if(value.startsWith('workspace:')){workspace=value.slice(10);if(!catalog.workspaces.includes(workspace))return;}
    else if(value.startsWith('worker:')){worker=value.slice(7);if(!catalog.workers.includes(worker))return;}
    else if(value!=='none'||profile!=='basic')return;
    const config={id:context.id,workspace,profile,connection,worker};
    const ownsModal=()=>modal.open&&state.modalContext===context&&modal.dataset.kind==='new-session';
    const submit=$('[data-testid="create-session"]'),choices=[...modal.querySelectorAll('#new-session-form select')];
    return createConfiguredSession(context,config,{owns:ownsModal,close:()=>closeModal(false),submit,choices,errorNode:()=>ownsModal()?modal.querySelector('#create-error'):null});
  }
  async function createFromComposer() {
    if(state.selectedId||state.busy||!state.catalog)return;
    saveDraft();const chosen=availableContext(null,state.composerContext??rememberedContext).config;
    if(!chosen?.connection||!state.catalog.connections.some(item=>item.id===chosen.connection)||!state.catalog.profiles.includes(chosen.profile))return;
    if(chosen.workspace?!state.catalog.workspaces.includes(chosen.workspace):chosen.worker?!state.catalog.workers.includes(chosen.worker):chosen.profile!=='basic'){notify(t('noAvailableEnvironment'));return;}
    const draft=currentDraft();if(!draft.trim())return;
    const context={id:newId('session'),auth:state.authEpoch,selection:state.selectionEpoch,sourceSessionId:null,sourceKey:'@new',draft,submitDraft:true,submitAttempted:false};
    state.homeCreate=context;state.createError=null;
    const owns=()=>state.homeCreate===context&&state.selectedId===null&&state.selectionEpoch===context.selection&&currentDraft()===draft;
    return createConfiguredSession(context,{id:context.id,...chosen},{owns,close:()=>{if(state.homeCreate===context)state.homeCreate=null;},errorNode:()=>null});
  }
  async function createConfiguredSession(context,config,{owns,close,submit=null,choices=[],errorNode}) {
    const {id,connection,profile,workspace,worker}=config;
    const draft=context.draft;
    const auth=state.authEpoch,selection=state.selectionEpoch;
    state.busy=true;if(submit)submit.disabled=true;
    for(const choice of choices)choice.disabled=true;
    renderComposer();
    async function accepted(view){
      if(auth!==state.authEpoch)return;
      const canNavigate=owns()&&selection===state.selectionEpoch&&state.selectedId===context.sourceSessionId;
      const existing=state.entries.find(item=>item.config.id===id);
      if(existing)existing.view=view;
      else state.entries.unshift({config,view,last_prompt:null,event_cursor:0,metadata:{title:null,archived:false,revision:0}});
      rememberedContext={connection,profile,workspace,worker};writeStorage('localStorage','ex-agent:context:v1',rememberedContext);
      if(draft&&!Object.hasOwn(state.drafts,id))state.drafts[id]=draft;
      writeStorage('sessionStorage','ex-agent:drafts',state.drafts);renderSessions();
      if(!canNavigate){notify(t('sessionCreated'));return;}
      close();
      const selected=selectSession(id),newSelection=state.selectionEpoch;
      if(context.sourceKey==='@new'&&state.drafts['@new']===draft){delete state.drafts['@new'];writeStorage('sessionStorage','ex-agent:drafts',state.drafts);}
      await selected;
      if(auth!==state.authEpoch||newSelection!==state.selectionEpoch||state.selectedId!==id)return;
      if(context.submitDraft&&!context.submitAttempted&&currentDraft()===draft&&!state.loadError&&state.view?.state==='idle'&&state.view.cleanup_confirmed){
        context.submitAttempted=true;state.busy=false;
        await submitTask();
      }else{notify(t(context.submitDraft?'createdDraftOnly':'sessionCreated'));$('#prompt')?.focus();}
    }
    try{
      await accepted(validateView(await request('/api/v1/sessions',{method:'POST',body:config}),id));
    }catch(error){
      if(auth!==state.authEpoch||error.code==='stale_context')return;
      if(error.code==='transport_unknown'||error.code==='invalid_response'||error.status>=500){
        try{await accepted(validateView(await request('/api/v1/sessions/'+id),id));return;}catch{}
      }
      const node=errorNode();
      if(node){node.textContent=failureText(error);node.hidden=false;}
      else{if(owns())state.createError=failureText(error);notify(failureText(error));}
    }finally{if(auth===state.authEpoch){state.busy=false;if(submit?.isConnected&&owns()){submit.disabled=false;for(const choice of choices)choice.disabled=false;}if(state.homeCreate===context)state.homeCreate=null;renderComposer();}}
  }
  async function submitTask() {
    const input=$('#prompt');if(!input||state.busy)return;
    if(currentSubmission()||awaitingAdmissionView()||state.uncertainActions.has(state.selectedId)){notify(t('noActionsWhileUncertain'));return;}
    const prompt=input.value;
    if(!prompt.trim()){notify(t('emptyPrompt'));return;}
    if(utf8Length(prompt)>(state.catalog?.max_prompt_bytes??0)){notify(t('promptTooLarge'));return;}
    if(!state.selectedId){await createFromComposer();return;}
    if(!state.view||!['idle','completed','failed','cancelled'].includes(state.view.state)||!state.view.cleanup_confirmed)return;
    const id=state.selectedId,requestId=newId('run'),epoch=state.selectionEpoch,auth=state.authEpoch;
    const submission={sessionId:id,requestId,prompt};
    state.submissions[id]=submission;rememberSubmissions();state.busy=true;saveDraft();renderComposer();
    try{
      const receipt=await request('/api/v1/sessions/'+id+'/runs',{method:'POST',body:{request_id:requestId,prompt}});
      if(auth!==state.authEpoch)return;
      if(receipt.session_id!==id||receipt.request_id!==requestId||typeof receipt.already_exists!=='boolean')throw new RequestError('invalid_response',t('invalidResponse'));
      recordAdmission(submission);
      if(epoch===state.selectionEpoch)await syncSession(true,true);
    }catch(error){
      if(error.code!=='stale_context'&&isPreAdmissionRefusal(error)&&state.submissions[id]===submission){delete state.submissions[id];rememberSubmissions();}
      if(auth!==state.authEpoch||error.code==='stale_context')return;
      notify(failureText(error));
    }finally{if(auth===state.authEpoch){state.busy=false;renderComposer();resizeComposer();renderSessions();}}
  }
  function recordAdmission(submission) {
    const id=submission.sessionId;
    state.admittedRequests.set(id,{requestId:submission.requestId,prompt:submission.prompt});
    delete state.submissions[id];rememberSubmissions();
    if(state.drafts[id]===submission.prompt)state.drafts[id]='';
    writeStorage('sessionStorage','ex-agent:drafts',state.drafts);
    const current=state.entries.find(item=>item.config.id===id);if(current)current.last_prompt=submission.prompt;
    if(state.selectedId===id){
      const input=$('#prompt');if(input?.value===submission.prompt)input.value='';
      // Invalidate reads started before this receipt, including their finally.
      state.syncEpoch++;state.syncing=false;state.view=null;
      renderHeader();renderComposer();renderInspector();renderSessions();
    }
  }
  async function checkReceipt() {
    const submission=currentSubmission();if(!submission||state.busy)return;
    const epoch=state.selectionEpoch,auth=state.authEpoch;state.busy=true;renderComposer();
    try{
      const receipt=await request('/api/v1/sessions/'+submission.sessionId+'/requests/'+submission.requestId);
      if(auth!==state.authEpoch)return;
      if(!receiptMatches(receipt,submission)){notify(t('receiptMismatch'));return;}
      recordAdmission(submission);
      if(epoch===state.selectionEpoch){notify(t('receiptFound'));await syncSession(true,true);}
    }catch(error){if(auth===state.authEpoch&&error.code!=='stale_context')notify(error.status===404?t('receiptMissing'):failureText(error));}
    finally{if(auth===state.authEpoch){state.busy=false;renderComposer();}}
  }
  function reviewAction() {
    if(awaitingAdmissionView()||currentSubmission())return;
    const pending=state.view?.pending;if(!pending||!state.view?.request_id)return;
    const context={id:state.selectedId,requestId:state.view.request_id,fingerprint:pending.fingerprint,auth:state.authEpoch};
    const worker=entry()?.config?.worker;
    const body=`<div class="approval-detail"><div class="info-label">${label('tool')}</div><div class="info-value"><strong>${h(pending.tool_name)}</strong></div><div class="info-label">${label('environment')}</div><div class="info-value">${h(worker?t('worker')+' · '+worker:t('currentService'))}</div>${pending.workspace?`<div class="info-label">${label('localWorkspace')}</div><div class="info-value mono">${h(pending.workspace)}</div>`:''}</div><div class="field"><label>${label('arguments')}</label><pre tabindex="0" data-testid="approval-arguments">${h(formatJson(pending.arguments))}</pre></div><details class="diagnostics"><summary>${label('technicalDetails')}</summary><div class="info-label">${label('environment')}</div><div class="info-value mono">${h(pending.environment_id)}</div><div class="info-label">${label('fingerprint')}</div><div class="info-value mono">${h(pending.fingerprint)}</div></details><p class="small muted">${label('noPermissionEscalation')}</p><div id="action-error" role="alert" class="form-error" hidden></div>`;
    showModal('approval',t('approvalTitle'),body,{subtitle:t('approvalBody'),footer:button('deny','deny',{className:'danger left',testId:'deny-action'})+button('close-modal','cancel')+button('approve','approve',{className:'primary',testId:'approve-action'}),context});
  }
  function confirmControl(action) {
    if(awaitingAdmissionView()||currentSubmission())return;
    if(!state.view?.request_id)return;
    const context={id:state.selectedId,requestId:state.view.request_id,auth:state.authEpoch};
    showModal(action,t(action==='cancel'?'stopTitle':'resumeTitle'),`<p class="small muted readable">${label(action==='cancel'?'cancelHelp':'resumeBody')}</p><div id="action-error" class="form-error" role="alert" hidden></div>`,{footer:button('close-modal','cancel')+button('execute-control',action==='cancel'?'confirmStop':'resumeAction',{className:action==='cancel'?'danger':'primary'}),context:{...context,action}});
  }
  async function executeAction(action) {
  const context=state.modalContext;
  if(!context||context.auth!==state.authEpoch||context.id!==state.selectedId||context.requestId!==state.view?.request_id){notify(t('staleSession'));closeModal();return;}
  if(['approve','deny'].includes(action)&&state.view.pending?.fingerprint!==context.fingerprint){notify(t('approvalChanged'));closeModal();return;}
  if(state.busy||currentSubmission()||awaitingAdmissionView()||state.uncertainActions.has(context.id)){notify(t('noActionsWhileUncertain'));return;}
  const ownsModal=()=>modal.open&&state.modalContext===context;
  state.busy=true;for(const b of modal.querySelectorAll('button'))b.disabled=true;
  const body={request_id:context.requestId};if(context.fingerprint)body.fingerprint=context.fingerprint;
  try{
    const view=validateView(await request('/api/v1/sessions/'+context.id+'/'+action,{method:'POST',body}),context.id);
    if(context.auth!==state.authEpoch)return;
    const item=state.entries.find(item=>item.config.id===context.id);if(item)item.view=view;
    if(state.selectedId===context.id)state.view=view;
    if(ownsModal())closeModal(false);
    if(state.selectedId===context.id)await syncSession(true,true);
    renderSessions();
  }catch(error){
    if(context.auth!==state.authEpoch||error.code==='stale_context')return;
    if(error.code==='transport_unknown'||error.code==='invalid_response'||error.status>=500)state.uncertainActions.set(context.id,{...context,action});
    const errorNode=ownsModal()?modal.querySelector('#action-error'):null;
    if(errorNode){errorNode.textContent=failureText(error);errorNode.hidden=false;}
    if(state.uncertainActions.has(context.id)){
      if(ownsModal())closeModal(false);
      notify(t('uncertainAction'));if(state.selectedId===context.id)await syncSession();
    }else if(!errorNode)notify(failureText(error));
  }finally{
    if(context.auth===state.authEpoch){
      state.busy=false;
      if(ownsModal())for(const b of modal.querySelectorAll('button'))b.disabled=false;
      renderComposer();renderHeader();renderSessions();
    }
  }
}
  const settingsSections=[['general','settingsGeneral','settings'],['reading','settingsReading','file'],['models','settingsModels','spark'],['about','settingsAbout','globe']];
  function settings() {
    const body=`<div class="settings-layout"><nav id="settings-tabs" class="settings-nav" role="tablist" aria-label="${label('settingsNavigation')}" aria-orientation="${isMobile()?'horizontal':'vertical'}">${settingsSections.map(([section,name,iconName])=>`<button type="button" id="settings-tab-${section}" role="tab" data-action="settings-section" data-testid="settings-tab" data-section="${section}" aria-controls="settings-panel" aria-selected="${section===state.settingsSection}" tabindex="${section===state.settingsSection?'0':'-1'}">${icon(iconName)}${label(name)}</button>`).join('')}</nav><div id="settings-panel" class="settings-pane" role="tabpanel" tabindex="0"></div></div>`;
    showModal('settings',t('settings'),body,{footer:button('confirm-logout','logout',{className:'danger left',icon:'logout'})+button('show-shortcuts','shortcuts',{testId:'open-shortcuts'})+button('close-modal','close'),focus:'#settings-tab-'+state.settingsSection});
    modal.classList.add('settings-modal');renderSettingsSection(state.settingsSection);
    $('#settings-tabs').addEventListener('keydown',event=>{
      if(event.isComposing||event.keyCode===229||event.repeat||event.altKey||event.ctrlKey||event.metaKey||!['ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
      const tabs=[...$('#settings-tabs').querySelectorAll('[role="tab"]')],index=tabs.indexOf(document.activeElement);if(index<0)return;
      event.preventDefault();
      const next=event.key==='Home'?0:event.key==='End'?tabs.length-1:(index+(['ArrowDown','ArrowRight'].includes(event.key)?1:-1)+tabs.length)%tabs.length;
      renderSettingsSection(tabs[next].dataset.section);tabs[next].focus();
    });
  }
  function renderSettingsSection(section) {
    if(!modal.open||modal.dataset.kind!=='settings'||!settingsSections.some(item=>item[0]===section))return;
    state.settingsSection=section;
    for(const tab of $('#settings-tabs').querySelectorAll('[role="tab"]')){const selected=tab.dataset.section===section;tab.setAttribute('aria-selected',String(selected));tab.tabIndex=selected?0:-1;}
    const panel=$('#settings-panel');panel.setAttribute('aria-labelledby','settings-tab-'+section);
    if(section==='general')panel.innerHTML=`<section class="setting-section"><h3>${label('appearance')}</h3><div class="choice-group">${[['light','sun'],['dark','moon'],['system','monitor']].map(([name,iconName])=>`<button type="button" class="choice ${theme===name?'selected':''}" data-action="set-theme" data-theme="${name}" aria-pressed="${theme===name}">${icon(iconName)}${label(name)}</button>`).join('')}</div></section><section class="setting-section"><h3>${label('language')}</h3><div class="choice-group"><button type="button" class="choice ${language==='zh'?'selected':''}" data-action="set-language" data-language="zh" aria-pressed="${language==='zh'}">简体中文</button><button type="button" class="choice ${language==='en'?'selected':''}" data-action="set-language" data-language="en" aria-pressed="${language==='en'}">English</button></div></section><div class="preference-row"><div><label for="send-mode">${label('sendMode')}</label><p id="send-mode-help" class="preference-description"></p></div><div class="field"><select id="send-mode" data-testid="send-mode" aria-describedby="send-mode-help">${[['modifier','sendModeModifier'],['enter','sendModeEnter']].map(([value,name])=>`<option value="${value}" ${value===interaction.sendMode?'selected':''}>${label(name)}</option>`).join('')}</select></div></div><p class="preference-description">${label('preferenceScopeHelp')}</p>`;
    else if(section==='reading')panel.innerHTML=`${[['chatFontSize','chat-font-size',[14,16,18]],['codeFontSize','code-font-size',[12,14,16]]].map(([key,id,sizes])=>`<div class="preference-row"><div><label for="${id}">${label(key)}</label></div><div class="field"><select id="${id}" data-testid="${id}">${sizes.map(size=>`<option value="${size}" ${size===interaction[key]?'selected':''}>${h(t('fontPixels',{size}))}</option>`).join('')}</select></div></div>`).join('')}<div class="reading-preview" data-testid="reading-preview"><h3>${label('readingPreview')}</h3><p>${label('readingPreviewBody')}</p></div><pre class="reading-code-preview" data-testid="reading-code-preview"><code>${h('const task = { status: "ready" };\nconsole.log(task.status);')}</code></pre><p class="preference-description">${label('readingScopeHelp')}</p><p>${button('reset-reading','readingDefaults',{testId:'reset-reading'})}</p><p class="preference-description">${label('preferenceScopeHelp')}</p>`;
    else if(section==='models')panel.innerHTML=`<section class="setting-section"><h3>${label('manageModels')}</h3><div class="model-list">${(state.catalog?.connections??[]).map(c=>`<div>${icon('spark')}<div><strong>${h(c.model)}</strong><small>${h(c.id)} · ${h(c.provider==='mock'?t('demoModel'):c.provider)}${configuredReasoningEffort(c)?' · '+h(effortText(c)):''}</small></div></div>`).join('')}</div><p class="preference-description">${label('hostConfiguration')}</p><p>${button('capability-center','capabilityCenter',{icon:'tool',testId:'open-capability-center'})}</p></section>`;
    else panel.innerHTML=`<section class="setting-section"><h3>${label('about')} EX Agent</h3><p class="preference-description">${label('aboutBody')}</p><div class="info-row"><span>${label('version')}</span><span>${h(state.version)}</span></div><div class="info-row"><span>${label('source')}</span><span>${h(location.origin)}</span></div><a href="https://github.com/xzcode/ex-agent" target="_blank" rel="noopener noreferrer" class="small">GitHub · xzcode/ex-agent</a></section>`;
    panel.scrollTop=0;syncInteractionControls();
    $('#send-mode')?.addEventListener('change',event=>{
      applyInteractionSettings({...interaction,sendMode:event.target.value});
      // A longer explanation must not move the active choice behind the footer.
      event.target.scrollIntoView({block:'nearest',inline:'nearest'});
    });
    for(const [id,key] of [['chat-font-size','chatFontSize'],['code-font-size','codeFontSize']])$('#'+id)?.addEventListener('change',event=>applyInteractionSettings({...interaction,[key]:Number(event.target.value)}));
  }
  function syncInteractionControls() {
    for(const [id,key] of [['send-mode','sendMode'],['chat-font-size','chatFontSize'],['code-font-size','codeFontSize']]){const input=$('#'+id);if(input)input.value=String(interaction[key]);}
    const help=$('#send-mode-help');if(help)help.textContent=t(interaction.sendMode==='enter'?'sendModeEnterHelp':'sendModeModifierHelp',{key:modifiedKey('Enter')});
  }
  function applyInteractionSettings(next) {
    const normalized=normalizeInteractionPreferences(next),position=captureComposerEditingPosition();saveDraft();
    const changedReading=normalized.chatFontSize!==interaction.chatFontSize||normalized.codeFontSize!==interaction.codeFontSize;
    if(changedReading&&state.selectedId)state.pendingReading=state.pendingReading??readingPosition();
    interaction=normalized;applyReadingPreferences();savePreferences();updateComposerHints();updateSendAvailability();syncInteractionControls();
    if(changedReading&&state.authenticated){renderConversation(true);renderInspector();}
    resizeComposer();restoreComposerEditingPosition(position);positionContextPopover();
  }
  function resetReadingPreferences() {applyInteractionSettings({...interaction,chatFontSize:14,codeFontSize:12});notify(t('readingDefaultsRestored'));}
  function updatePreference(kind,value) {
    if(!['language','theme'].includes(kind)||kind==='language'&&!['zh','en'].includes(value)||kind==='theme'&&!['system','light','dark'].includes(value))return;
    const position=captureComposerEditingPosition(),opener=state.opener;
    saveDraft();saveReadingPosition();state.pendingReading=state.pendingReading??state.readingPositions.get(state.selectedId)??null;if(kind==='language'){language=value;t=translator(language);}else theme=value;
    applyTheme();
    const wasSettings=modal.open&&modal.dataset.kind==='settings';
    if(state.authenticated){closeModal(false);renderShell();if(wasSettings){settings();state.opener=opener?.isConnected?opener:$('#prompt');}restoreComposerEditingPosition(position);}else renderLogin();
  }
  function shortcutDefinitions() {
    const modified=(key)=>({keys:modifiedKey(key),aliases:'Cmd Command Meta ⌘ Ctrl Control '+key});
    return [
      {group:'Navigation',label:'commandTitle',scope:'Workspace',...modified('K')},
      {group:'Navigation',label:'settings',scope:'Workspace',...modified(',')},
      {group:'Navigation',label:'shortcuts',scope:'Workspace',...modified('/')},
      {group:'Editing',label:'send',scope:'Composer',keys:interaction.sendMode==='enter'?'Enter / '+modifiedKey('Enter'):sendKey(),aliases:'Enter '+modified('Enter').aliases},
      {group:'Editing',label:'shortcutInsertLine',scope:'Composer',keys:interaction.sendMode==='enter'?'Shift + Enter':'Enter',aliases:'Enter Shift'},
      {group:'Editing',label:'restorePrompt',scope:'EmptyComposer',keys:'↑',aliases:'ArrowUp Up'},
      {group:'Find',label:'findConversation',scope:'Workspace',...modified('F')},
      {group:'Find',label:'shortcutNextMatch',scope:'Find',...modified('G')},
      {group:'Find',label:'shortcutPreviousMatch',scope:'Find',...modified('Shift + G')},
      {group:'Find',label:'shortcutNextMatch',scope:'FindInput',keys:'Enter',aliases:'Enter'},
      {group:'Find',label:'shortcutPreviousMatch',scope:'FindInput',keys:'Shift + Enter',aliases:'Shift Enter'},
      {group:'Dialogs',label:'shortcutMenuMove',scope:'Menus',keys:'↑ / ↓',aliases:'ArrowUp ArrowDown Up Down'},
      {group:'Dialogs',label:'shortcutMenuEdges',scope:'Menus',keys:'Home / End',aliases:'Home End'},
      {group:'Dialogs',label:'shortcutSelectAction',scope:'Menus',keys:'Enter',aliases:'Enter'},
      {group:'Dialogs',label:'close',scope:'Dialog',keys:'Esc',aliases:'Escape'}
    ];
  }
  function showShortcuts() {
    showModal('shortcuts',t('shortcuts'),`<div class="shortcuts-search">${icon('search')}<input id="shortcut-search" data-testid="shortcut-search" type="search" aria-label="${label('shortcutsSearch')}" placeholder="${label('shortcutsSearchPlaceholder')}" autocomplete="off" aria-controls="shortcut-results"></div><div id="shortcut-results" class="shortcuts-results" tabindex="0" role="region" aria-label="${label('shortcuts')}"></div>`,{subtitle:t('shortcutsHelpDescription'),footer:button('close-modal','close'),focus:'#shortcut-search'});
    modal.classList.add('shortcuts-modal');
    const render=()=>{
      const needle=$('#shortcut-search').value.trim().toLocaleLowerCase();
      const matches=shortcutDefinitions().filter(item=>!needle||[t(item.label),t('shortcutGroup'+item.group),t('shortcutScope'+item.scope),item.keys,item.aliases].join(' ').toLocaleLowerCase().includes(needle));
      $('#shortcut-results').innerHTML=matches.length?['Navigation','Editing','Find','Dialogs'].map(group=>{
        const rows=matches.filter(item=>item.group===group);return rows.length?`<section class="shortcut-group"><h3>${label('shortcutGroup'+group)}</h3>${rows.map(item=>`<div class="shortcut-item" data-testid="shortcut-row"><div><strong>${label(item.label)}</strong><small>${label('shortcutScope'+item.scope)}</small></div><kbd>${h(item.keys)}</kbd></div>`).join('')}</section>`:'';
      }).join(''):`<div class="shortcuts-empty empty-panel" data-testid="shortcut-empty" role="status">${label('shortcutsNoMatch')}</div>`;
    };
    $('#shortcut-search').addEventListener('input',render);render();
  }
  function commandPalette() {
    if(!state.authenticated)return;
    if(modal.open)closeModal();
    state.modalVersion++;state.opener=document.activeElement;state.modalContext={id:state.selectedId,auth:state.authEpoch,selection:state.selectionEpoch};state.popoverAnchor=null;state.commandIndex=0;modal.dataset.kind='command';modal.className='modal command-modal';
    modal.innerHTML=`<div class="modal-shell"><div class="command-search">${icon('search')}<input id="command-search" role="combobox" aria-expanded="true" aria-controls="command-list" aria-autocomplete="list" aria-label="${label('commandTitle')}" placeholder="${label('commandPlaceholder')}" autocomplete="off"><kbd>Esc</kbd></div><div id="command-list" class="command-list" role="listbox" aria-label="${label('commandTitle')}"></div><div class="command-footer"><span>${label('commandHint')}</span><span>${label('searchHint')}</span></div></div>`;
    modal.setAttribute('aria-label',t('commandTitle'));modal.removeAttribute('aria-labelledby');if(!modal.open)modal.showModal();
    const input=$('#command-search');
    const update=()=>{
      const needle=input.value.toLocaleLowerCase().trim();
      const actions=quickCommands().filter(item=>item.id!=='command'&&(!needle||[t(item.label),t(item.description),item.id].join(' ').toLocaleLowerCase().includes(needle))).map(item=>({kind:'action',...item}));
      const sessions=state.entries.filter(item=>!needle||[sessionTitle(item,''),item.config.id,item.config.connection,item.config.workspace,item.config.worker].filter(Boolean).join(' ').toLocaleLowerCase().includes(needle)).map(item=>({kind:'session',entry:item}));
      state.commandMatches=[...actions,...sessions];state.commandIndex=0;renderCommandResults();
    };
    input.addEventListener('input',update);
    input.addEventListener('keydown',event=>{
      if(event.isComposing||event.keyCode===229||event.repeat||event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey)return;
      if(['ArrowDown','ArrowUp','Home','End'].includes(event.key)){event.preventDefault();const last=Math.max(0,state.commandMatches.length-1);state.commandIndex=event.key==='Home'?0:event.key==='End'?last:Math.min(Math.max(state.commandIndex+(event.key==='ArrowDown'?1:-1),0),last);renderCommandResults();$('#command-list .active')?.scrollIntoView({block:'nearest'});}
      if(event.key==='Enter'){event.preventDefault();const found=state.commandMatches[state.commandIndex];if(found?.kind==='session')selectSession(found.entry.config.id);else if(found)runQuickCommand(found.id);}
    });
    update();input.focus();
  }
  function renderCommandResults() {
    setHtml($('#command-list'),state.commandMatches.length?state.commandMatches.map((match,index)=>{
      const active=index===state.commandIndex,common=`id="command-option-${index}" role="option" aria-selected="${active}" tabindex="-1" class="command-item ${active?'active':''}"`;
      if(match.kind==='action')return `<button type="button" ${common} data-action="quick-command" data-command="${match.id}">${icon(match.icon)}<div><strong>${label(match.label)}</strong><small>${label(match.description)}</small></div></button>`;
      const item=match.entry;return `<button type="button" ${common} data-action="select-session" data-session="${h(item.config.id)}">${icon('chat')}<div><strong>${h(sessionTitle(item,t('newSession')))}</strong><small>${h(item.config.connection)} · ${h(t(item.config.profile))}${item.metadata?.archived?' · '+label('archived'):''}</small></div>${pill(item.view.state)}</button>`;
    }).join(''):`<div class="empty-panel">${label('noMatchingCommands')}</div>`);
    const input=$('#command-search');if(state.commandMatches.length)input?.setAttribute('aria-activedescendant','command-option-'+state.commandIndex);else input?.removeAttribute('aria-activedescendant');
  }
  function quickCommands() {
    const selected=Boolean(state.selectedId);
    return [
      {id:'new-draft',label:'newTask',description:'newSessionHint',icon:'plus',enabled:Boolean(state.catalog)},
      {id:'task-board',label:'taskBoard',description:'taskBoardCommandHelp',icon:'activity',enabled:true},
      {id:'capability-center',label:'capabilityCenter',description:'capabilityCommandHelp',icon:'tool',enabled:Boolean(state.catalog)},
      {id:'find-conversation',label:'findConversation',description:'findActionHelp',icon:'search',enabled:selected},
      {id:'restore-prompt',label:'restorePrompt',description:'restorePromptHelp',icon:'edit',enabled:selected&&!state.historyHasMore&&!state.eventError&&!$('#prompt')?.disabled&&!$('#prompt')?.value&&state.cards.some(card=>card.kind==='user')},
      {id:'show-activity',label:'activity',description:'activityActionHelp',icon:'activity',enabled:selected},
      {id:'run-usage',label:'contextUsage',description:'contextUsageHelp',icon:'activity',enabled:selected},
      {id:'show-results',label:'results',description:'resultsActionHelp',icon:'box',enabled:selected},
      {id:'show-changes',label:'changes',description:'changesActionHelp',icon:'diff',enabled:selected},
      {id:'command',label:'commandTitle',description:'commandActionHelp',icon:'search',enabled:true},
      {id:'settings',label:'settings',description:'settingsActionHelp',icon:'settings',enabled:true},
      {id:'show-shortcuts',label:'shortcuts',description:'shortcutsActionHelp',icon:'code',enabled:true}
    ].filter(item=>item.enabled);
  }
  function composerActions() {
    saveDraft();
    showModal('composer-actions',t('composerActions'),`<div class="quick-actions">${quickCommands().map(item=>`<button type="button" class="quick-action" data-action="quick-command" data-command="${item.id}">${icon(item.icon)}<span><strong>${label(item.label)}</strong><small>${label(item.description)}</small></span></button>`).join('')}</div>`,{context:{id:state.selectedId,auth:state.authEpoch,selection:state.selectionEpoch},anchor:'#composer-actions',focus:'.quick-action'});
    modal.classList.add('action-modal');positionContextPopover();
    modal.querySelector('.quick-actions').addEventListener('keydown',event=>{
      if(event.isComposing||!['ArrowDown','ArrowUp','Home','End'].includes(event.key))return;
      const buttons=[...modal.querySelectorAll('.quick-action')],index=buttons.indexOf(document.activeElement);event.preventDefault();
      const next=event.key==='Home'?0:event.key==='End'?buttons.length-1:(index+(event.key==='ArrowDown'?1:-1)+buttons.length)%buttons.length;
      buttons[next]?.focus();
    });
  }
  function runQuickCommand(id) {
    const context=state.modalContext;
    if(!modal.open||!['command','composer-actions'].includes(modal.dataset.kind)||!context||context.id!==state.selectedId||context.auth!==state.authEpoch||context.selection!==state.selectionEpoch)return;
    if(!quickCommands().some(item=>item.id===id))return;
    closeModal();
    const actions={'new-draft':newDraft,'task-board':taskBoard,'capability-center':showCapabilityCenter,'find-conversation':openFind,'restore-prompt':restorePrompt,'show-activity':()=>showRunPanel('activity'),'run-usage':showRunUsage,'show-results':()=>showRunPanel('results'),'show-changes':()=>showRunPanel('changes'),'command':commandPalette,'settings':settings,'show-shortcuts':showShortcuts};
    actions[id]?.();
  }
  async function sessionOptions() {
  if(!state.selectedId)return;
  const id=state.selectedId,selection=state.selectionEpoch,modalVersion=state.modalVersion;
  try{
    const metadata=await request('/api/v1/sessions/'+id+'/metadata');
    if(id!==state.selectedId||selection!==state.selectionEpoch||modalVersion!==state.modalVersion)return;
    if(!Number.isSafeInteger(metadata.revision)||typeof metadata.archived!=='boolean'||(metadata.title!==null&&typeof metadata.title!=='string'))throw new RequestError('invalid_response',t('invalidResponse'));
    const current=entry();if(current)current.metadata=metadata;
    showModal('session-options',t('sessionOptions'),`<div class="field"><label for="conversation-name">${label('conversationName')}</label><input id="conversation-name" data-testid="conversation-name" maxlength="120" value="${h(metadata.title??'')}" placeholder="${h(sessionTitle(current,t('newSession')))}"></div><div id="metadata-error" class="form-error" role="alert" hidden></div><p class="small muted">${label('archiveHelp')}</p><div class="choice-group spaced">${button('export','exportConversation',{icon:'download',testId:'export-conversation',disabled:Boolean(pendingExport)})}${button('archive',metadata.archived?'unarchive':'archive',{icon:'archive',testId:'archive-session'})}</div>${nativeCapabilities()?`<p class="small muted readable">${label(exportMode()==='downloads'?'nativeExportHelp':'exportPreviewHelp')}</p>`:''}`,{footer:button('close-modal','cancel')+button('rename','save',{className:'primary',testId:'rename-session'}),context:{id,metadata,auth:state.authEpoch},focus:'#conversation-name'});
  }catch(error){if(error.code!=='stale_context'&&selection===state.selectionEpoch&&modalVersion===state.modalVersion)notify(failureText(error));}
}
  async function updateMetadata(archive) {
  const context=state.modalContext;
  if(!context||modal.dataset.kind!=='session-options'||context.id!==state.selectedId||context.auth!==state.authEpoch)return;
  const ownsModal=()=>modal.open&&state.modalContext===context&&modal.dataset.kind==='session-options';
  const title=$('#conversation-name').value.trim()||null;
  const body={title,archived:archive?!context.metadata.archived:context.metadata.archived,expected_revision:context.metadata.revision};
  for(const button of modal.querySelectorAll('button'))button.disabled=true;
  try{
    const metadata=await request('/api/v1/sessions/'+context.id+'/metadata',{method:'POST',body});
    if(context.auth!==state.authEpoch)return;
    if(metadata.title!==body.title||metadata.archived!==body.archived||metadata.revision!==body.expected_revision+1)throw new RequestError('invalid_response',t('invalidResponse'));
    const current=state.entries.find(item=>item.config.id===context.id);if(current)current.metadata=metadata;
    if(ownsModal())closeModal(false);renderSessions();renderHeader();
  }catch(error){
    if(context.auth!==state.authEpoch||error.code==='stale_context')return;
    const message=error.status===409?t('metadataConflict'):failureText(error);
    const node=ownsModal()?modal.querySelector('#metadata-error'):null;
    if(node){node.textContent=message;node.hidden=false;}else notify(message);
  }finally{if(ownsModal())for(const button of modal.querySelectorAll('button'))button.disabled=false;}
}
  async function clipboard(text) {
    try{await navigator.clipboard.writeText(text);notify(t('copied'));}catch{notify(t('copyFailed'));}
  }
  function textPreview(kind,title,text,help) {
    showModal(kind,t(title),`<p class="small muted readable">${h(help)}</p><div class="field"><label for="text-preview">${label(kind==='external-link'?'linkAddress':['tool-output','diff-output'].includes(kind)?'returnedText':'markdownPreview')}</label><textarea id="text-preview" data-testid="text-preview" class="text-preview" rows="${kind==='external-link'?3:10}" readonly spellcheck="false">${h(text)}</textarea></div>`,{footer:button('select-preview','selectAll')+button('copy-preview','copy',{icon:'copy'})+button('close-modal','close'),focus:'#text-preview',context:{previewText:text}});
  }
  function finishExport(detail) {
    if(!pendingExport||detail?.url!==pendingExport.url||!['saved','failed'].includes(detail.status))return;
    const pending=pendingExport;pendingExport=null;clearTimeout(pending.timer);URL.revokeObjectURL(pending.url);
    const control=$('[data-testid="export-conversation"]');if(control)control.disabled=false;
    const saved=detail.status==='saved'&&typeof detail.path==='string'&&detail.path.length>0;
    toastNode.dataset.exportState=saved?'saved':'failed';
    if(saved)notify(t('exportSaved',{path:detail.path}));
    else {
      nativeExportFailed=true;notify(t('exportFailed'));
      // A late export failure must not replace a newer approval or settings dialog.
      if(state.modalVersion===pending.modalVersion&&state.authEpoch===pending.auth)textPreview('export-preview','exportConversation',pending.text,t('exportFailed')+' '+t('exportPreviewHelp'));
    }
  }
  window.addEventListener('ex-agent-export-result',event=>{if(exportMode()==='downloads')finishExport(event.detail);});
  function exportConversation() {
    if(pendingExport){notify(t('exportSaving'));return;}
    const mode=exportMode();
    const title=sessionTitle(entry(),state.selectedId??'EX Agent');
    const lines=['# '+title,'',t('conversationScope'),'',...(state.historyLimited?[t('eventsLimited',{count:state.events.length}),'']:[])];
    for(const card of state.cards){
      if(card.kind==='user'||card.kind==='assistant')lines.push('## '+t(card.kind==='user'?'you':'assistant'),'',card.text,'');
      else if(card.kind==='tool')lines.push('### '+t('tool')+': '+card.name,'',formatJson(card.output??card.arguments??card.status),'');
    }
    const text=lines.join('\n');
    if(mode==='preview'){textPreview('export-preview','exportConversation',text,t('exportUnavailable')+' '+t('exportPreviewHelp'));return;}
    const blob=new Blob([text],{type:'text/markdown;charset=utf-8'});const url=URL.createObjectURL(blob);
    const link=document.createElement('a');link.href=url;link.download='ex-agent-conversation-'+(state.selectedId??'export')+'.md';
    if(mode==='downloads'){
      pendingExport={url,text,modalVersion:state.modalVersion,auth:state.authEpoch,timer:setTimeout(()=>finishExport({url,status:'failed'}),60000)};
      const control=$('[data-testid="export-conversation"]');if(control)control.disabled=true;
      toastNode.dataset.exportState='saving';notify(t('exportSaving'));
    }
    link.click();
    if(mode==='browser'){setTimeout(()=>URL.revokeObjectURL(url),60000);notify(t('downloadStarted'));}
  }
  async function logout() {
    const auth=state.authEpoch;const button=modal.querySelector('[data-action="logout"]');if(button)button.disabled=true;
    try{await request('/api/logout',{method:'POST',body:{}});if(auth!==state.authEpoch)return;saveDraft();state.authEpoch++;state.selectionEpoch++;state.authenticated=false;state.csrf=null;state.catalog=null;state.entries=[];state.events=[];state.view=null;state.busy=false;state.syncing=false;state.homeCreate=null;state.createError=null;closeModal(false);renderLogin();}
    catch(error){notify(failureText(error));if(button?.isConnected)button.disabled=false;}
  }
  async function refresh() {
    if(!state.authenticated||state.connection==='reconnecting')return;
    const auth=state.authEpoch;state.connection='reconnecting';renderHeader();renderComposer();
    try{
      acceptBootstrap(await request('/api/bootstrap',{auth:false}));
      if(!state.authenticated){requireAuthentication();return;}
      if(!state.catalog){await enterWorkspace();return;}
      await reloadSessions();await syncSession(true,true);
      if(auth===state.authEpoch&&!state.selectedId)state.connection='connected';
    }catch(error){if(auth===state.authEpoch&&error.code!=='stale_context'){state.connection='disconnected';notify(failureText(error));}}
    finally{if(auth===state.authEpoch){renderHeader();renderComposer();}}
  }
  document.addEventListener('click',event=>{
    const link=event.target.closest('a[href]');
    if(link?.classList.contains('skip-link')&&state.authenticated){
      event.preventDefault();setNavigationOpen(false,false);
      if(isDetailView(state.tab)&&$('#workspace')?.matches('.mobile-detail,.compact-detail'))showConversation();
      $('#conversation')?.focus({preventScroll:true});return;
    }
    if(link&&nativeCapabilities()?.externalLinks==='preview'){
      let url;try{url=new URL(link.href);}catch{return;}
      if(['http:','https:'].includes(url.protocol)&&url.origin!==location.origin){
        event.preventDefault();textPreview('external-link','externalLink',url.href,t('externalLinkHelp'));return;
      }
    }
    const target=event.target.closest('[data-action]');if(!target||target.disabled)return;
    const action=target.dataset.action;
    const handlers={
      'new-session':()=>createOptions(null,{inheritCurrent:target.id==='model-control'}),'create-session':createSession,'select-session':()=>selectSession(target.dataset.session),
      'new-draft':()=>newDraft(),'new-environment-draft':()=>newDraft(target.dataset.groupKey),
      'toggle-environment-group':()=>toggleEnvironmentGroup(target.dataset.groupKey),'environment-menu':environmentMenu,
      'collapse-groups':()=>setGroupsExpanded(false),'expand-groups':()=>setGroupsExpanded(true),
      'composer-picker':()=>showComposerPicker(target.dataset.kind),'choose-composer-option':()=>chooseComposerOption(target.dataset.value),
      'composer-actions':composerActions,'quick-command':()=>runQuickCommand(target.dataset.command),
      'find-conversation':openFind,'find-prev':()=>moveFind(-1),'find-next':()=>moveFind(1),'close-find':closeFind,
      'pin-session':()=>togglePin(target.dataset.session),'session-status':()=>openSessionStatus(target.dataset.session),
      'capability-center':showCapabilityCenter,'refresh-capabilities':refreshCapabilities,'capability-tab':()=>{const context=state.modalContext;if(ownsCapabilities(context)&&['tools','skills','mcp','permissions'].includes(target.dataset.tab)){context.tab=target.dataset.tab;renderCapabilityCenter();}},
      'task-board':taskBoard,'refresh-task-board':()=>refreshTaskBoard(false),'more-task-board':()=>refreshTaskBoard(true),'open-board-session':()=>openBoardSession(target.dataset.session),
      'filter':()=>{state.filter=target.dataset.filter;renderSessions();},'load-more':()=>reloadSessions(true).catch(e=>notify(failureText(e))),
      'settings':settings,'settings-section':()=>renderSettingsSection(target.dataset.section),'reset-reading':resetReadingPreferences,'show-shortcuts':showShortcuts,'command':commandPalette,'close-modal':()=>closeModal(),
      'open-navigation':()=>setNavigationOpen(true),
      'close-navigation':()=>setNavigationOpen(false),
      'toggle-navigation':()=>{saveDraft();state.navigationCollapsed=!state.navigationCollapsed;state.focusRestore=null;saveLayout();renderLayout();},
      'focus-conversation':focusConversation,
      'toggle-inspector':()=>{if(!state.selectedId)return;state.focusRestore=null;if(!$('#inspector').hidden)showConversation();else showRunPanel(state.inspectorTab||'details');},
      'open-run-activity':()=>showRunPanel('activity'),'run-usage':showRunUsage,
      'activity-filter':()=>{if(['all','tools','model','control'].includes(target.dataset.filter)){state.activityFilter=target.dataset.filter;renderInspector();}},
      'inspector-tab':()=>showRunPanel(target.dataset.tab),
      'mobile-tab':()=>{const tab=target.dataset.tab;if(tab==='sessions'){setNavigationOpen(true);return;}if(tab==='conversation')showConversation();else showRunPanel(tab);},
      'suggestion':()=>applySuggestion(target.dataset.kind),
      'review':reviewAction,'approve':()=>executeAction('approve'),'deny':()=>executeAction('deny'),
      'stop':()=>confirmControl('cancel'),'resume':()=>confirmControl('resume'),'execute-control':()=>executeAction(state.modalContext?.action),
      'check-receipt':checkReceipt,'refresh':refresh,'reload-history':()=>{saveReadingPosition();state.pendingReading=state.readingPositions.get(state.selectedId)??null;state.historyHasMore=true;state.selectionEpoch++;state.syncing=false;state.eventError=false;state.events=[];state.cursor=0;state.historyLimited=false;syncSession(true);},
      'copy-code':()=>clipboard(target.closest('.code-block').querySelector('pre code').textContent),
      'copy-message':()=>{const card=cardByKey(target.dataset.cardKey);if(card&&typeof card.text==='string')clipboard(card.text);},
      'reuse-message':()=>{const card=cardByKey(target.dataset.cardKey);if(card?.kind==='user')addPromptToDraft(card.text);},
      'copy-tool-part':()=>{const text=toolPartText(cardByKey(target.dataset.cardKey),target.dataset.part);if(text!==undefined)clipboard(text);},
      'open-tool-part':()=>openToolPart(target.dataset.cardKey,target.dataset.part,target),
      'copy-result':()=>{const answer=currentProjection().report?.final_answer;if(typeof answer==='string'&&answer)clipboard(answer);},
      'open-change':()=>{
        const projection=currentProjection(),change=projectChanges(projection.tools).find(item=>item.id===target.dataset.changeId);
        if(!change)return;
        textPreview('diff-output','diffOpenFull',change.text,t('diffFullScope')+(change.truncated?' '+t('diffTruncated'):''));
        $('#text-preview').value=change.text;
        modal.classList.add('tool-output-modal');
        state.modalContext.returnChange={id:state.selectedId,auth:state.authEpoch,runId:projection.runId,key:change.id};
      },
      'copy-change':()=>{const change=projectChanges(currentProjection().tools).find(item=>item.id===target.dataset.changeId);if(change)clipboard(change.text);},
      'collapse-diffs':()=>{for(const record of document.querySelectorAll('#inspector-content .change-record'))record.open=false;},
      'expand-diffs':()=>{for(const record of document.querySelectorAll('#inspector-content .change-record'))record.open=true;},
      'copy-preview':()=>{const node=$('#text-preview');if(node)clipboard(state.modalContext?.previewText??node.value);},
      'select-preview':()=>{const node=$('#text-preview');if(node){node.focus();node.select();}},
      'jump-latest':jumpLatest,
      'set-theme':()=>updatePreference('theme',target.dataset.theme),'set-language':()=>updatePreference('language',target.dataset.language),
      'toggle-theme':()=>updatePreference('theme',document.documentElement.dataset.theme==='dark'?'light':'dark'),
      'toggle-language':()=>updatePreference('language',language==='zh'?'en':'zh'),
      'confirm-logout':()=>showModal('logout',t('logoutTitle'),`<p class="small muted readable">${label('logoutBody')}</p>`,{footer:button('close-modal','cancel')+button('logout','logout',{className:'danger'})}),
      'logout':logout,'session-options':sessionOptions,'rename':()=>updateMetadata(false),'archive':()=>updateMetadata(true),'export':exportConversation
    };
    try{const result=handlers[action]?.();if(result?.catch)result.catch(error=>{if(error.code!=='stale_context')notify(failureText(error));});}catch(error){notify(failureText(error));}
  });
  document.addEventListener('change',event=>{
    if(state.inspectorTab!=='changes'||!event.target.closest('#inspector-content'))return;
    const review=state.changeReview,scope=JSON.stringify([state.authEpoch,state.selectedId,currentProjection().runId]);
    if(review.scope!==scope)return;
    if(event.target.id==='change-kind-filter')review.kind=event.target.value;
    else if(event.target.id==='change-file-filter')review.file=event.target.value;
    else return;
    renderInspector();
  });
  document.addEventListener('keydown',event=>{
    if(event.isComposing||event.keyCode===229||event.repeat||event.defaultPrevented)return;
    const modifier=(event.metaKey||event.ctrlKey)&&!event.altKey&&!event.shiftKey;
    if(modifier&&event.key.toLowerCase()==='k'&&state.authenticated){event.preventDefault();if(modal.open&&modal.dataset.kind==='command')closeModal();else commandPalette();return;}
    if(modifier&&event.key===','&&state.authenticated){event.preventDefault();if(modal.open&&modal.dataset.kind==='settings')closeModal();else settings();return;}
    if(modifier&&event.key==='/'&&state.authenticated){event.preventDefault();if(modal.open&&modal.dataset.kind==='shortcuts')closeModal();else showShortcuts();return;}
    if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='f'&&!event.altKey&&state.authenticated&&state.selectedId&&!modal.open){event.preventDefault();openFind();}
    if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='g'&&state.find.open&&!modal.open){event.preventDefault();moveFind(event.shiftKey?-1:1);}
    if(event.key==='Escape'&&!modal.open){if($('.shell')?.classList.contains('navigation-open'))setNavigationOpen(false);else if(state.find.open)closeFind();}
  });
  modal.addEventListener('cancel',event=>{event.preventDefault();closeModal();});
  modal.addEventListener('click',event=>{if(event.target===modal){const box=modal.getBoundingClientRect();if(event.clientX<box.left||event.clientX>box.right||event.clientY<box.top||event.clientY>box.bottom)closeModal();}});
  function onHistory(){
    const route=parseRoute(location.hash);
    closeModal(false);
    setNavigationOpen(false,false);
    if(route.session&&route.session!==state.selectedId){selectSession(route.session,false).then(()=>{const latest=parseRoute(location.hash);if(latest.session===state.selectedId)applyRoutePane(latest.view);});}
    else if(!route.session&&state.selectedId){saveDraft();saveReadingPosition();resetReader(null);state.selectionEpoch++;state.syncEpoch++;state.selectedId=null;state.view=null;state.events=[];state.cursor=0;state.cards=[];state.eventError=false;state.historyLimited=false;state.loadError=null;state.createError=null;state.syncing=false;state.tab=route.view;if($('#prompt'))$('#prompt').value=currentDraft();renderHeader();renderComposer();renderConversation(true);renderSessions();renderLayout();renderInspector();resizeComposer();}
    else applyRoutePane(route.view);
  }
  window.addEventListener('hashchange',onHistory);window.addEventListener('popstate',onHistory);
  window.addEventListener('resize',()=>{renderLayout();renderInspector();resizeComposer();adaptVisualViewport();$('#settings-tabs')?.setAttribute('aria-orientation',isMobile()?'horizontal':'vertical');});
  function adaptVisualViewport(){
    const active=document.activeElement,editing=active?.matches('textarea,input:not([type=button]):not([type=checkbox]):not([type=radio]):not([type=submit]),[contenteditable=true]');
    const height=isMobile()?keyboardViewport(window.innerHeight,window.visualViewport,editing):null;
    document.documentElement.classList.toggle('keyboard-viewport',height!==null);
    if(height!==null)document.documentElement.style.setProperty('--usable-height',height+'px');
    else document.documentElement.style.removeProperty('--usable-height');
    positionContextPopover();
  }
  window.visualViewport?.addEventListener('resize',adaptVisualViewport);
  window.visualViewport?.addEventListener('scroll',adaptVisualViewport);
  document.addEventListener('focusin',adaptVisualViewport);
  document.addEventListener('focusout',()=>requestAnimationFrame(adaptVisualViewport));
  document.addEventListener('visibilitychange',()=>{if(!document.hidden&&state.authenticated)refresh();});
  window.addEventListener('online',()=>{if(state.authenticated)refresh();});
  window.addEventListener('beforeunload',saveDraft);
  async function poll(){
    if(state.authenticated&&!document.hidden){
      await syncSession();
      if(Date.now()-state.lastListRefresh>10000)try{await reloadSessions();}catch(error){if(error.code!=='stale_context'){state.connection='disconnected';renderHeader();renderComposer();}}
    }
    setTimeout(poll,state.view?.state==='running'?800:2000);
  }
  bootstrap();setTimeout(poll,2000);
}
exAgentApp();
