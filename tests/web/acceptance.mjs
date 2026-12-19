import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import { createServer } from 'node:http';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { createHash, randomBytes } from 'node:crypto';
import { chromium } from 'playwright';

async function main() {
  const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../..');
  const output=path.join(root,'target/web-acceptance');
  const screenshotsDir=path.join(output,'screenshots');
  await fs.mkdir(screenshotsDir,{recursive:true});
  const git=(...args)=>execFileSync('git',['-c','safe.directory='+root,...args],{cwd:root,encoding:'utf8'}).trim();
  const required=['login-and-host-boundaries','create-run-and-transcript','two-device-session-sync','metadata-and-archive','exact-action-approval','lost-response-receipt','mobile-and-keyboard-layout','pagination-and-stale-modal'];
  const report={schema:'ex-agent-web-acceptance/v1',commit:git('rev-parse','HEAD'),dirty:Boolean(git('status','--porcelain','--untracked-files=normal')),result:'running',real_service:true,live_provider:'not_run',model_fixture:'Built-in mock and local Chat Completions fixture; no provider credentials',browser_sandbox:true,cases:required.map(name=>({name,result:'not_run'})),screenshots:[]};
  const token=randomBytes(32).toString('hex');
  const cleanError=error=>String(error?.stack??error).split(token).join('[test credential]').slice(0,6000);
  const writeReport=()=>fs.writeFile(path.join(output,'report.json'),JSON.stringify(report,null,2)+'\n');
  await writeReport();
  const temp=await fs.mkdtemp(path.join(os.tmpdir(),'ex-agent-web-'));await fs.chmod(temp,0o700);
  const privateDir=path.join(temp,'private'),workspace=path.join(temp,'workspace');
  await fs.mkdir(privateDir,{mode:0o700});await fs.mkdir(workspace,{mode:0o700});
  const approvedContent='EX Agent browser approved this exact file.\nUnicode: 中文内容。\n';
  const deniedContent='This content must never be written.\n';
  let browser,service,fixture;let serviceLog='';const pageErrors=[];
  let desktop,other,mobile,mobileContext,mainSession,codingSession;
  async function poll(read,predicate,message,timeout=45000) {
    const deadline=Date.now()+timeout;let last;
    while(Date.now()<deadline){last=await read();if(predicate(last))return last;await new Promise(resolve=>setTimeout(resolve,100));}
    throw new Error(message+'; last='+JSON.stringify(last).slice(0,1000));
  }
  async function run(name,body) {
    const item=report.cases.find(c=>c.name===name);item.result='running';await writeReport();
    console.log('CASE '+name);
    const started=Date.now();
    try{await body();item.result='passed';item.elapsed_ms=Date.now()-started;await writeReport();console.log('PASS '+name);}
    catch(error){item.result='failed';item.error=cleanError(error);item.elapsed_ms=Date.now()-started;throw error;}
  }
  function sse(text,tool=null) {
    const delta=tool?{role:'assistant',tool_calls:[{index:0,id:'call-'+tool.path,type:'function',function:{name:'file_write',arguments:JSON.stringify(tool)}}]}:{role:'assistant',content:text};
    const id='fixture-'+randomBytes(6).toString('hex');
    return [
      {id,object:'chat.completion.chunk',choices:[{index:0,delta,finish_reason:null}]},
      {id,object:'chat.completion.chunk',choices:[{index:0,delta:{},finish_reason:tool?'tool_calls':'stop'}]},
      {id,object:'chat.completion.chunk',choices:[],usage:{prompt_tokens:20,completion_tokens:10,total_tokens:30}}
    ].map(value=>'data: '+JSON.stringify(value)+'\n\n').join('')+'data: [DONE]\n\n';
  }
  async function unusedPort(){
    const server=createServer();server.listen(0,'127.0.0.1');await once(server,'listening');const port=server.address().port;await new Promise(resolve=>server.close(resolve));return port;
  }
  let base;
  async function bootstrapOf(context){const response=await context.request.get(base+'/api/bootstrap');assert.equal(response.status(),200);return response.json();}
  async function api(context,pathName,{method='GET',body}={}) {
    const headers={Origin:base};
    if(method==='POST'){const auth=await bootstrapOf(context);assert.equal(auth.authenticated,true);headers['X-EX-Agent-CSRF']=auth.csrf_token;}
    const response=method==='POST'?await context.request.post(base+pathName,{data:body,headers}):await context.request.get(base+pathName,{headers});
    let value;try{value=await response.json();}catch{value=null;}
    return {status:response.status(),value};
  }
  async function login(page,{invalid=false}={}) {
    await page.goto(base,{waitUntil:'domcontentloaded'});
    await page.getByTestId('access-token').waitFor({state:'visible'});
    if(invalid){
      await page.getByTestId('access-token').fill('invalid-access-token-with-more-than-thirty-two-characters');
      await page.getByTestId('connect-workspace').click();
      await page.locator('#login-error').waitFor({state:'visible'});
      assert.equal(await page.getByTestId('new-session').count(),0);
    }
    await page.getByTestId('access-token').fill(token);
    await page.getByTestId('connect-workspace').click();
    await page.getByTestId('new-session').waitFor({state:'visible'});
    await page.waitForFunction(()=>!document.querySelector('[data-testid="new-session"]').disabled);
    assert.equal(await page.getByTestId('access-token').count(),0);
  }
  async function createConversation(page,connection='mock',profile='basic') {
    const previous=new URLSearchParams(new URL(page.url()).hash.slice(1)).get('session');
    await page.getByTestId('new-session').click();
    await page.getByTestId('session-model').selectOption(connection);
    await page.getByTestId('session-profile').selectOption(profile);
    await page.getByTestId('session-environment').selectOption(profile==='basic'?'none':'workspace:0');
    await page.getByTestId('create-session').click();
    await page.waitForFunction(previous=>{
      const id=new URLSearchParams(location.hash.slice(1)).get('session');
      return id&&id!==previous&&!document.querySelector('#modal').open;
    },previous);
    const id=new URLSearchParams(new URL(page.url()).hash.slice(1)).get('session');
    await poll(()=>api(page.context(),'/api/v1/sessions/'+id),x=>x.status===200&&x.value.state==='idle','New session is not ready');
    return id;
  }
  async function selectConversation(page,id) {
    if((await page.viewportSize()).width<=760&&!(await page.locator('.shell').evaluate(node=>node.classList.contains('navigation-open'))))await page.getByTestId('open-navigation').click();
    const item=page.locator('[data-testid="session-item"][data-session="'+id+'"]');
    await item.waitFor({state:'visible'});await item.click();
    await page.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,id);
    await poll(()=>page.getByTestId('prompt').isEnabled(),Boolean,'Composer did not become available');
  }
  async function prompt(page,id,text,terminal='completed') {
    await page.getByTestId('prompt').fill(text);
    await page.getByTestId('send-task').click();
    const state=await poll(()=>api(page.context(),'/api/v1/sessions/'+id),x=>x.status===200&&x.value.state===terminal,'Task did not reach '+terminal);
    await page.waitForFunction(text=>document.querySelector('[data-testid="transcript"]').textContent.includes(text),text);
    return state.value;
  }
  async function screenshot(page,file,language,theme) {
    await page.evaluate(()=>document.fonts.ready);
    await page.locator('#toast').waitFor({state:'hidden'});
    await page.evaluate(async()=>{const finite=document.getAnimations().filter(animation=>Number.isFinite(animation.effect?.getComputedTiming().endTime));await Promise.all(finite.map(animation=>animation.finished.catch(()=>{})));});
    const filepath=path.join(screenshotsDir,file);
    await page.screenshot({path:filepath,fullPage:false,animations:'disabled'});
    const bytes=await fs.readFile(filepath);
    assert.equal(bytes.subarray(1,4).toString(),'PNG');
    report.screenshots.push({path:'screenshots/'+file,file,sha256:createHash('sha256').update(bytes).digest('hex'),bytes:bytes.length,width:bytes.readUInt32BE(16),height:bytes.readUInt32BE(20),language,theme,original:true});
  }
  async function preferences(page,language,theme) {
    await page.getByTestId('settings').click();
    await page.locator('[data-action="set-language"][data-language="'+language+'"]').click();
    await page.locator('[data-action="set-theme"][data-theme="'+theme+'"]').click();
    await page.locator('#modal .modal-header [data-action="close-modal"]').click();
    await page.waitForFunction(([language,theme])=>document.documentElement.lang===(language==='zh'?'zh-CN':'en')&&document.documentElement.dataset.theme===theme,[language,theme]);
  }
  async function assertLayout(page,{composer=false}={}) {
    const geometry=await page.evaluate(composer=>{
      const within=node=>{const r=node.getBoundingClientRect();return {visible:r.width>0&&r.height>0,left:r.left,top:r.top,right:r.right,bottom:r.bottom};};
      return {width:innerWidth,height:innerHeight,scrollWidth:document.documentElement.scrollWidth,prompt:composer?within(document.querySelector('#prompt')):null,send:composer?within(document.querySelector('[data-testid="send-task"]')):null,nav:innerWidth<=760?within(document.querySelector('.mobile-navigation')):null};
    },composer);
    assert.ok(geometry.scrollWidth<=geometry.width+1,'Page overflows horizontally');
    if(composer)for(const [name,box] of [['prompt',geometry.prompt],['send',geometry.send]]){assert.equal(box.visible,true,name+' is hidden');assert.ok(box.left>=-1&&box.right<=geometry.width+1&&box.top>=0&&box.bottom<=geometry.height+1,name+' is outside viewport');if(geometry.nav)assert.ok(box.bottom<=geometry.nav.top+1,name+' is underneath phone navigation');}
  }
  try {
    fixture=createServer(async(req,res)=>{
      if(req.method!=='POST'||req.url!=='/v1/chat/completions'){res.writeHead(404);res.end();return;}
      let data='';for await(const chunk of req){data+=chunk;if(Buffer.byteLength(data)>1048576){res.writeHead(413);res.end();return;}}
      const body=JSON.parse(data);const messages=body.messages;
      assert.ok(Array.isArray(messages));
      let lastUser=-1;for(let i=0;i<messages.length;i++)if(messages[i].role==='user')lastUser=i;
      const text=String(messages[lastUser]?.content??'');
      const finished=messages.slice(lastUser+1).some(message=>message.role==='tool');
      const denial=text.includes('DENY_FIXTURE');
      const content=finished?sse(denial?'The write was denied.':'Created the exact approved file.'):sse('',{path:denial?'denied.txt':'approved.txt',content:denial?deniedContent:approvedContent});
      res.writeHead(200,{'Content-Type':'text/event-stream','Content-Length':Buffer.byteLength(content),'Connection':'close'});res.end(content);
    });
    fixture.listen(0,'127.0.0.1');await once(fixture,'listening');const fixturePort=fixture.address().port;
    const port=await unusedPort();base='http://127.0.0.1:'+port;
    const modelConfig=`default_connection = "mock"\n[connections.mock]\nprovider = "mock"\nmodel = "deterministic"\n[connections.fixture]\nprovider = "chat_completions"\nmodel = "browser-fixture"\nunauthenticated = true\n[connections.fixture.http]\nbase_url = "http://127.0.0.1:${fixturePort}/v1/"\nallow_insecure_localhost = true\n`;
    await fs.writeFile(path.join(privateDir,'models.toml'),modelConfig,{mode:0o600});
    const quoted=value=>JSON.stringify(value.replaceAll('\\','/'));
    const serviceConfig=`listen = "127.0.0.1:${port}"\nbearer_token_env = "EX_AGENT_TEST_SERVICE_TOKEN"\n[engine]\nstate_dir = ${quoted(path.join(privateDir,'state'))}\nengine_config = ${quoted(path.join(privateDir,'models.toml'))}\nallowed_profiles = ["basic","coding"]\nallowed_connections = ["mock","fixture"]\nallowed_workspaces = [${quoted(await fs.realpath(workspace))}]\nmax_loaded_sessions = 256\n[browser]\norigin = "${base}"\nassets = ${quoted(path.join(root,'apps/web'))}\n`;
    const configPath=path.join(privateDir,'service.toml');await fs.writeFile(configPath,serviceConfig,{mode:0o600});
    const binary=process.env.EX_AGENT_SERVICE_BINARY??path.join(root,'target/debug',process.platform==='win32'?'ex-agent-service.exe':'ex-agent-service');
    service=spawn(binary,['--config',configPath],{cwd:root,env:{...process.env,EX_AGENT_TEST_SERVICE_TOKEN:token},stdio:['ignore','pipe','pipe']});
    service.stdout.on('data',chunk=>{serviceLog=(serviceLog+chunk.toString()).slice(-12000);});
    service.stderr.on('data',chunk=>{serviceLog=(serviceLog+chunk.toString()).slice(-12000);});
    await poll(async()=>{
      if(service.exitCode!==null)throw new Error('Service exited during startup: '+serviceLog);
      try{const response=await fetch(base+'/api/bootstrap');if(response.status!==200)return false;const bootstrap=await response.json();assert.equal(bootstrap.product,'EX Agent');assert.equal(bootstrap.api_version,1);assert.equal(typeof bootstrap.version,'string');report.version=bootstrap.version;return true;}catch{return false;}
    },Boolean,'Service did not start');
    browser=await chromium.launch({headless:true,chromiumSandbox:true});
    const context=await browser.newContext({viewport:{width:1440,height:1000},locale:'en-US'});
    context.on('page',page=>page.on('pageerror',error=>pageErrors.push(cleanError(error))));
    desktop=await context.newPage();
    const otherContext=await browser.newContext({viewport:{width:1280,height:900},locale:'en-US'});
    otherContext.on('page',page=>page.on('pageerror',error=>pageErrors.push(cleanError(error))));
    other=await otherContext.newPage();
    await run('login-and-host-boundaries',async()=>{
      const unauth=await context.request.get(base+'/api/v1/catalog');assert.equal(unauth.status(),401);
      await login(desktop,{invalid:true});
      const cookies=await context.cookies(base+'/api/bootstrap');assert.ok(cookies.some(cookie=>cookie.httpOnly&&cookie.sameSite==='Strict'),'No strict HttpOnly browser session');
      const leaked=await desktop.evaluate(token=>Object.values(localStorage).some(v=>v.includes(token))||Object.values(sessionStorage).some(v=>v.includes(token))||document.cookie.includes(token),token);assert.equal(leaked,false);
      const auth=await bootstrapOf(context);assert.equal(auth.authenticated,true);assert.equal(typeof auth.csrf_token,'string');
      const denied=await context.request.post(base+'/api/v1/sessions',{headers:{Origin:base},data:{id:'missing-csrf',workspace:null,profile:'basic',connection:'mock',worker:null}});assert.equal(denied.status(),403);
      const foreign=await context.request.post(base+'/api/v1/sessions',{headers:{Origin:'https://foreign.example.invalid','X-EX-Agent-CSRF':auth.csrf_token},data:{id:'foreign-origin',workspace:null,profile:'basic',connection:'mock',worker:null}});assert.equal(foreign.status(),403);
      assert.equal((await context.request.get(base+'/.git/config')).status(),404);
      const html=await context.request.get(base);const csp=html.headers()['content-security-policy'];assert.ok(csp?.includes("default-src 'none'")||csp?.includes("default-src 'self'"));
      await screenshot(desktop,'ex-agent-desktop-welcome-en-light.png','en','light');
    });
    await run('create-run-and-transcript',async()=>{
      mainSession=await createConversation(desktop);
      await prompt(desktop,mainSession,'/chain');
      await desktop.waitForFunction(()=>document.querySelector('.message.assistant')?.textContent.includes('600'));
      assert.ok((await desktop.getByTestId('transcript').innerText()).includes('/chain'));
      assert.ok(await desktop.locator('.tool-card').count()>=2);
      const transcriptOrder=await desktop.getByTestId('transcript').evaluate(node=>[...node.children].filter(item=>item.matches('.message.assistant,.tool-card')).map(item=>item.matches('.tool-card')?'tool':'assistant'));
      assert.deepEqual(transcriptOrder,['tool','tool','assistant'],'The final model response must follow the tools that produced it');
      await desktop.getByTestId('session-options').click();
      const downloading=desktop.waitForEvent('download');
      await desktop.getByTestId('export-conversation').click();
      const download=await downloading;
      assert.match(download.suggestedFilename(),/^ex-agent-conversation-.*\.md$/);
      const exported=await fs.readFile(await download.path(),'utf8');
      assert.ok(exported.startsWith('# ')&&exported.includes('/chain')&&exported.includes('600'),'Browser download did not contain the rendered conversation');
      await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
      await assertLayout(desktop,{composer:true});
      await screenshot(desktop,'ex-agent-desktop-conversation-en-light.png','en','light');
    });
    await run('two-device-session-sync',async()=>{
      await login(other);await selectConversation(other,mainSession);
      await other.waitForFunction(()=>document.querySelector('.message.assistant')?.textContent.includes('600'));
      await other.getByTestId('prompt').fill('Draft on the second device');
      await prompt(desktop,mainSession,'/recover');
      await other.waitForFunction(()=>document.querySelector('[data-testid="transcript"]').textContent.includes('/recover'));
      assert.equal(await other.getByTestId('prompt').inputValue(),'Draft on the second device');
      const result=await api(other.context(),'/api/v1/sessions/'+mainSession+'/events?after=0&limit=500');
      assert.equal(result.status,200);
      assert.equal(result.value.events.filter(e=>e.event.kind==='user_message'&&e.event.text==='/chain').length,1);
      assert.equal(result.value.events.filter(e=>e.event.kind==='user_message'&&e.event.text==='/recover').length,1);
    });
    await run('metadata-and-archive',async()=>{
      await desktop.getByTestId('session-options').click();await desktop.getByTestId('conversation-name').fill('Review workspace · 核对任务');await desktop.getByTestId('rename-session').click();
      await desktop.waitForFunction(()=>document.querySelector('#session-name').textContent==='Review workspace · 核对任务');
      await other.locator('#connection-badge').click();
      await other.waitForFunction(()=>document.querySelector('#session-name').textContent==='Review workspace · 核对任务');
      const old=await api(context,'/api/v1/sessions/'+mainSession+'/metadata');
      const conflict=await api(other.context(),'/api/v1/sessions/'+mainSession+'/metadata',{method:'POST',body:{title:'stale edit',archived:false,expected_revision:old.value.revision-1}});assert.equal(conflict.status,409);
      await desktop.getByTestId('session-options').click();await desktop.getByTestId('archive-session').click();
      await desktop.locator('[data-testid="session-item"][data-session="'+mainSession+'"]').waitFor({state:'hidden'});
      await desktop.locator('[data-action="filter"][data-filter="archived"]').click();
      await desktop.locator('[data-testid="session-item"][data-session="'+mainSession+'"]').waitFor({state:'visible'});
      assert.equal((await api(context,'/api/v1/sessions/'+mainSession)).value.state,'completed');
      await desktop.getByTestId('session-options').click();await desktop.getByTestId('archive-session').click();
      await desktop.locator('[data-action="filter"][data-filter="all"]').click();
      await desktop.locator('[data-testid="session-item"][data-session="'+mainSession+'"]').waitFor({state:'visible'});
    });
    await run('exact-action-approval',async()=>{
      codingSession=await createConversation(desktop,'fixture','coding');
      const pending=await prompt(desktop,codingSession,'Write the approved browser fixture file.', 'waiting_approval');
      assert.equal(pending.pending.tool_name,'file_write');
      assert.equal(existsSync(path.join(workspace,'approved.txt')),false);
      const wrong=await api(context,'/api/v1/sessions/'+codingSession+'/approve',{method:'POST',body:{request_id:pending.request_id,fingerprint:'0'.repeat(64)}});assert.equal(wrong.status,409);
      assert.equal(existsSync(path.join(workspace,'approved.txt')),false);
      await desktop.getByTestId('review-action').click();
      assert.ok((await desktop.getByTestId('approval-arguments').innerText()).includes(approvedContent.replaceAll('\n','\\n')));
      await screenshot(desktop,'ex-agent-desktop-approval-en-light.png','en','light');
      mobileContext=await browser.newContext({viewport:{width:390,height:844},deviceScaleFactor:1,isMobile:true,hasTouch:true,locale:'zh-CN'});
      mobileContext.on('page',page=>page.on('pageerror',error=>pageErrors.push(cleanError(error))));
      mobile=await mobileContext.newPage();await login(mobile);
      await mobile.getByTestId('open-navigation').click();
      await mobile.locator('[data-testid="session-item"][data-session="'+codingSession+'"]').click();
      await mobile.getByTestId('review-action').click();
      assert.ok((await mobile.getByTestId('approval-arguments').innerText()).includes(approvedContent.replaceAll('\n','\\n')));
      await screenshot(mobile,'ex-agent-mobile-approval-zh-light.png','zh','light');
      await mobile.locator('#modal .modal-header [data-action="close-modal"]').click();
      await desktop.getByTestId('approve-action').click();
      await poll(()=>api(context,'/api/v1/sessions/'+codingSession),x=>x.status===200&&x.value.state==='completed','Approved file task did not complete');
      assert.deepEqual(await fs.readFile(path.join(workspace,'approved.txt')),Buffer.from(approvedContent));
      await desktop.waitForFunction(()=>document.querySelector('[data-testid="transcript"]').textContent.includes('Created the exact approved file.'));
      const denySession=await createConversation(desktop,'fixture','coding');
      await prompt(desktop,denySession,'DENY_FIXTURE: request a file that will be declined.','waiting_approval');
      assert.equal(existsSync(path.join(workspace,'denied.txt')),false);
      await desktop.getByTestId('review-action').click();await desktop.getByTestId('deny-action').click();
      await poll(()=>api(context,'/api/v1/sessions/'+denySession),x=>x.status===200&&['cancelled','failed'].includes(x.value.state)&&x.value.cleanup_confirmed,'Denied action did not settle');
      assert.equal(existsSync(path.join(workspace,'denied.txt')),false);
    });
    await run('lost-response-receipt',async()=>{
      for(const mode of ['dropped','malformed-403']){
        const id=await createConversation(desktop);
        let sends=0;let originalRequest;
        const pattern=base+'/api/v1/sessions/'+id+'/runs';
        await desktop.route(pattern,async route=>{
          sends++;originalRequest=route.request().postDataJSON();
          const response=await route.fetch();assert.equal(response.status(),200);
          if(mode==='dropped')await route.abort('failed');
          else await route.fulfill({status:403,contentType:'application/json',body:'{}'});
        });
        await desktop.getByTestId('prompt').fill('/chain');await desktop.getByTestId('send-task').click();
        await desktop.getByTestId('uncertain-submission').waitFor({state:'visible'});
        assert.equal(await desktop.getByTestId('prompt').isDisabled(),true);
        assert.equal(sends,1);
        await desktop.getByTestId('check-receipt').click();
        await desktop.getByTestId('uncertain-submission').waitFor({state:'hidden'});
        await desktop.waitForFunction(()=>document.querySelector('.message.assistant')?.textContent.includes('600'));
        assert.equal(sends,1);
        const events=(await api(context,'/api/v1/sessions/'+id+'/events?after=0&limit=500')).value.events;
        assert.equal(events.filter(e=>e.event.kind==='user_message').length,1);
        assert.equal((await api(context,'/api/v1/sessions/'+id+'/requests/'+originalRequest.request_id)).value.prompt,'/chain');
        await desktop.unroute(pattern);
      }
    });
    await run('mobile-and-keyboard-layout',async()=>{
      await selectConversation(desktop,mainSession);await desktop.getByTestId('prompt').fill('Keep this draft while navigating');
      await desktop.getByTestId('prompt').press('Control+k');
      await desktop.locator('#command-search').fill(codingSession);
      await desktop.locator('#command-search').press('ArrowDown');await desktop.locator('#command-search').press('Enter');
      await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,codingSession);
      await desktop.getByTestId('prompt').press('Control+k');await desktop.locator('#command-search').fill('Review workspace');await desktop.locator('#command-search').press('Enter');
      await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,mainSession);
      assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft while navigating');
      await preferences(desktop,'zh','dark');await screenshot(desktop,'ex-agent-desktop-conversation-zh-dark.png','zh','dark');
      await selectConversation(mobile,mainSession);
      await mobile.waitForFunction(()=>document.querySelector('[data-testid="transcript"]').textContent.includes('/recover'));
      await assertLayout(mobile,{composer:true});
      await screenshot(mobile,'ex-agent-mobile-conversation-zh-light.png','zh','light');
      await mobile.getByTestId('mobile-sessions').click();
      await screenshot(mobile,'ex-agent-mobile-conversations-zh-light.png','zh','light');
      await selectConversation(mobile,mainSession);
      await mobile.getByTestId('mobile-activity').click();await mobile.locator('.activity-item').first().waitFor({state:'visible'});
      await mobile.getByTestId('mobile-results').click();await mobile.locator('#inspector-content').waitFor({state:'visible'});
      await mobile.getByTestId('mobile-conversation').click();
      await preferences(mobile,'en','dark');await screenshot(mobile,'ex-agent-mobile-conversation-en-dark.png','en','dark');
      // Publish capabilities after the app has rendered, as Android may do.
      // This tests the UI contract; actual injection remains a native-job check.
      await mobile.evaluate(()=>Object.defineProperty(window,'__EX_AGENT_NATIVE_CAPABILITIES__',{value:Object.freeze({version:1,platform:'android',conversationExport:'preview',externalLinks:'preview'}),writable:false,configurable:false}));
      let nativeDownloads=0;mobile.on('download',()=>nativeDownloads++);
      await mobile.getByTestId('session-options').click();await mobile.getByTestId('export-conversation').click();
      const preview=mobile.getByTestId('text-preview');await preview.waitFor({state:'visible'});
      const markdownText=await preview.inputValue();
      assert.ok(markdownText.startsWith('# ')&&markdownText.includes('/chain')&&markdownText.includes('600'));
      assert.equal(await preview.getAttribute('readonly'),'');
      assert.ok((await mobile.locator('#modal').innerText()).includes('File downloads are unavailable'));
      await mobile.locator('[data-action="select-preview"]').click();
      assert.equal(await preview.evaluate(node=>node.selectionEnd-node.selectionStart),markdownText.length);
      await assertLayout(mobile);
      await mobile.locator('#modal .modal-header [data-action="close-modal"]').click();
      await mobile.getByTestId('settings').click();await mobile.locator('#modal a[href="https://github.com/xzcode/ex-agent"]').click();
      assert.equal(await mobile.getByTestId('text-preview').inputValue(),'https://github.com/xzcode/ex-agent');
      assert.equal(await mobile.locator('#modal').getAttribute('data-kind'),'external-link');
      assert.equal(mobileContext.pages().length,1,'Native link preview opened an external window');
      assert.equal(nativeDownloads,0,'Native preview attempted a file download');
      await mobile.locator('#modal .modal-header [data-action="close-modal"]').click();
      await mobile.setViewportSize({width:390,height:448});
      await mobile.getByTestId('prompt').fill('Short viewport draft');
      await assertLayout(mobile,{composer:true});
      await screenshot(mobile,'ex-agent-mobile-short-composer-en-dark.png','en','dark');
      assert.equal(await mobile.getByTestId('prompt').inputValue(),'Short viewport draft');
      await mobileContext.close();
    });
    await run('pagination-and-stale-modal',async()=>{
      await preferences(desktop,'en','light');await selectConversation(desktop,mainSession);
      let releaseResponse,forwardedResolve;
      const held=new Promise(resolve=>releaseResponse=resolve),forwarded=new Promise(resolve=>forwardedResolve=resolve);
      const pathName=base+'/api/v1/sessions/'+mainSession+'/metadata';
      await desktop.route(pathName,async route=>{
        if(route.request().method()!=='POST'){await route.continue();return;}
        const response=await route.fetch();assert.equal(response.status(),200);forwardedResolve();await held;await route.fulfill({response});
      });
      await desktop.getByTestId('session-options').click();await desktop.getByTestId('conversation-name').fill('Guarded metadata result');await desktop.getByTestId('rename-session').click();await forwarded;
      await desktop.keyboard.press('Escape');await desktop.getByTestId('settings').click();releaseResponse();
      await desktop.waitForFunction(()=>document.querySelector('#session-name').textContent==='Guarded metadata result');
      assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'settings');
      await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();await desktop.unroute(pathName);
      for(let i=0;i<52;i++){const result=await api(context,'/api/v1/sessions',{method:'POST',body:{id:'page-'+String(i).padStart(3,'0'),workspace:null,profile:'basic',connection:'mock',worker:null}});assert.equal(result.status,200);}
      const tail='zz-page-tail';
      assert.equal((await api(context,'/api/v1/sessions',{method:'POST',body:{id:tail,workspace:null,profile:'basic',connection:'mock',worker:null}})).status,200);
      await desktop.locator('#connection-badge').click();
      await desktop.locator('[data-action="load-more"]').waitFor({state:'visible'});
      while(await desktop.locator('[data-action="load-more"]').isVisible()) {await desktop.locator('[data-action="load-more"]').click();await poll(()=>desktop.locator('[data-action="load-more"]').count().then(async count=>count?await desktop.locator('[data-action="load-more"]').isDisabled():false),value=>value===false,'Session page did not finish');}
      await desktop.locator('[data-session="'+tail+'"]').waitFor({state:'visible'});
      const metadata=(await api(other.context(),'/api/v1/sessions/'+tail+'/metadata')).value;
      assert.equal((await api(other.context(),'/api/v1/sessions/'+tail+'/metadata',{method:'POST',body:{title:'Updated on the second device',archived:false,expected_revision:metadata.revision}})).status,200);
      await desktop.locator('#connection-badge').click();
      await desktop.locator('[data-session="'+tail+'"]').filter({hasText:'Updated on the second device'}).waitFor({state:'visible'});
      assert.equal(await desktop.locator('[data-action="load-more"]').count(),0);
      for(const id of ['constructor','toString','__proto__']){
        assert.equal((await api(context,'/api/v1/sessions',{method:'POST',body:{id,workspace:null,profile:'basic',connection:'mock',worker:null}})).status,200);
        await desktop.goto(base+'/#session='+id);
        await desktop.getByTestId('prompt').waitFor({state:'visible'});
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'Prototype-named session blocked composer');
        await desktop.getByTestId('prompt').fill('A safe draft for '+id);
        assert.equal(await desktop.getByTestId('uncertain-submission').count(),0);
      }
    });
    assert.deepEqual(pageErrors,[],'Browser reported uncaught JavaScript errors');
    report.result='passed';report.completed_at=new Date().toISOString();
    await writeReport();console.log('PASS all '+report.cases.length+' real-service browser cases; '+report.screenshots.length+' original screenshots');
  } catch(error) {
    report.result='failed';report.error=cleanError(error);report.service_diagnostic=serviceLog.split(token).join('[test credential]').slice(-4000);report.completed_at=new Date().toISOString();
    await writeReport();console.error(cleanError(error));process.exitCode=1;
  } finally {
    if(browser)await browser.close().catch(()=>{});
    if(service&&service.exitCode===null){
      service.kill('SIGINT');
      await Promise.race([once(service,'exit').catch(()=>{}),new Promise(resolve=>setTimeout(resolve,5000))]);
      if(service.exitCode===null)service.kill('SIGKILL');
    }
    if(fixture)await new Promise(resolve=>fixture.close(resolve));
    await fs.rm(temp,{recursive:true,force:true});
  }
}
await main();
