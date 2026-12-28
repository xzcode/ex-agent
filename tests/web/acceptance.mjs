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
  const required=['login-and-host-boundaries','draft-first-and-context','create-run-and-transcript','two-device-session-sync','metadata-and-archive','exact-action-approval','tool-capability-center','lost-response-receipt','pinned-session-navigation','environment-group-navigation','current-run-results','current-run-changes','conversation-reading-and-find','tool-output-and-prompt-reuse','composer-action-navigation','composer-preferences-and-draft-safety','settings-and-shortcut-discovery','reading-preferences-and-layout','parallel-task-center','model-context-usage','adaptive-navigation','mobile-and-keyboard-layout','pagination-and-stale-modal'];
  const report={schema:'ex-agent-web-acceptance/v1',commit:git('rev-parse','HEAD'),dirty:Boolean(git('status','--porcelain','--untracked-files=normal')),result:'running',real_service:true,live_provider:'not_run',model_fixture:'Built-in mock and local Chat Completions and Responses fixtures; synthetic local credential only',browser_sandbox:true,cases:required.map(name=>({name,result:'not_run'})),screenshots:[]};
  const token=randomBytes(32).toString('hex'),workerToken=randomBytes(32).toString('hex'),responsesToken=randomBytes(32).toString('hex');
  const responsesRequests=[];
  const redact=value=>[token,workerToken,responsesToken].reduce((text,credential)=>text.split(credential).join('[test credential]'),String(value));
  const cleanError=error=>redact(error?.stack??error).slice(0,6000);
  const writeReport=()=>fs.writeFile(path.join(output,'report.json'),JSON.stringify(report,null,2)+'\n');
  await writeReport();
  const temp=await fs.mkdtemp(path.join(os.tmpdir(),'ex-agent-web-'));await fs.chmod(temp,0o700);
  const privateDir=path.join(temp,'private'),workspace=path.join(temp,'workspace'),workerWorkspace=path.join(temp,'worker-workspace'),secondWorkspace=path.join(temp,'another-project','workspace');
  await fs.mkdir(privateDir,{mode:0o700});await fs.mkdir(workspace,{mode:0o700});await fs.mkdir(workerWorkspace,{mode:0o700});
  await fs.mkdir(secondWorkspace,{recursive:true,mode:0o700});
  const workspacePath=await fs.realpath(workspace),secondWorkspacePath=await fs.realpath(secondWorkspace);
  const approvedContent='EX Agent browser approved this exact file.\nUnicode: 中文内容。\n';
  const deniedContent='This content must never be written.\n';
  const diffPrompt='Preview updates to approved.txt without changing the file.';
  const proposedContent='EX Agent reviewed this proposed update.\nUnicode: 中文内容。\nPreview only; no filesystem write.\n';
  const staleApprovalContent='This write must await its own conversation review.\n';
  const readingFile='reading-资料.txt',followupFile='reading-followup.txt';
  const readingNeedle='READING_ANCHOR_TOKEN',foreignNeedle='OTHER_CONVERSATION_ONLY_TOKEN';
  const readingPrompt='Read '+readingFile+' and explain the '+readingNeedle+' notes.\nKeep the literal text <notes> & 中文 in the conversation.';
  const streamPrompt='Read '+followupFile+' and continue the review with incremental text.\nPreserve this complete follow-up prompt.';
  const readingContent=Array.from({length:180},(_,index)=>String(index+1).padStart(3,'0')+' '+readingNeedle+' · 中文 <notes> & "quotes" '+('read-only evidence '+index+' ').repeat(7)).join('\r\n')+'\r\nEND_OF_COMPLETE_TOOL_OUTPUT\r\n';
  const followupContent='This is a separate real file read after the first review.\n';
  const readingAnswer=Array.from({length:48},(_,index)=>'Review paragraph '+(index+1)+'. '+readingNeedle+' remains available for checking the earlier evidence. The real file read completed before this model reply; keep this paragraph visible while later events arrive.').join('\n\n')+'\n\n```js\nconst readingEvidence = "'+readingNeedle+'";\n```';
  const streamLead='STREAM_STARTED: the subsequent file read has completed.\n\n';
  const streamParts=['STREAM_DELTA_ONE: an additional paragraph arrived through the real model SSE connection.\n\n','STREAM_DELTA_TWO: another paragraph arrived while the reader was inspecting the previous tool output.\n\n'];
  const streamEnd='STREAM_FINISHED: the current response is complete.';
  let browser,service,worker,fixture;let serviceLog='',workerLog='';const pageErrors=[];
  let desktop,other,mobile,mobileContext,mainSession,codingSession;
  let readingSession,readingPeer,readingStream;
  const parallelPrompts=['M53_PARALLEL_TASK_A','M53_PARALLEL_TASK_B'];
  const parallelControls=new Map();
  function controlledParallelResponse(res,text){
    const id='parallel-'+randomBytes(6).toString('hex');
    const frame=(delta,finish_reason=null)=>'data: '+JSON.stringify({id,object:'chat.completion.chunk',choices:[{index:0,delta,finish_reason}]})+'\n\n';
    let closed=false,finished=false;
    const control={finish(){if(finished)return;finished=true;if(!closed)res.end(frame({content:' finished.'})+frame({},'stop')+'data: [DONE]\n\n');}};
    res.once('close',()=>{closed=true;});
    res.writeHead(200,{'Content-Type':'text/event-stream','Connection':'close'});
    res.write(frame({role:'assistant',content:'Running '+text}));
    parallelControls.set(text,control);
  }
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
  function sse(text,tool=null,toolName='file_write',textParts=1) {
    const id='fixture-'+randomBytes(6).toString('hex');
    const deltas=tool?[{role:'assistant',tool_calls:[{index:0,id:'call-'+id,type:'function',function:{name:toolName,arguments:JSON.stringify(tool)}}]}]:Array.from({length:textParts},(_,index)=>({...(index===0?{role:'assistant'}:{}),content:text.slice(Math.floor(text.length*index/textParts),Math.floor(text.length*(index+1)/textParts))}));
    return [
      ...deltas.map(delta=>({id,object:'chat.completion.chunk',choices:[{index:0,delta,finish_reason:null}]})),
      {id,object:'chat.completion.chunk',choices:[{index:0,delta:{},finish_reason:tool?'tool_calls':'stop'}]},
      {id,object:'chat.completion.chunk',choices:[],usage:{prompt_tokens:20,completion_tokens:10,total_tokens:30}}
    ].map(value=>'data: '+JSON.stringify(value)+'\n\n').join('')+'data: [DONE]\n\n';
  }
  function controlledReadingResponse(res) {
    const id='fixture-'+randomBytes(6).toString('hex');let finished=false;
    const frame=(delta,finish_reason=null)=>'data: '+JSON.stringify({id,object:'chat.completion.chunk',choices:[{index:0,delta,finish_reason}]})+'\n\n';
    const control={closed:false,parts:0,
      write(text){assert.equal(finished,false,'The reading fixture already finished');assert.equal(control.closed,false,'The reading model connection closed early');res.write(frame({content:text}));control.parts++;},
      finish(){if(finished)return;finished=true;if(!control.closed)res.end(frame({},'stop')+'data: '+JSON.stringify({id,object:'chat.completion.chunk',choices:[],usage:{prompt_tokens:20,completion_tokens:10,total_tokens:30}})+'\n\ndata: [DONE]\n\n');}
    };
    res.once('close',()=>{control.closed=true;});
    res.writeHead(200,{'Content-Type':'text/event-stream','Connection':'close'});
    res.write(frame({role:'assistant',content:streamLead}));readingStream=control;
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
  async function eventHistory(context,id) {
    const events=[];let cursor=0;
    for(let page=0;page<30;page++){
      const response=await api(context,'/api/v1/sessions/'+id+'/events?after='+cursor+'&limit=500');assert.equal(response.status,200);
      const value=response.value;assert.ok(Array.isArray(value.events));
      for(const item of value.events){assert.equal(item.session_id,id);assert.equal(item.sequence,++cursor);events.push(item);}
      assert.equal(value.next_cursor,cursor);
      if(!value.has_more)return {events,next_cursor:cursor};
      assert.ok(value.events.length>0,'The actual event page made no forward progress');
    }
    throw new Error('The acceptance fixture exceeded its bounded event history');
  }
  function observePosts(page) {
    const requests=[];
    const listener=request=>{
      const url=new URL(request.url());
      if(request.method()==='POST'&&url.origin===base&&url.pathname.startsWith('/api/v1/sessions'))requests.push({path:url.pathname,body:request.postDataJSON()});
    };
    page.on('request',listener);
    return {requests,stop:()=>page.off('request',listener)};
  }
  async function sessionConfig(context,id) {
    const result=await api(context,'/api/v1/sessions?limit=50');assert.equal(result.status,200);
    const entry=result.value.sessions.find(item=>item.config.id===id);assert.ok(entry,'Session is missing from the actual service catalog');
    return entry.config;
  }
  const selectedSession=page=>new URLSearchParams(new URL(page.url()).hash.slice(1)).get('session');
  async function createdSession(page,previous) {
    await page.waitForFunction(previous=>{
      const id=new URLSearchParams(location.hash.slice(1)).get('session');
      return id&&id!==previous&&!document.querySelector('#modal').open;
    },previous);
    return selectedSession(page);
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
  async function createConversation(page,connection='mock',profile='basic',environment=profile==='basic'?'none':'workspace:'+workspacePath) {
    const previous=selectedSession(page);
    await page.getByTestId('new-session').click();
    await page.getByTestId('session-model').selectOption(connection);
    await page.getByTestId('session-profile').selectOption(profile);
    await page.getByTestId('session-environment').selectOption(environment);
    await page.getByTestId('create-session').click();
    const id=await createdSession(page,previous);
    await poll(()=>api(page.context(),'/api/v1/sessions/'+id),x=>x.status===200&&x.value.state==='idle','New session is not ready');
    return id;
  }
  async function sessionRow(page,id) {
    if((await page.viewportSize()).width<=760&&!(await page.locator('.shell').evaluate(node=>node.classList.contains('navigation-open'))))await page.getByTestId('open-navigation').click();
    if((await page.viewportSize()).width>760&&!(await page.locator('#session-search').isVisible()))await page.getByTestId('toggle-navigation').click();
    const item=page.locator('[data-testid="session-item"][data-session="'+id+'"]');
    if(!(await item.isVisible())){await page.getByTestId('environment-menu').click();await page.getByTestId('expand-groups').click();}
    await item.waitFor({state:'visible'});return item;
  }
  async function selectConversation(page,id,{waitForComposer=true}={}) {
    await (await sessionRow(page,id)).click();
    await page.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,id);
    if(waitForComposer)await poll(()=>page.getByTestId('prompt').isEnabled(),Boolean,'Composer did not become available');
  }
  async function draftHome(page,{waitForComposer=true}={}) {
    if((await page.viewportSize()).width<=760&&!(await page.locator('.shell').evaluate(node=>node.classList.contains('navigation-open'))))await page.getByTestId('open-navigation').click();
    if((await page.viewportSize()).width>760&&!(await page.locator('#session-search').isVisible()))await page.getByTestId('toggle-navigation').click();
    await page.getByTestId('new-session-sidebar').click();
    await page.waitForFunction(()=>!new URLSearchParams(location.hash.slice(1)).get('session')&&!document.querySelector('#modal').open);
    if(waitForComposer)await poll(()=>page.getByTestId('prompt').isEnabled(),Boolean,'The new-task draft composer did not become available');
  }
  function byAttribute(page,testId,attribute,value) {
    const escaped=String(value).replaceAll('\\','\\\\').replaceAll('"','\\"');
    return page.locator('[data-testid="'+testId+'"]['+attribute+'="'+escaped+'"]');
  }
  const choice=(page,value)=>byAttribute(page,'composer-option','data-value',value);
  async function pickContext(page,control,value,search) {
    const draft=await page.getByTestId('prompt').inputValue();
    await page.getByTestId(control).click();
    assert.equal(await page.locator('#modal').getAttribute('data-kind'),'composer-picker');
    if(search!==undefined)await page.getByTestId('composer-picker-search').fill(search);
    await choice(page,value).click();
    await page.waitForFunction(()=>!document.querySelector('#modal').open);
    assert.equal(await page.getByTestId('prompt').inputValue(),draft,'Choosing task context changed the draft');
  }
  async function prompt(page,id,text,terminal='completed') {
    const before=await api(page.context(),'/api/v1/sessions/'+id);assert.equal(before.status,200);
    await page.getByTestId('prompt').fill(text);
    await page.getByTestId('send-task').click();
    const state=await poll(()=>api(page.context(),'/api/v1/sessions/'+id),x=>x.status===200&&x.value.state===terminal&&x.value.request_id!==before.value.request_id,'New task did not reach '+terminal);
    // The API can finish before the browser's next authoritative poll. Wait for
    // the selected conversation's rendered state before testing its controls.
    await page.waitForFunction(({id,text,terminal})=>
      new URLSearchParams(location.hash.slice(1)).get('session')===id&&
      document.querySelector('[data-testid="transcript"]')?.textContent.includes(text)&&
      document.querySelector('#task-pill .state-'+terminal)&&
      document.querySelector('[data-testid="'+(terminal==='running'?'stop-task':'send-task')+'"]'),
    {id,text,terminal});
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
  async function openSettings(page,section='general') {
    await page.getByTestId('settings').click();
    assert.equal(await page.locator('#modal').getAttribute('data-kind'),'settings');
    await byAttribute(page,'settings-tab','data-section',section).click();
  }
  async function closeModal(page) {
    await page.locator('#modal .modal-header [data-action="close-modal"]').click();
    await page.locator('#modal').waitFor({state:'hidden'});
  }
  async function preferences(page,language,theme) {
    await openSettings(page);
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
  const cardFor=(page,key)=>page.locator('#transcript > [data-card-key="'+String(key).replaceAll('\\','\\\\').replaceAll('"','\\"')+'"]');
  async function renderedTerminal(page,id,text) {
    await page.waitForFunction(({id,text})=>new URLSearchParams(location.hash.slice(1)).get('session')===id&&document.querySelector('#task-pill .state-completed')&&document.querySelector('[data-testid="send-task"]')&&document.querySelector('#transcript')?.textContent.includes(text),{id,text});
  }
  async function assertReachable(page,locator,label) {
    await locator.scrollIntoViewIfNeeded();
    const geometry=await locator.evaluate(node=>{
      const box=node.getBoundingClientRect(),hit=document.elementFromPoint(box.left+box.width/2,box.top+box.height/2);
      const pane=node.closest('.settings-pane,.shortcuts-results')?.getBoundingClientRect();
      return {left:box.left,top:box.top,right:box.right,bottom:box.bottom,width:box.width,height:box.height,viewportWidth:innerWidth,viewportHeight:innerHeight,hit:hit===node||node.contains(hit),withinPane:!pane||(box.top>=pane.top-1&&box.bottom<=pane.bottom+1&&box.left>=pane.left-1&&box.right<=pane.right+1)};
    });
    assert.ok(geometry.width>0&&geometry.height>0&&geometry.left>=-1&&geometry.right<=geometry.viewportWidth+1&&geometry.top>=0&&geometry.bottom<=geometry.viewportHeight+1,label+' is outside the usable viewport');
    assert.equal(geometry.hit,true,label+' is obscured by another control');
    assert.equal(geometry.withinPane,true,label+' is clipped by its scrolling pane');
  }
  try {
    await fs.writeFile(path.join(workspace,readingFile),readingContent,{mode:0o600});
    await fs.writeFile(path.join(workspace,followupFile),followupContent,{mode:0o600});
    fixture=createServer(async(req,res)=>{
      if(req.method!=='POST'||!['/v1/chat/completions','/v1/responses'].includes(req.url)){res.writeHead(404);res.end();return;}
      let data='';for await(const chunk of req){data+=chunk;if(Buffer.byteLength(data)>1048576){res.writeHead(413);res.end();return;}}
      const body=JSON.parse(data);
      if(req.url==='/v1/responses'){
        if(req.headers.authorization!=='Bearer '+responsesToken){res.writeHead(401);res.end();return;}
        const effort=body.reasoning?.effort;
        if(body.model!=='reasoning-fixture'||!['low','high'].includes(effort)){res.writeHead(400);res.end();return;}
        responsesRequests.push({model:body.model,effort});
        const id='resp-'+randomBytes(6).toString('hex'),itemId='msg-'+randomBytes(6).toString('hex');
        const text='Fixture reasoning '+effort+' completed.';
        const item={id:itemId,type:'message',role:'assistant',status:'completed',content:[{type:'output_text',text,annotations:[]}]};
        const frames=[
          {type:'response.created',response:{id,status:'in_progress'}},
          {type:'response.output_text.delta',item_id:itemId,content_index:0,delta:text},
          {type:'response.output_item.done',output_index:0,item},
          {type:'response.completed',response:{id,status:'completed',output:[item],usage:{input_tokens:123,output_tokens:45,total_tokens:168,input_tokens_details:{cached_tokens:20},output_tokens_details:{reasoning_tokens:12}}}}
        ];
        const content=frames.map(value=>'data: '+JSON.stringify(value)+'\n\n').join('');
        res.writeHead(200,{'Content-Type':'text/event-stream','Content-Length':Buffer.byteLength(content),'Connection':'close'});res.end(content);return;
      }
      const messages=body.messages;
      assert.ok(Array.isArray(messages));
      let lastUser=-1;for(let i=0;i<messages.length;i++)if(messages[i].role==='user')lastUser=i;
      const text=String(messages[lastUser]?.content??'');
      const finished=messages.slice(lastUser+1).some(message=>message.role==='tool');
      if(parallelPrompts.includes(text)){controlledParallelResponse(res,text);return;}
      if(text===readingPrompt||text===streamPrompt){
        if(text===streamPrompt&&finished){controlledReadingResponse(res);return;}
        const content=finished?sse(readingAnswer,null,'file_write',600):sse('',{path:text===readingPrompt?readingFile:followupFile,max_bytes:1048576},'file_read');
        res.writeHead(200,{'Content-Type':'text/event-stream','Content-Length':Buffer.byteLength(content),'Connection':'close'});res.end(content);return;
      }
      const denial=text.includes('DENY_FIXTURE'),staleApproval=text.includes('STALE_APPROVAL_FIXTURE'),diffPreview=text===diffPrompt;
      const content=diffPreview?(finished?sse('The proposed update is ready for review. No file was changed.'):sse('',{path:'approved.txt',new_content:proposedContent},'file_diff')):finished?sse(denial?'The write was denied.':'Created the exact approved file.'):sse('',{path:denial?'denied.txt':staleApproval?'stale-approval.txt':'approved.txt',content:denial?deniedContent:staleApproval?staleApprovalContent:approvedContent});
      res.writeHead(200,{'Content-Type':'text/event-stream','Content-Length':Buffer.byteLength(content),'Connection':'close'});res.end(content);
    });
    fixture.listen(0,'127.0.0.1');await once(fixture,'listening');const fixturePort=fixture.address().port;
    const workerConfig=path.join(privateDir,'worker.json');
    await fs.writeFile(workerConfig,JSON.stringify({worker_id:'browser-worker',workspace:await fs.realpath(workerWorkspace),state_dir:path.join(privateDir,'worker-state'),allowed_tools:['file_read','file_write','file_diff'],readonly_runtime_paths:[]}),{mode:0o600});
    const workerBinary=process.env.EX_AGENT_WORKER_BINARY??path.join(root,'target/debug',process.platform==='win32'?'ex-agent-worker.exe':'ex-agent-worker');
    let workerError,workerReady,workerOutput='';
    worker=spawn(workerBinary,['--config',workerConfig,'--listen','127.0.0.1:0','--token-env','EX_AGENT_TEST_WORKER_TOKEN'],{cwd:root,env:{...process.env,EX_AGENT_TEST_WORKER_TOKEN:workerToken},stdio:['ignore','pipe','pipe']});
    worker.on('error',error=>{workerError=error;});
    worker.stdout.on('data',chunk=>{
      workerLog=(workerLog+chunk.toString()).slice(-12000);workerOutput+=chunk.toString();
      const lines=workerOutput.split('\n');workerOutput=lines.pop();
      for(const line of lines){try{const value=JSON.parse(line);if(value.protocol==='ex-agent-worker/v1')workerReady=value;}catch{}}
    });
    worker.stderr.on('data',chunk=>{workerLog=(workerLog+chunk.toString()).slice(-12000);});
    await poll(()=>{
      if(workerError)throw workerError;
      if(worker.exitCode!==null)throw new Error('Worker exited during startup: '+workerLog);
      return workerReady;
    },Boolean,'Real Worker did not start');
    assert.match(workerReady.listening,/^127\.0\.0\.1:[1-9]\d*$/);assert.equal(workerReady.worker_id,'browser-worker');
    report.worker_fixture={real_process:true,worker_id:workerReady.worker_id,environment_id:workerReady.environment_id,process_isolation:workerReady.process_isolation};
    const port=await unusedPort();base='http://127.0.0.1:'+port;
    const modelConfig=`default_connection = "mock"\n[runtime.context]\nwindow_tokens = 4000000\n[profile]\nkind = "coding"\nactive_tools = ["file_read","file_write","file_diff"]\n[connections.mock]\nprovider = "mock"\nmodel = "deterministic"\n[connections.fixture]\nprovider = "chat_completions"\nmodel = "browser-fixture"\nunauthenticated = true\n[connections.fixture.http]\nbase_url = "http://127.0.0.1:${fixturePort}/v1/"\nallow_insecure_localhost = true\n[connections.reason-low]\nprovider = "openai_responses"\nmodel = "reasoning-fixture"\nreasoning_effort = "low"\n[connections.reason-low.http]\nbase_url = "http://127.0.0.1:${fixturePort}/v1/"\napi_key_env = "EX_AGENT_TEST_RESPONSES_TOKEN"\nallow_insecure_localhost = true\n[connections.reason-high]\nprovider = "openai_responses"\nmodel = "reasoning-fixture"\nreasoning_effort = "high"\n[connections.reason-high.http]\nbase_url = "http://127.0.0.1:${fixturePort}/v1/"\napi_key_env = "EX_AGENT_TEST_RESPONSES_TOKEN"\nallow_insecure_localhost = true\n[mcp_servers.inventory]\nserver_id = "inventory"\n[mcp_servers.inventory.transport]\ntype = "http"\nurl = "http://127.0.0.1:${fixturePort}/mcp-private-marker"\nbearer_token_env = "EX_AGENT_MCP_PRIVATE_FIXTURE"\nallow_insecure_loopback = true\n[workers.browser]\nendpoint = "http://${workerReady.listening}/"\nbearer_token_env = "EX_AGENT_TEST_WORKER_TOKEN"\nallow_insecure_loopback = true\n`;
    await fs.writeFile(path.join(privateDir,'models.toml'),modelConfig,{mode:0o600});
    const quoted=value=>JSON.stringify(value.replaceAll('\\','/'));
    const serviceConfig=`listen = "127.0.0.1:${port}"\nbearer_token_env = "EX_AGENT_TEST_SERVICE_TOKEN"\n[engine]\nstate_dir = ${quoted(path.join(privateDir,'state'))}\nengine_config = ${quoted(path.join(privateDir,'models.toml'))}\nallowed_profiles = ["basic","coding"]\nallowed_connections = ["mock","fixture","reason-low","reason-high"]\nallowed_workspaces = [${quoted(workspacePath)},${quoted(secondWorkspacePath)}]\nallowed_workers = ["browser"]\nmax_loaded_sessions = 256\n[browser]\norigin = "${base}"\nassets = ${quoted(path.join(root,'apps/web'))}\n`;
    const configPath=path.join(privateDir,'service.toml');await fs.writeFile(configPath,serviceConfig,{mode:0o600});
    const binary=process.env.EX_AGENT_SERVICE_BINARY??path.join(root,'target/debug',process.platform==='win32'?'ex-agent-service.exe':'ex-agent-service');
    service=spawn(binary,['--config',configPath],{cwd:root,env:{...process.env,EX_AGENT_TEST_SERVICE_TOKEN:token,EX_AGENT_TEST_WORKER_TOKEN:workerToken,EX_AGENT_TEST_RESPONSES_TOKEN:responsesToken},stdio:['ignore','pipe','pipe']});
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
    });
    await run('draft-first-and-context',async()=>{
      const observed=observePosts(desktop);
      try{
        assert.equal(selectedSession(desktop),null);
        await desktop.getByTestId('prompt').fill('/chain');
        await desktop.getByTestId('model-control').click();
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'composer-picker');
        await desktop.getByTestId('composer-picker-search').fill('mock');
        await choice(desktop,'mock').waitFor({state:'visible'});
        assert.equal(observed.requests.length,0,'Opening inline configuration must not create or run a session');
        await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain','Closing inline configuration lost the new-task draft');
        assert.equal(observed.requests.length,0);
        await pickContext(desktop,'model-control','mock','mock');
        await pickContext(desktop,'composer-profile','coding');
        await pickContext(desktop,'composer-environment','workspace:'+secondWorkspacePath,secondWorkspacePath);
        await pickContext(desktop,'composer-environment','worker:browser','browser');
        await pickContext(desktop,'composer-profile','basic');
        await pickContext(desktop,'composer-environment','none');
        assert.equal(observed.requests.length,0,'Selecting draft context issued an execution request');
        await desktop.getByTestId('send-task').click();
        const draftSession=await createdSession(desktop,null);
        const completed=(await poll(()=>api(context,'/api/v1/sessions/'+draftSession),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed,'Directly submitted home draft did not complete')).value;
        await desktop.waitForFunction(()=>document.querySelector('[data-testid="transcript"]').textContent.includes('600'));
        const creates=observed.requests.filter(request=>request.path==='/api/v1/sessions');
        const runs=observed.requests.filter(request=>request.path.endsWith('/runs'));
        assert.equal(creates.length,1,'Sending one home draft created more than one session');
        assert.equal(runs.length,1,'Sending one home draft sent more than one task');
        assert.equal(creates[0].body.id,draftSession);assert.equal(runs[0].path,'/api/v1/sessions/'+draftSession+'/runs');
        assert.deepEqual(await sessionConfig(context,draftSession),{id:draftSession,connection:'mock',profile:'basic',workspace:null,worker:null});
        assert.equal(runs[0].body.prompt,'/chain');assert.equal(completed.request_id,runs[0].body.request_id);
        const receipt=(await api(context,'/api/v1/sessions/'+draftSession+'/requests/'+completed.request_id)).value;
        assert.equal(receipt.admitted,true);assert.equal(receipt.prompt,'/chain');
        const history=(await api(context,'/api/v1/sessions/'+draftSession+'/events?after=0&limit=500')).value.events;
        assert.equal(history.filter(item=>item.event.kind==='user_message').length,1);

        const workspaceSession=await createConversation(desktop,'fixture','coding');
        const originalConfig=await sessionConfig(context,workspaceSession);
        assert.deepEqual(originalConfig,{id:workspaceSession,connection:'fixture',profile:'coding',workspace:workspacePath,worker:null});
        await desktop.getByTestId('new-session').click();
        assert.equal(await desktop.getByTestId('session-model').inputValue(),'fixture');
        assert.equal(await desktop.getByTestId('session-profile').inputValue(),'coding');
        assert.equal(await desktop.getByTestId('session-environment').inputValue(),'workspace:'+workspacePath);
        await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
        const modelDraft='Plan the next workspace task without changing this conversation.';
        await desktop.getByTestId('prompt').fill(modelDraft);
        await desktop.getByTestId('model-control').click();
        await desktop.getByTestId('session-model').selectOption('mock');
        assert.deepEqual(await sessionConfig(context,workspaceSession),originalConfig,'Changing a new-session option mutated the existing binding');
        await desktop.getByTestId('create-session').click();
        const modelSession=await createdSession(desktop,workspaceSession);
        assert.deepEqual(await sessionConfig(context,workspaceSession),originalConfig);
        assert.deepEqual(await sessionConfig(context,modelSession),{...originalConfig,id:modelSession,connection:'mock'});
        assert.equal((await api(context,'/api/v1/sessions/'+modelSession)).value.state,'idle','Model configuration unexpectedly sent the copied draft');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),modelDraft);

        const workerSession=await createConversation(desktop,'fixture','coding','worker:browser');
        assert.deepEqual(await sessionConfig(context,workerSession),{id:workerSession,connection:'fixture',profile:'coding',workspace:null,worker:'browser'});
        await desktop.getByTestId('new-session').click();
        assert.equal(await desktop.getByTestId('session-model').inputValue(),'fixture');
        assert.equal(await desktop.getByTestId('session-profile').inputValue(),'coding');
        assert.equal(await desktop.getByTestId('session-environment').inputValue(),'worker:browser','New-task defaults lost the actual Worker identity');
        await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
        await selectConversation(desktop,workspaceSession);
        await desktop.getByTestId('new-session').click();
        assert.equal(await desktop.getByTestId('session-model').inputValue(),'fixture');
        assert.equal(await desktop.getByTestId('session-profile').inputValue(),'coding');
        assert.equal(await desktop.getByTestId('session-environment').inputValue(),'workspace:'+workspacePath,'The current workspace conversation must take precedence over the last-created Worker');
        await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
        assert.equal(observed.requests.filter(request=>request.path.endsWith('/runs')).length,1,'An explicit Create path sent a task without Send');

        // A successful home submission may create a session after navigation.
        // Delay the actual response; never replay creation or its task.
        await draftHome(desktop);
        const abandonedDraft='Keep this draft unsent after switching conversations.';
        await desktop.getByTestId('prompt').fill(abandonedDraft);
        await pickContext(desktop,'model-control','mock','mock');await pickContext(desktop,'composer-profile','basic');await pickContext(desktop,'composer-environment','none');
        await sessionRow(desktop,draftSession);
        let heldCreation,releaseCreate,delivered=false;
        const holdCreate=new Promise(resolve=>releaseCreate=resolve),createPath=base+'/api/v1/sessions';
        await desktop.route(createPath,async route=>{
          if(route.request().method()!=='POST'){await route.continue();return;}
          const response=await route.fetch();heldCreation={status:response.status(),config:route.request().postDataJSON(),view:await response.json()};
          await holdCreate;await route.fulfill({response});delivered=true;
        });
        try{
          await desktop.getByTestId('send-task').click();
          await poll(()=>heldCreation,Boolean,'The real service did not receive the delayed session creation');
          assert.equal(heldCreation.status,200);assert.equal(heldCreation.view.state,'idle');
          await desktop.locator('[data-testid="session-item"][data-session="'+draftSession+'"]').click();
          await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,draftSession);
          releaseCreate();await poll(()=>delivered,Boolean,'Delayed session response was not delivered');
          await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'The selected conversation remained blocked after delayed creation');
          assert.equal(selectedSession(desktop),draftSession,'A late create response stole the selected conversation');
          assert.equal(observed.requests.filter(request=>request.path.endsWith('/runs')).length,1,'Leaving the submitted home draft caused an unintended task submission');
          const abandoned=(await api(context,'/api/v1/sessions/'+heldCreation.config.id)).value;
          assert.equal(abandoned.state,'idle');assert.equal(abandoned.run_id,null);
          await selectConversation(desktop,heldCreation.config.id);
          assert.equal(await desktop.getByTestId('prompt').inputValue(),abandonedDraft,'The late-created session lost its unsent draft');
        }finally{releaseCreate();await desktop.unroute(createPath);}
      }finally{observed.stop();}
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
    await run('tool-capability-center',async()=>{
      await preferences(desktop,'en','light');await selectConversation(desktop,codingSession);
      const catalog=(await api(context,'/api/v1/catalog')).value.capability_config;
      assert.deepEqual(catalog.mcp_servers,[{id:'inventory',transport:'http',service_enabled:false}]);
      assert.ok(!JSON.stringify(catalog).includes('mcp-private-marker')&&!JSON.stringify(catalog).includes('EX_AGENT_MCP_PRIVATE_FIXTURE'));
      const sessionPath='/api/v1/sessions/'+codingSession;
      const details=await api(context,sessionPath+'/capabilities');
      assert.equal(details.status,200);assert.equal(details.value.status,'loaded');
      assert.deepEqual(details.value.tools.map(x=>x.name).sort(),['file_diff','file_read','file_write']);
      assert.equal(details.value.tools.find(x=>x.name==='file_write').effect,'side_effect');
      const before=await eventHistory(context,codingSession),observed=observePosts(desktop),phoneObserved=observePosts(mobile);
      const draft='Keep the draft while inspecting tool capabilities.';
      try{
        await desktop.getByTestId('prompt').fill(draft);
        await openSettings(desktop,'models');await desktop.getByTestId('open-capability-center').click();
        await desktop.getByTestId('capability-tool-count').waitFor({state:'visible'});
        assert.equal(await desktop.getByTestId('capability-tool-row').count(),3);
        await desktop.getByTestId('capability-search').fill('write');
        assert.equal(await desktop.getByTestId('capability-tool-row').count(),1);
        await desktop.getByTestId('capability-filter').selectOption('read_only');
        assert.equal(await desktop.getByTestId('capability-tool-row').count(),0);
        await desktop.getByTestId('capability-search').fill('');
        await desktop.getByTestId('capability-filter').selectOption('all');
        await desktop.getByTestId('capability-tab-mcp').click();
        assert.match(await desktop.getByTestId('capability-mcp-row').innerText(),/Not enabled by service/);
        assert.ok(!(await desktop.getByTestId('capability-content').innerText()).includes('mcp-private-marker'));
        await desktop.getByTestId('capability-tab-skills').click();
        assert.match(await desktop.getByTestId('capability-content').innerText(),/No Skills loaded/);
        await desktop.getByTestId('capability-tab-permissions').click();
        const decisions=before.events.filter(e=>e.event.kind==='authorization_checked');
        assert.ok(decisions.length>0);
        await desktop.getByTestId('capability-decision-row').first().waitFor({state:'visible'});
        assert.equal(await desktop.getByTestId('capability-decision-row').count(),decisions.length);
        await desktop.getByTestId('capability-tab-tools').click();
        await screenshot(desktop,'ex-agent-desktop-capabilities-en-light.png','en','light');
        await closeModal(desktop);
        assert.equal(await desktop.getByTestId('prompt').inputValue(),draft);
        await selectConversation(mobile,codingSession);await mobile.getByTestId('mobile-conversation').click();await preferences(mobile,'en','light');
        await mobile.setViewportSize({width:320,height:568});
        await openSettings(mobile,'models');
        await mobile.getByTestId('open-capability-center').click();
        await mobile.getByTestId('capability-tool-count').waitFor({state:'visible'});
        await assertReachable(mobile,mobile.getByTestId('capability-tab-mcp'),'Phone MCP inventory');
        await mobile.getByTestId('capability-tab-mcp').click();
        await assertReachable(mobile,mobile.locator('#modal .modal-header [data-action="close-modal"]'),'Phone close capability center');
        await assertLayout(mobile);await closeModal(mobile);await mobile.setViewportSize({width:390,height:844});
        assert.equal(observed.requests.length,0);assert.equal(phoneObserved.requests.length,0);
        assert.equal((await eventHistory(context,codingSession)).next_cursor,before.next_cursor,'Inventory mutated session events');
      }finally{observed.stop();phoneObserved.stop();}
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
      for(const [phase,navigation] of [
        ['submission-receipt','home'],['request-lookup','home'],
        ['submission-receipt','round-trip'],['request-lookup','round-trip']
      ]){
        const id=await createConversation(desktop);
        const homeDraft='Keep this home draft while awaiting '+phase+'.';
        const peerDraft='Keep this other conversation draft while awaiting '+phase+'.';
        let peer;
        if(navigation==='home'){
          await draftHome(desktop);await desktop.getByTestId('prompt').fill(homeDraft);
        }else{
          peer=await createConversation(desktop);await desktop.getByTestId('prompt').fill(peerDraft);
        }
        await selectConversation(desktop,id);
        const observed=observePosts(desktop),runPath=base+'/api/v1/sessions/'+id+'/runs';
        let originalRequest,heldReceipt,releaseReceipt,lookupPath,delivered=false,sends=0,lookups=0;
        const held=new Promise(resolve=>releaseReceipt=resolve);
        await desktop.route(runPath,async route=>{
          sends++;originalRequest=route.request().postDataJSON();
          const response=await route.fetch();assert.equal(response.status(),200);
          if(phase==='request-lookup'){await route.abort('failed');return;}
          heldReceipt=await response.json();
          await held;await route.fulfill({response});delivered=true;
        });
        try{
          await desktop.getByTestId('prompt').fill('/chain');await desktop.getByTestId('send-task').click();
          if(phase==='request-lookup'){
            await desktop.getByTestId('uncertain-submission').waitFor({state:'visible'});
            assert.equal(sends,1);assert.equal(await desktop.getByTestId('prompt').isDisabled(),true);
            lookupPath=base+'/api/v1/sessions/'+id+'/requests/'+originalRequest.request_id;
            await desktop.route(lookupPath,async route=>{
              lookups++;assert.equal(route.request().method(),'GET');
              const response=await route.fetch();assert.equal(response.status(),200);
              heldReceipt=await response.json();assert.equal(heldReceipt.admitted,true);
              await held;await route.fulfill({response});delivered=true;
            });
            await desktop.getByTestId('check-receipt').click();
          }
          await poll(()=>heldReceipt,Boolean,'The actual '+phase+' response was not captured');
          assert.equal(heldReceipt.session_id,id);assert.equal(heldReceipt.request_id,originalRequest.request_id);
          if(navigation==='home'){
            await draftHome(desktop,{waitForComposer:false});
            assert.equal(selectedSession(desktop),null);
            assert.equal(await desktop.getByTestId('prompt').inputValue(),homeDraft);
          }else{
            await selectConversation(desktop,peer,{waitForComposer:false});
            assert.equal(await desktop.getByTestId('prompt').inputValue(),peerDraft);
            await selectConversation(desktop,id,{waitForComposer:false});
            assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain');
          }
          assert.equal(await desktop.getByTestId('prompt').isDisabled(),true,'The receipt must still be held during the navigation race');
          releaseReceipt();await poll(()=>delivered,Boolean,'The held '+phase+' response was not delivered');
          await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,navigation+' during '+phase+' left its composer disabled');
          if(navigation==='home'){
            await poll(()=>desktop.getByTestId('send-task').isEnabled(),Boolean,'Returning home during '+phase+' left Send disabled');
            assert.equal(selectedSession(desktop),null,'The old receipt stole the new-task home');
            assert.equal(await desktop.getByTestId('prompt').inputValue(),homeDraft,'The old receipt changed the independent home draft');
            await desktop.getByTestId('prompt').fill(homeDraft+' Still editable.');
            assert.equal(await desktop.getByTestId('prompt').inputValue(),homeDraft+' Still editable.');
          }else{
            assert.equal(selectedSession(desktop),id);
            await poll(()=>desktop.getByTestId('prompt').inputValue(),value=>value==='','Returning to the admitted conversation retained its consumed prompt');
            assert.equal(await desktop.getByTestId('send-task').isDisabled(),true,'The consumed prompt remained sendable after reconciliation');
            const nextDraft='A separate unsent task after '+phase+'.';
            await desktop.getByTestId('prompt').fill(nextDraft);
            await selectConversation(desktop,peer);assert.equal(await desktop.getByTestId('prompt').inputValue(),peerDraft);
            await selectConversation(desktop,id);assert.equal(await desktop.getByTestId('prompt').inputValue(),nextDraft);
          }
          const completed=(await poll(()=>api(context,'/api/v1/sessions/'+id),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed,'The original task did not complete after returning home')).value;
          assert.equal(completed.request_id,originalRequest.request_id);
          const receipt=(await api(context,'/api/v1/sessions/'+id+'/requests/'+originalRequest.request_id)).value;
          assert.equal(receipt.admitted,true);assert.equal(receipt.prompt,'/chain');
          const events=(await api(context,'/api/v1/sessions/'+id+'/events?after=0&limit=500')).value.events;
          assert.deepEqual(events.filter(item=>item.event.kind==='user_message').map(item=>item.event.text),['/chain']);
          assert.equal(sends,1);assert.equal(lookups,phase==='request-lookup'?1:0);
          assert.deepEqual(observed.requests,[{path:'/api/v1/sessions/'+id+'/runs',body:originalRequest}],'Navigation or receipt reconciliation replayed a submission');
        }finally{releaseReceipt();await desktop.unroute(runPath);if(lookupPath)await desktop.unroute(lookupPath);observed.stop();}
      }
    });
    await run('pinned-session-navigation',async()=>{
      const pinnedRow=(page,id)=>page.getByTestId('pinned-sessions').locator('[data-testid="session-row"][data-session="'+id+'"]');
      const statusAction=(page,id)=>page.locator('[data-testid="session-status-action"][data-session="'+id+'"]');
      await mobile.getByTestId('mobile-sessions').click();
      for(const id of [mainSession,codingSession]){
        await mobile.locator('[data-testid="pin-session"][data-session="'+id+'"]').click();
        await pinnedRow(mobile,id).waitFor({state:'visible'});
        assert.equal(await mobile.locator('[data-testid="session-item"][data-session="'+id+'"]').count(),1,'Pinning duplicated a conversation row');
      }
      await mobile.locator('[data-testid="pin-session"][data-session="'+codingSession+'"]').click();
      assert.equal(await pinnedRow(mobile,codingSession).count(),0,'Unpinning retained the pinned row');
      await mobile.reload({waitUntil:'domcontentloaded'});
      await mobile.getByTestId('mobile-sessions').click();
      await pinnedRow(mobile,mainSession).waitFor({state:'visible'});
      assert.equal(await pinnedRow(mobile,codingSession).count(),0,'A removed pin returned after reload');
      const unpinned=mobile.locator('[data-testid="pin-session"][data-session="'+codingSession+'"]');
      assert.equal(await unpinned.getAttribute('aria-pressed'),'false');
      assert.equal(await mobile.locator('[data-testid="session-item"][data-session="'+codingSession+'"]').count(),1);
      await unpinned.click();await pinnedRow(mobile,codingSession).waitFor({state:'visible'});
      assert.equal(await pinnedRow(desktop,mainSession).count(),0,'A phone-local pin leaked into another browser connection');
      assert.equal(await pinnedRow(other,mainSession).count(),0);
      await mobile.reload({waitUntil:'domcontentloaded'});
      await mobile.getByTestId('mobile-sessions').click();
      for(const id of [mainSession,codingSession])await pinnedRow(mobile,id).waitFor({state:'visible'});
      await assertLayout(mobile);
      await statusAction(mobile,mainSession).click();
      await mobile.waitForFunction(id=>{
        const route=new URLSearchParams(location.hash.slice(1));return route.get('session')===id&&route.get('view')==='results';
      },mainSession);
      await mobile.getByTestId('current-run-answer').waitFor({state:'visible'});
      const completed=(await api(context,'/api/v1/sessions/'+mainSession)).value;
      assert.equal(await mobile.getByTestId('current-run-summary').getAttribute('data-run-id'),String(completed.run_id));
      assert.ok((await mobile.getByTestId('current-run-answer').innerText()).includes('300'));
      assert.equal(await pinnedRow(desktop,mainSession).count(),0);

      // Back navigation invalidates the visible approval context. Returning via
      // its status action must fetch and bind that exact conversation again.
      await selectConversation(desktop,mainSession);
      const beforeMain=(await api(context,'/api/v1/sessions/'+mainSession)).value;
      const pendingId=await createConversation(desktop,'fixture','coding');
      const pending=await prompt(desktop,pendingId,'STALE_APPROVAL_FIXTURE: wait for review of this conversation.','waiting_approval');
      const actions=observePosts(desktop);
      try{
        await statusAction(desktop,pendingId).click();
        await desktop.getByTestId('approval-arguments').waitFor({state:'visible'});
        assert.ok((await desktop.getByTestId('approval-arguments').innerText()).includes('stale-approval.txt'));
        await desktop.goBack();
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,mainSession);
        await desktop.getByTestId('approve-action').waitFor({state:'hidden'});
        assert.equal(actions.requests.length,0,'Navigating away from an approval sent a decision');
        assert.equal(existsSync(path.join(workspace,'stale-approval.txt')),false);
        const stillPending=(await api(context,'/api/v1/sessions/'+pendingId)).value;
        assert.equal(stillPending.request_id,pending.request_id);assert.equal(stillPending.pending.fingerprint,pending.pending.fingerprint);
        await statusAction(desktop,pendingId).click();
        await desktop.getByTestId('approval-arguments').waitFor({state:'visible'});
        assert.equal(selectedSession(desktop),pendingId);
        await desktop.getByTestId('deny-action').click();
        await poll(()=>api(context,'/api/v1/sessions/'+pendingId),result=>result.status===200&&result.value.state==='cancelled'&&result.value.cleanup_confirmed,'The reviewed conversation did not settle after denial');
        assert.equal(actions.requests.length,1);assert.equal(actions.requests[0].path,'/api/v1/sessions/'+pendingId+'/deny');
        assert.deepEqual(actions.requests[0].body,{request_id:pending.request_id,fingerprint:pending.pending.fingerprint});
        assert.equal((await api(context,'/api/v1/sessions/'+mainSession)).value.request_id,beforeMain.request_id,'A stale review changed the other conversation');
        assert.equal(existsSync(path.join(workspace,'stale-approval.txt')),false);
      }finally{actions.stop();}
    });
    await run('environment-group-navigation',async()=>{
      assert.equal(path.basename(workspacePath),path.basename(secondWorkspacePath));
      const first=await createConversation(desktop,'fixture','coding','workspace:'+workspacePath);
      const second=await createConversation(desktop,'fixture','coding','workspace:'+secondWorkspacePath);
      const remote=await createConversation(desktop,'fixture','coding','worker:browser');
      const row=id=>desktop.locator('[data-testid="session-item"][data-session="'+id+'"]');
      const group=id=>desktop.getByTestId('environment-group').filter({has:row(id)});
      await desktop.getByTestId('environment-menu').click();await desktop.getByTestId('expand-groups').click();
      const keys=[];
      for(const id of [first,second,remote]){
        await row(id).waitFor({state:'visible'});assert.equal(await row(id).count(),1);
        assert.equal(await group(id).count(),1,'A conversation belongs to more than one environment group');
        const key=await group(id).getAttribute('data-group-key');assert.ok(key);keys.push(key);
      }
      assert.equal(new Set(keys).size,3,'Same-basename workspaces or a Worker were merged into the same project');
      assert.equal((await sessionConfig(context,first)).workspace,workspacePath);
      assert.equal((await sessionConfig(context,second)).workspace,secondWorkspacePath);
      assert.equal((await sessionConfig(context,remote)).worker,'browser');
      const observed=observePosts(desktop);
      try{
        await desktop.getByTestId('environment-menu').click();await desktop.getByTestId('collapse-groups').click();
        await row(second).waitFor({state:'hidden'});
        await desktop.locator('#session-search').fill(second);
        await row(second).waitFor({state:'visible'});
        await row(second).click();
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,second);
        await desktop.locator('#session-search').fill('');
        await row(second).waitFor({state:'visible'});
        assert.equal(await group(second).getAttribute('data-group-key'),keys[1],'Selection opened a different same-name project');
        await row(first).waitFor({state:'hidden'});
        // Use the real group's identity rather than its potentially ambiguous basename.
        const header=byAttribute(desktop,'toggle-environment-group','data-group-key',keys[0]);
        await header.click();await row(first).waitFor({state:'visible'});
        await desktop.locator('[data-testid="pin-session"][data-session="'+second+'"]').click();
        await desktop.getByTestId('pinned-sessions').locator('[data-testid="session-item"][data-session="'+second+'"]').waitFor({state:'visible'});
        assert.equal(await row(second).count(),1,'Pinning duplicated a project conversation');
        await desktop.locator('[data-testid="pin-session"][data-session="'+second+'"]').click();
        assert.equal(await group(second).getAttribute('data-group-key'),keys[1]);
        await desktop.getByTestId('prompt').fill('Keep this draft in the selected workspace.');
        await desktop.getByTestId('environment-menu').click();await desktop.getByTestId('expand-groups').click();
        for(const id of [first,second,remote])await row(id).waitFor({state:'visible'});
        await selectConversation(desktop,remote);await selectConversation(desktop,second);
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft in the selected workspace.');
        assert.equal(observed.requests.length,0,'Project navigation or pinning submitted an API mutation');
        for(const id of [first,second,remote])assert.equal((await api(context,'/api/v1/sessions/'+id)).value.run_id,null);
      }finally{observed.stop();}
    });
    await run('current-run-results',async()=>{
      const id=await createConversation(desktop),observed=observePosts(desktop);
      let releaseOld,releaseFresh;
      const oldGate=new Promise(resolve=>releaseOld=resolve),freshGate=new Promise(resolve=>releaseFresh=resolve);
      const sessionPath='/api/v1/sessions/'+id;
      const readPattern=url=>url.origin===base&&(url.pathname===sessionPath||url.pathname===sessionPath+'/events');
      let mode='old';const oldReads=[],freshReads=[];
      try{
        const first=await prompt(desktop,id,'/chain');
        assert.equal(Number.isSafeInteger(first.run_id),true);assert.ok(first.run_id>0);
        await desktop.locator('[data-testid="session-status-action"][data-session="'+id+'"]').click();
        await desktop.getByTestId('current-run-answer').waitFor({state:'visible'});
        await desktop.waitForFunction(run=>document.querySelector('[data-testid="current-run-summary"]')?.dataset.runId===String(run),first.run_id);
        assert.ok((await desktop.getByTestId('current-run-answer').innerText()).includes('600'));
        assert.equal(await desktop.getByTestId('current-run-tools').locator('[data-tool-run-id]').count(),2);

        // Fetch genuine first-run responses before the new admission, then
        // deliver them late. Fresh responses remain held until the UI proves
        // it does not resurrect the previous report or its tools.
        await desktop.route(readPattern,async route=>{
          const generation=mode;
          const response=await route.fetch();
          const entry={path:new URL(route.request().url()).pathname,status:response.status(),value:await response.json(),delivered:false};
          (generation==='old'?oldReads:freshReads).push(entry);
          await (generation==='old'?oldGate:freshGate);
          await route.fulfill({response});entry.delivered=true;
        });
        await desktop.locator('#connection-badge').click();
        await poll(()=>oldReads,reads=>reads.some(read=>read.path===sessionPath)&&reads.some(read=>read.path===sessionPath+'/events'),'The first-run view and event responses were not captured');
        const oldView=oldReads.find(read=>read.path===sessionPath);
        assert.equal(oldView.status,200);assert.equal(oldView.value.run_id,first.run_id);assert.ok(oldView.value.report.final_answer.includes('600'));
        mode='fresh';
        await desktop.getByTestId('prompt').fill('/recover');
        const receiptResponse=desktop.waitForResponse(response=>response.url()===base+sessionPath+'/runs'&&response.request().method()==='POST');
        await desktop.getByTestId('send-task').click();
        const admission=await receiptResponse;assert.equal(admission.status(),200);
        const receipt=await admission.json();assert.equal(receipt.session_id,id);assert.notEqual(receipt.request_id,first.request_id);
        await desktop.waitForFunction(()=>document.querySelector('[data-testid="prompt"]').value==='');
        const assertNoOldResult=async label=>{
          const visible=await desktop.evaluate(()=>({
            answer:document.querySelector('[data-testid="current-run-answer"]')?.textContent??'',
            tools:[...document.querySelectorAll('[data-testid="current-run-tools"] [data-tool-run-id]')].map(node=>node.dataset.toolRunId),
            copyEnabled:Boolean(document.querySelector('[data-testid="copy-result"]')&&!document.querySelector('[data-testid="copy-result"]').disabled)
          }));
          assert.equal(visible.answer.includes('600'),false,label+': Results resurrected the previous final answer');
          assert.deepEqual(visible.tools,[],label+': Results exposed tools from the previous run');
          assert.equal(visible.copyEnabled,false,label+': Copy offered the stale final answer');
        };
        await assertNoOldResult('After the new admission');
        releaseOld();
        await poll(()=>oldReads.every(read=>read.delivered),Boolean,'Old view/event responses were not delivered');
        await poll(()=>freshReads,reads=>reads.some(read=>read.path===sessionPath)&&reads.some(read=>read.path===sessionPath+'/events'),'The next view/event synchronization was not requested');
        await assertNoOldResult('After a late previous-run poll');
        releaseFresh();
        const current=(await poll(()=>api(context,sessionPath),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed&&result.value.request_id===receipt.request_id&&result.value.run_id!==first.run_id,'Second run did not complete with its admitted identity')).value;
        assert.equal(current.report.run_id,current.run_id);assert.equal(current.report.session_id,id);
        await desktop.waitForFunction(run=>document.querySelector('[data-testid="current-run-summary"]')?.dataset.runId===String(run)&&document.querySelector('[data-testid="current-run-answer"]')?.textContent.includes('300'),current.run_id);
        const answer=await desktop.getByTestId('current-run-answer').innerText();
        assert.equal(answer.includes('600'),false);assert.ok(answer.includes('300'));
        const tools=desktop.getByTestId('current-run-tools');
        const toolRuns=await tools.locator('[data-tool-run-id]').evaluateAll(nodes=>nodes.map(node=>node.dataset.toolRunId));
        assert.equal(toolRuns.length,2);assert.deepEqual([...new Set(toolRuns)],[String(current.run_id)]);
        assert.equal((await tools.innerText()).includes('multiply'),false,'Results retained the first run multiply tool');
        const history=await desktop.getByTestId('transcript').innerText();
        for(const text of ['/chain','600','/recover','300'])assert.ok(history.includes(text),'Conversation history lost '+text);
        const events=(await api(context,sessionPath+'/events?after=0&limit=500')).value.events;
        assert.deepEqual(events.filter(item=>item.event.kind==='user_message').map(item=>item.event.text),['/chain','/recover']);
        assert.equal(observed.requests.filter(request=>request.path.endsWith('/runs')).length,2,'Reconciliation replayed a submitted task');
        // Activity filters are read-only and reflect only the admitted second run.
        const postsBeforeActivity=observed.requests.length;
        await desktop.locator('[data-action="inspector-tab"][data-tab="activity"]').click();
        await desktop.getByTestId('activity-metrics').waitFor({state:'visible'});
        const rows=desktop.getByTestId('activity-row');
        assert.ok(await rows.count()>0);
        assert.deepEqual([...new Set(await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.runId)))],[String(current.run_id)]);
        await desktop.getByTestId('activity-filter-tools').click();
        assert.equal(await desktop.getByTestId('activity-filter-tools').getAttribute('aria-pressed'),'true');
        assert.ok(await rows.count()>0);
        assert.deepEqual([...new Set(await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.category)))],['tools']);
        await desktop.getByTestId('activity-filter-model').click();
        assert.ok(await rows.count()>0);
        assert.deepEqual([...new Set(await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.category)))],['model']);
        await desktop.getByTestId('activity-filter-all').click();
        assert.equal(observed.requests.length,postsBeforeActivity,'Activity filters submitted a mutation');
        await desktop.locator('[data-action="inspector-tab"][data-tab="results"]').click();
        await context.grantPermissions(['clipboard-read','clipboard-write'],{origin:base});
        await desktop.getByTestId('copy-result').click();
        assert.equal(await desktop.evaluate(()=>navigator.clipboard.readText()),current.report.final_answer);
        await assertLayout(desktop,{composer:true});
        await screenshot(desktop,'ex-agent-desktop-current-run-results-en-light.png','en','light');
      }finally{releaseOld();releaseFresh();await desktop.unroute(readPattern);observed.stop();}
    });
    await run('current-run-changes',async()=>{
      const eventPath='/api/v1/sessions/'+codingSession+'/events?after=0&limit=500';
      const finishedTool=(events,runId,name)=>{
        const matches=events.filter(item=>item.run_id===runId&&item.event.kind==='tool_finished'&&item.event.result?.name===name);
        assert.equal(matches.length,1,'Expected one actual '+name+' result for the current run');
        const result=matches[0].event.result;assert.equal(result.is_error,false);
        assert.equal(result.output.path,'approved.txt');assert.equal(typeof result.output.diff,'string');assert.ok(result.output.diff.length>0);
        return result;
      };
      const changes=async page=>{
        if((await page.viewportSize()).width<=760)await page.getByTestId('mobile-results').click();
        else if(!(await page.locator('#inspector').isVisible()))await page.getByTestId('toggle-inspector').click();
        await page.locator('[data-action="inspector-tab"][data-tab="changes"]').click();
      };
      await selectConversation(desktop,codingSession);
      const appliedView=(await api(context,'/api/v1/sessions/'+codingSession)).value;
      const applied=finishedTool((await api(context,eventPath)).value.events,appliedView.run_id,'file_write');
      await changes(desktop);
      const appliedRecord=desktop.getByTestId('change-record');await appliedRecord.waitFor({state:'visible'});
      assert.equal(await appliedRecord.count(),1);assert.equal(await appliedRecord.getAttribute('data-change-kind'),'applied');
      assert.equal(await appliedRecord.getByTestId('change-diff').textContent(),applied.output.diff);
      const appliedId=await appliedRecord.getAttribute('data-change-id');assert.ok(appliedId);
      const previewView=await prompt(desktop,codingSession,diffPrompt);
      assert.notEqual(previewView.run_id,appliedView.run_id);
      const before=(await api(context,eventPath)).value;
      const preview=finishedTool(before.events,previewView.run_id,'file_diff');
      assert.equal(preview.output.sha256,createHash('sha256').update(approvedContent).digest('hex'));
      assert.deepEqual(await fs.readFile(path.join(workspace,'approved.txt')),Buffer.from(approvedContent));
      const observed=observePosts(desktop),mobileObserved=observePosts(mobile);
      try{
        await changes(desktop);
        await desktop.waitForFunction(old=>{
          const record=document.querySelector('[data-testid="change-record"]');return record&&record.dataset.changeId!==old&&record.dataset.changeKind==='preview';
        },appliedId);
        const record=desktop.getByTestId('change-record');assert.equal(await record.count(),1);
        assert.equal(await record.getByTestId('change-diff').textContent(),preview.output.diff);
        const changeId=await record.getAttribute('data-change-id');assert.ok(changeId);assert.notEqual(changeId,appliedId);
        assert.equal(await record.getByTestId('copy-change').getAttribute('data-change-id'),changeId);
        assert.equal(await desktop.getByTestId('change-file-filter').locator('option[value="approved.txt"]').count(),1);
        await desktop.getByTestId('change-kind-filter').selectOption('applied');
        await record.waitFor({state:'detached'});
        assert.equal(await desktop.getByTestId('change-filter-range').innerText(),'Showing 0 of 1 records');
        await desktop.getByTestId('change-kind-filter').selectOption('preview');
        await desktop.getByTestId('change-file-filter').selectOption('approved.txt');
        await record.waitFor({state:'visible'});
        assert.equal(await record.getAttribute('data-change-id'),changeId);
        assert.ok(await record.locator('.diff-remove[data-old-line]:not([data-old-line=""])').count()>0);
        assert.ok(await record.locator('.diff-add[data-new-line]:not([data-new-line=""])').count()>0);
        assert.equal(await record.getByTestId('change-diff').textContent(),preview.output.diff);
        await context.grantPermissions(['clipboard-read','clipboard-write'],{origin:base});
        await record.getByTestId('open-change').click();
        await desktop.getByTestId('text-preview').waitFor({state:'visible'});
        assert.equal(await desktop.getByTestId('text-preview').inputValue(),preview.output.diff);
        await desktop.locator('#modal [data-action="copy-preview"]').click();
        await poll(()=>desktop.evaluate(()=>navigator.clipboard.readText()),value=>value===preview.output.diff,'Full diff copy did not preserve the tool output');
        await desktop.locator('#modal [data-action="close-modal"]').first().click();
        await desktop.getByTestId('text-preview').waitFor({state:'hidden'});
        assert.equal(await record.getByTestId('open-change').evaluate(node=>document.activeElement===node),true,'Closing full diff lost the review control focus');
        await record.getByTestId('copy-change').click();
        await poll(()=>desktop.evaluate(()=>navigator.clipboard.readText()),value=>value===preview.output.diff,'Copy change did not preserve the exact tool-produced diff');
        assert.ok((await desktop.getByTestId('transcript').innerText()).includes('Created the exact approved file.'),'The previous file write disappeared from conversation history');
        await selectConversation(mobile,codingSession);await changes(mobile);
        const phoneRecord=mobile.getByTestId('change-record');await phoneRecord.waitFor({state:'visible'});
        assert.equal(await phoneRecord.count(),1);assert.equal(await phoneRecord.getAttribute('data-change-kind'),'preview');
        assert.equal(await phoneRecord.getByTestId('change-diff').textContent(),preview.output.diff);
        await mobile.getByTestId('change-file-filter').selectOption('approved.txt');
        await phoneRecord.getByTestId('open-change').click();
        assert.equal(await mobile.getByTestId('text-preview').inputValue(),preview.output.diff);
        await mobile.locator('#modal [data-action="close-modal"]').first().click();
        await mobile.getByTestId('text-preview').waitFor({state:'hidden'});
        assert.ok((await mobile.getByTestId('mobile-results').getAttribute('class')??'').split(/\s+/).includes('active'),'Changes lost the phone Results navigation context');
        assert.deepEqual(await fs.readFile(path.join(workspace,'approved.txt')),Buffer.from(approvedContent),'Reviewing a proposed diff wrote to the workspace');
        assert.equal((await api(context,eventPath)).value.next_cursor,before.next_cursor,'Viewing changes executed additional tools');
        assert.equal(observed.requests.length,0);assert.equal(mobileObserved.requests.length,0);
        await assertLayout(desktop,{composer:true});await assertLayout(mobile);
        await screenshot(desktop,'ex-agent-desktop-changes-en-light.png','en','light');
      }finally{observed.stop();mobileObserved.stop();}
    });
    await run('conversation-reading-and-find',async()=>{
      readingSession=await createConversation(desktop,'fixture','coding');
      await prompt(desktop,readingSession,readingPrompt);
      const first=(await poll(()=>api(context,'/api/v1/sessions/'+readingSession),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed,'The initial reading task did not confirm cleanup')).value;
      assert.equal(first.report.final_answer,readingAnswer);
      const initialHistory=await eventHistory(context,readingSession);
      assert.ok(initialHistory.events.filter(item=>item.event.kind==='model'&&item.event.event?.kind==='text_delta').length>=600,'The reading fixture did not exercise actual event pagination');
      // Markdown fences are syntax, so wait for the rendered prose and code.
      await desktop.waitForFunction(({paragraph,code})=>[...document.querySelectorAll('#transcript > .message.assistant')].some(node=>
        node.querySelector('.message-body')?.textContent.includes(paragraph)&&[...node.querySelectorAll('.code-block code')].some(block=>block.textContent===code)
      ),{paragraph:'Review paragraph 48. '+readingNeedle,code:'const readingEvidence = "'+readingNeedle+'";'});
      readingPeer=await createConversation(desktop);
      await prompt(desktop,readingPeer,foreignNeedle+' belongs only to this other conversation.');
      const peerDraft='Keep this independent draft for the other conversation.';
      await desktop.getByTestId('prompt').fill(peerDraft);
      await selectConversation(desktop,readingSession);
      const oldTool=desktop.locator('#transcript > .tool-card').first();
      await oldTool.locator('summary').click();
      const toolKey=await oldTool.getAttribute('data-card-key');assert.ok(toolKey);
      const originalTool=await oldTool.elementHandle(),oldOutput=oldTool.locator('pre[data-tool-part="output"]');
      const originalOutput=await oldOutput.elementHandle();assert.ok(originalTool&&originalOutput);
      const observed=observePosts(desktop);
      try{
        await desktop.getByTestId('prompt').fill(streamPrompt);await desktop.getByTestId('send-task').click();
        await poll(()=>readingStream,Boolean,'The real model did not reach the controlled SSE response');
        await desktop.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),streamLead.trim());
        assert.equal(await originalTool.evaluate(node=>node.isConnected),true,'A later task replaced the earlier tool card');
        assert.equal(await originalOutput.evaluate(node=>node.isConnected),true,'A later task replaced the earlier tool output');
        assert.equal(await oldTool.evaluate(node=>node.open),true,'A later task closed the reader’s expanded tool');
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'The admitted streaming task left the draft disabled');
        const readerDraft='Do not send this reader draft while inspecting earlier output.';
        await desktop.getByTestId('prompt').fill(readerDraft);
        const baseline=await oldOutput.evaluate(node=>{
          const box=document.querySelector('#conversation');
          box.scrollTop+=node.getBoundingClientRect().top-box.getBoundingClientRect().top-28;
          node.focus({preventScroll:true});
          const text=node.firstChild;if(text?.nodeType!==Node.TEXT_NODE||text.length<200)throw new Error('Missing selectable original tool text');
          const selection=getSelection(),range=document.createRange();range.setStart(text,120);range.setEnd(text,190);selection.removeAllRanges();selection.addRange(range);
          node.scrollTop=Math.min(160,node.scrollHeight-node.clientHeight);
          return {outerTop:box.scrollTop,innerTop:node.scrollTop,selection:selection.toString(),scrollable:node.scrollHeight>node.clientHeight};
        });
        assert.equal(baseline.scrollable,true,'The fixture did not exercise internal tool scrolling');assert.ok(baseline.innerTop>0);assert.ok(baseline.selection.length>0);
        await desktop.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
        const assertReadingKept=async label=>{
          assert.equal(await originalTool.evaluate((node,key)=>node.isConnected&&[...document.querySelector('#transcript').children].find(card=>card.dataset.cardKey===key)===node,toolKey),true,label+': old tool DOM identity changed');
          const actual=await originalOutput.evaluate(node=>({connected:node.isConnected,innerTop:node.scrollTop,outerTop:document.querySelector('#conversation').scrollTop,selection:getSelection().toString(),anchorConnected:Boolean(getSelection().anchorNode?.isConnected)}));
          assert.equal(actual.connected,true,label+': old output text node was detached');assert.equal(actual.anchorConnected,true);
          assert.equal(actual.selection,baseline.selection,label+': the reader’s selection was lost');
          assert.ok(Math.abs(actual.innerTop-baseline.innerTop)<=1,label+': internal tool scroll position changed');
          assert.ok(Math.abs(actual.outerTop-baseline.outerTop)<=2,label+': conversation jumped away from earlier output');
          assert.equal(await desktop.getByTestId('prompt').inputValue(),readerDraft,label+': background output changed the draft');
        };
        for(const part of streamParts){
          readingStream.write(part);
          await desktop.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),part.trim());
          await assertReadingKept(part.split(':')[0]);
        }
        const live=(await eventHistory(context,readingSession)).events;
        for(const part of streamParts)assert.ok(live.some(item=>item.event.kind==='model'&&item.event.event?.kind==='text_delta'&&item.event.event.text.includes(part.trim())),'The streamed text was not present in real Runtime events');
        await desktop.locator('#jump-latest').waitFor({state:'visible'});
        const jump=await desktop.locator('#jump-latest').evaluate(node=>{const r=node.getBoundingClientRect(),composer=document.querySelector('.composer-zone').getBoundingClientRect();return {left:r.left,right:r.right,bottom:r.bottom,composerTop:composer.top,width:innerWidth};});
        assert.ok(jump.left>=0&&jump.right<=jump.width&&jump.bottom<=jump.composerTop+1,'Return-to-latest overlaps the composer');
        readingStream.write(streamEnd);readingStream.finish();
        const completed=(await poll(()=>api(context,'/api/v1/sessions/'+readingSession),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed&&result.value.run_id!==first.run_id,'The controlled real task did not complete')).value;
        assert.equal(completed.report.final_answer,streamLead+streamParts.join('')+streamEnd);
        await renderedTerminal(desktop,readingSession,streamEnd);await assertReadingKept('Final model response');

        // Save an observable reading anchor, then exercise a real A → B → A
        // navigation. The test does not read the app’s private reader state.
        const anchor=desktop.locator('#transcript > .message.assistant').first(),anchorKey=await anchor.getAttribute('data-card-key');assert.ok(anchorKey);
        const savedAnchor=await anchor.evaluate(node=>{
          getSelection().removeAllRanges();const box=document.querySelector('#conversation');
          const depth=Math.max(0,node.getBoundingClientRect().height-box.clientHeight/2);
          box.scrollTop+=node.getBoundingClientRect().top-box.getBoundingClientRect().top+depth;
          const rect=node.getBoundingClientRect();
          return {offset:rect.top-box.getBoundingClientRect().top,scrollTop:box.scrollTop,scrollHeight:box.scrollHeight,clientHeight:box.clientHeight,cardHeight:rect.height,cardWidth:rect.width,conversationWidth:box.clientWidth,transform:getComputedStyle(node).transform,openTools:[...document.querySelectorAll('#transcript > details[open]')].map(tool=>({key:tool.dataset.cardKey,height:tool.getBoundingClientRect().height})),animations:node.getAnimations().map(animation=>({name:animation.animationName??null,state:animation.playState,time:animation.currentTime,end:animation.effect?.getComputedTiming().endTime})),focused:document.activeElement?.tagName};
        });
        const savedOffset=savedAnchor.offset;
        assert.ok(savedOffset<-1200,'The return-navigation anchor was not deep inside the paginated response');
        await desktop.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
        const readAnchor=node=>{
          const box=document.querySelector('#conversation'),rect=node.getBoundingClientRect(),active=document.getAnimations().filter(animation=>animation.playState!=='finished');
          return {offset:rect.top-box.getBoundingClientRect().top,scrollTop:box.scrollTop,scrollHeight:box.scrollHeight,clientHeight:box.clientHeight,cardHeight:rect.height,cardWidth:rect.width,conversationWidth:box.clientWidth,transform:getComputedStyle(node).transform,openTools:[...document.querySelectorAll('#transcript > details[open]')].map(tool=>({key:tool.dataset.cardKey,height:tool.getBoundingClientRect().height})),animations:node.getAnimations().map(animation=>({name:animation.animationName??null,state:animation.playState,time:animation.currentTime,end:animation.effect?.getComputedTiming().endTime})),activeAnimations:{count:active.length,first:active.slice(0,6).map(animation=>({name:animation.animationName??null,state:animation.playState,time:animation.currentTime,end:animation.effect?.getComputedTiming().endTime}))},focused:document.activeElement?.tagName};
        };
        const anchorDiagnostic={key:anchorKey,saved:savedAnchor,settled:await anchor.evaluate(readAnchor),first_returned:null,last_returned:null};
        report.cases.find(item=>item.name==='conversation-reading-and-find').reading_anchor=anchorDiagnostic;
        await selectConversation(desktop,readingPeer);assert.equal(await desktop.getByTestId('prompt').inputValue(),peerDraft);
        await selectConversation(desktop,readingSession);await cardFor(desktop,anchorKey).waitFor({state:'visible'});
        await poll(async()=>{
          const returned=await cardFor(desktop,anchorKey).evaluate(readAnchor);
          anchorDiagnostic.first_returned??=returned;anchorDiagnostic.last_returned=returned;
          return {offset:returned.offset,expected:savedOffset,difference:returned.offset-savedOffset,savedHeight:savedAnchor.cardHeight,savedScrollTop:savedAnchor.scrollTop,settledOffset:anchorDiagnostic.settled.offset,...returned};
        },value=>Math.abs(value.offset-savedOffset)<=3,'Returning to a conversation lost its reading anchor');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),readerDraft,'Returning to a conversation lost its unsent draft');

        await desktop.keyboard.press('Control+f');
        const search=desktop.getByTestId('conversation-find-input');await search.waitFor({state:'visible'});await search.fill(readingNeedle);
        await poll(()=>desktop.locator('#transcript > .search-hit').count(),count=>count>=2,'Find did not match the loaded message/tool records');
        assert.equal(await desktop.locator('#transcript > .search-current').count(),1);
        const firstMatch=await desktop.locator('#transcript > .search-current').getAttribute('data-card-key');
        await search.press('Enter');assert.notEqual(await desktop.locator('#transcript > .search-current').getAttribute('data-card-key'),firstMatch);
        await search.press('Shift+Enter');assert.equal(await desktop.locator('#transcript > .search-current').getAttribute('data-card-key'),firstMatch);
        await search.fill(foreignNeedle);assert.equal(await desktop.locator('#transcript > .search-hit').count(),0,'Find included another conversation’s messages');
        assert.equal(await desktop.locator('#conversation-find [data-action="find-next"]').isDisabled(),true);
        await search.fill(readingNeedle);await screenshot(desktop,'ex-agent-desktop-reading-find-en-light.png','en','light');
        await search.press('Escape');await desktop.locator('#conversation-find').waitFor({state:'hidden'});
        assert.equal(await desktop.getByTestId('prompt').inputValue(),readerDraft);
        assert.equal(observed.requests.length,1,'Reading, find or navigation sent another task/mutation');
        assert.equal(observed.requests[0].path,'/api/v1/sessions/'+readingSession+'/runs');assert.equal(observed.requests[0].body.prompt,streamPrompt);
      }finally{readingStream?.finish();observed.stop();await originalOutput.dispose();await originalTool.dispose();}
    });
    await run('tool-output-and-prompt-reuse',async()=>{
      await selectConversation(desktop,readingSession);
      await desktop.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),streamEnd);
      const before=await eventHistory(context,readingSession);
      const returned=before.events.filter(item=>item.event.kind==='tool_finished'&&item.event.result?.name==='file_read'&&item.event.result.output?.path===readingFile);
      assert.equal(returned.length,1);const envelope=returned[0],result=envelope.event.result;assert.equal(result.is_error,false);
      assert.equal(result.output.content,readingContent);assert.equal(result.output.bytes,Buffer.byteLength(readingContent));
      assert.equal(result.output.sha256,createHash('sha256').update(readingContent).digest('hex'));
      const calls=before.events.filter(item=>item.run_id===envelope.run_id&&item.event.kind==='model_turn_received').flatMap(item=>item.event.turn?.calls??[]);
      const call=calls.find(item=>item.id===result.call_id);assert.ok(call,'The executed tool result lacks its actual model call');
      const exact={arguments:typeof call.arguments==='string'?call.arguments:JSON.stringify(call.arguments,null,2),output:JSON.stringify(result.output,null,2)};
      const tool=desktop.locator('#transcript > .tool-card[data-tool-id="'+envelope.run_id+':'+result.call_id+'"]');
      if(!(await tool.evaluate(node=>node.open)))await tool.locator('summary').click();
      await context.grantPermissions(['clipboard-read','clipboard-write'],{origin:base});
      const observed=observePosts(desktop);
      try{
        for(const part of ['arguments','output']){
          assert.equal(await tool.locator('pre[data-tool-part="'+part+'"]').textContent(),exact[part],'Tool '+part+' differs from the service record');
          await tool.locator('[data-action="copy-tool-part"][data-part="'+part+'"]').click();
          await poll(()=>desktop.evaluate(()=>navigator.clipboard.readText()),text=>text===exact[part],'Tool copy did not preserve the complete '+part);
          await tool.locator('[data-action="open-tool-part"][data-part="'+part+'"]').click();
          const preview=desktop.getByTestId('text-preview');await preview.waitFor({state:'visible'});
          assert.equal(await preview.inputValue(),exact[part]);assert.equal(await preview.evaluate(node=>node.readOnly),true);
          await desktop.locator('[data-action="select-preview"]').click();assert.equal(await preview.evaluate(node=>node.selectionEnd-node.selectionStart),exact[part].length);
          if(part==='output'){
            assert.ok((await preview.inputValue()).includes('END_OF_COMPLETE_TOOL_OUTPUT'));
            await desktop.locator('[data-action="copy-preview"]').click();
            await poll(()=>desktop.evaluate(()=>navigator.clipboard.readText()),text=>text===exact.output,'Full-text preview copy differs from the real tool output');
            await assertLayout(desktop);
          }
          await desktop.locator('#modal .modal-header [data-action="close-modal"]').click();
        }
        const draft='Existing draft stays intact.';
        await desktop.getByTestId('prompt').fill(draft);
        const firstUser=desktop.locator('#transcript > .message.user').filter({hasText:readingPrompt});
        assert.equal(await firstUser.count(),1);await firstUser.locator('[data-action="reuse-message"]').click();
        assert.equal(await desktop.getByTestId('prompt').inputValue(),draft+'\n\n'+readingPrompt,'Reusing a user message did not append its complete text once');
        await desktop.getByTestId('prompt').press('ArrowUp');assert.equal(await desktop.getByTestId('prompt').inputValue(),draft+'\n\n'+readingPrompt,'ArrowUp replaced an existing draft');
        await desktop.getByTestId('prompt').fill('');
        await desktop.getByTestId('prompt').evaluate(node=>node.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowUp',bubbles:true,isComposing:true})));
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'','The composition guard recalled a prompt');
        await desktop.getByTestId('prompt').press('ArrowUp');
        const latestUser=before.events.filter(item=>item.event.kind==='user_message').at(-1).event.text;
        assert.equal(latestUser,streamPrompt);assert.equal(await desktop.getByTestId('prompt').inputValue(),latestUser,'Empty-input recall did not use this conversation’s latest user message');
        assert.equal(observed.requests.length,0,'Copy, preview, append or recall submitted a task/mutation');
        assert.equal((await eventHistory(context,readingSession)).next_cursor,before.next_cursor,'Reading tool text executed another tool');
        assert.equal(await fs.readFile(path.join(workspace,readingFile),'utf8'),readingContent,'A read/preview action changed the fixture file');
      }finally{observed.stop();}
    });
    await run('composer-action-navigation',async()=>{
      await selectConversation(desktop,readingSession);
      await desktop.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),streamEnd);
      const readerEvents=await eventHistory(context,readingSession);
      const readerResult=readerEvents.events.find(item=>item.event.kind==='tool_finished'&&item.event.result?.output?.path===readingFile);
      assert.ok(readerResult);const exactOutput=JSON.stringify(readerResult.event.result.output,null,2);
      const observed=observePosts(desktop),phoneObserved=observePosts(mobile);
      const quick=(page,command)=>page.locator('#modal [data-action="quick-command"][data-command="'+command+'"]');
      const openQuick=async(page,command)=>{await page.getByTestId('composer-actions').click();const option=quick(page,command);await option.waitFor({state:'visible'});await assertReachable(page,option,'Composer action '+command);return option;};
      const actionDraft='Keep this draft while choosing where to read next.';
      try{
        await desktop.getByTestId('prompt').fill(actionDraft);
        for(const tab of ['results','activity','changes']){
          await (await openQuick(desktop,'show-'+tab)).click();
          await desktop.locator('#modal').waitFor({state:'hidden'});
          await desktop.locator('#inspector').waitFor({state:'visible'});
          assert.equal(await desktop.locator('[data-action="inspector-tab"][data-tab="'+tab+'"]').getAttribute('aria-pressed'),'true');
          assert.equal(await desktop.getByTestId('prompt').inputValue(),actionDraft,'Opening '+tab+' changed the composer draft');
        }
        await (await openQuick(desktop,'find-conversation')).click();
        await desktop.getByTestId('conversation-find-input').waitFor({state:'visible'});
        await desktop.getByTestId('conversation-find-input').fill(readingNeedle);
        await desktop.getByTestId('conversation-find-input').press('Escape');
        await desktop.getByTestId('prompt').press('Control+k');
        await desktop.locator('#command-search').fill('find-conversation');
        assert.equal(await desktop.locator('#command-list [data-action="quick-command"][data-command="find-conversation"]').count(),1);
        assert.equal(await desktop.locator('#command-list [data-action="select-session"]').count(),0);
        await desktop.locator('#command-search').press('Enter');
        await desktop.getByTestId('conversation-find-input').waitFor({state:'visible'});
        await desktop.getByTestId('conversation-find-input').press('Escape');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),actionDraft);
        await desktop.getByTestId('prompt').press('Control+k');
        await desktop.locator('#command-search').fill(readingPeer);
        assert.equal(await desktop.locator('#command-list [data-action="quick-command"]').count(),0);
        await desktop.locator('#command-search').press('Enter');
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,readingPeer);
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'Command navigation left the selected composer disabled');
        await desktop.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),foreignNeedle);
        await desktop.getByTestId('prompt').fill('');await desktop.getByTestId('prompt').press('ArrowUp');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),foreignNeedle+' belongs only to this other conversation.','Prompt recall leaked across conversation identity');
        await desktop.getByTestId('prompt').press('Control+k');await desktop.locator('#command-search').fill(readingSession);await desktop.locator('#command-search').press('Enter');
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,readingSession);
        await poll(()=>desktop.getByTestId('prompt').inputValue(),value=>value===actionDraft,'Action navigation lost the original conversation draft');

        await selectConversation(mobile,readingSession);await mobile.waitForFunction(text=>document.querySelector('#transcript')?.textContent.includes(text),streamEnd);await preferences(mobile,'en','dark');
        const phoneDraft='Phone draft survives find, full text and task actions.';
        for(const viewport of [{width:320,height:568},{width:390,height:448}]){
          await mobile.setViewportSize(viewport);await mobile.getByTestId('prompt').fill(phoneDraft);
          await assertLayout(mobile,{composer:true});
          await (await openQuick(mobile,'find-conversation')).click();
          const find=mobile.getByTestId('conversation-find-input');await find.fill(readingNeedle);await assertReachable(mobile,find,'Phone conversation search');
          const before=await mobile.locator('#transcript > .search-current').getAttribute('data-card-key');
          for(const action of ['find-prev','find-next','close-find'])await assertReachable(mobile,mobile.locator('#conversation-find [data-action="'+action+'"]'),'Phone '+action);
          await mobile.locator('#conversation-find [data-action="find-next"]').click();assert.notEqual(await mobile.locator('#transcript > .search-current').getAttribute('data-card-key'),before);
          await mobile.locator('#conversation-find [data-action="close-find"]').click();
          const tool=mobile.locator('#transcript > .tool-card[data-tool-id="'+readerResult.run_id+':'+readerResult.event.result.call_id+'"]');
          if(!(await tool.evaluate(node=>node.open)))await tool.locator('summary').click();
          const openOutput=tool.locator('[data-action="open-tool-part"][data-part="output"]');await assertReachable(mobile,openOutput,'Phone full tool output');await openOutput.click();
          const preview=mobile.getByTestId('text-preview');assert.equal(await preview.inputValue(),exactOutput);assert.equal(await preview.evaluate(node=>node.readOnly),true);
          await assertReachable(mobile,preview,'Phone full-text reader');
          await assertReachable(mobile,mobile.locator('#modal [data-action="copy-preview"]'),'Phone copy full text');
          const close=mobile.locator('#modal .modal-header [data-action="close-modal"]');await assertReachable(mobile,close,'Phone close full text');await close.click();
          assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);
          await assertLayout(mobile,{composer:true});
          await mobile.getByTestId('composer-actions').click();
          for(const command of ['find-conversation','show-results','show-activity','show-changes','command'])await assertReachable(mobile,quick(mobile,command),'Phone action '+command);
          await mobile.locator('#modal .modal-header [data-action="close-modal"]').click();
          assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft,'Cancelling task actions lost the phone draft');
        }
        for(const tab of ['results','activity','changes']){
          await (await openQuick(mobile,'show-'+tab)).click();
          await mobile.locator('#inspector').waitFor({state:'visible'});
          assert.equal(await mobile.locator('[data-action="inspector-tab"][data-tab="'+tab+'"]').getAttribute('aria-pressed'),'true');
          const navigation=tab==='changes'?'results':tab;
          assert.ok((await mobile.getByTestId('mobile-'+navigation).getAttribute('class')??'').split(/\s+/).includes('active'));
          await mobile.getByTestId('mobile-conversation').click();assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);
        }
        assert.equal(observed.requests.length,0,'Opening or searching actions submitted a task/mutation');assert.equal(phoneObserved.requests.length,0);
        assert.equal((await eventHistory(context,readingSession)).next_cursor,readerEvents.next_cursor,'A navigation action executed another tool');

        // The local actions menu must leave literal Runtime prompts intact.
        // Send /chain once through the real home create-and-run path.
        await (await openQuick(desktop,'new-draft')).click();
        await desktop.waitForFunction(()=>!new URLSearchParams(location.hash.slice(1)).get('session'));
        await desktop.getByTestId('prompt').fill('/chain');
        await pickContext(desktop,'model-control','mock','mock');await pickContext(desktop,'composer-profile','basic');await pickContext(desktop,'composer-environment','none');
        await desktop.getByTestId('composer-actions').click();await desktop.keyboard.press('Escape');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain');assert.equal(observed.requests.length,0,'A literal slash prompt was executed by the actions menu');
        await desktop.getByTestId('send-task').click();const id=await createdSession(desktop,null);
        const completed=(await poll(()=>api(context,'/api/v1/sessions/'+id),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed,'The literal /chain prompt did not finish')).value;
        await renderedTerminal(desktop,id,'600');assert.ok(completed.report.final_answer.includes('600'));
        const created=observed.requests.filter(request=>request.path==='/api/v1/sessions'),runs=observed.requests.filter(request=>request.path.endsWith('/runs'));
        assert.equal(created.length,1);assert.equal(runs.length,1);assert.equal(observed.requests.length,2);
        assert.equal(runs[0].path,'/api/v1/sessions/'+id+'/runs');assert.equal(runs[0].body.prompt,'/chain');assert.equal(completed.request_id,runs[0].body.request_id);
        const history=(await api(context,'/api/v1/sessions/'+id+'/events?after=0&limit=500')).value.events;
        assert.deepEqual(history.filter(item=>item.event.kind==='user_message').map(item=>item.event.text),['/chain']);
        assert.deepEqual(history.filter(item=>item.event.kind==='tool_finished').map(item=>item.event.result.name),['add','multiply']);
        assert.equal(phoneObserved.requests.length,0);
        await mobile.setViewportSize({width:390,height:844});await preferences(mobile,'zh','light');
      }finally{observed.stop();phoneObserved.stop();}
    });
    await run('composer-preferences-and-draft-safety',async()=>{
      await preferences(desktop,'en','light');
      const id=await createConversation(desktop);
      await openSettings(desktop);
      assert.equal(await desktop.getByTestId('send-mode').inputValue(),'modifier','The default sending gesture changed');
      await closeModal(desktop);
      const observed=observePosts(desktop);
      const readDraft=()=>desktop.getByTestId('prompt').evaluate(node=>({value:node.value,start:node.selectionStart,end:node.selectionEnd,direction:node.selectionDirection,scrollTop:node.scrollTop}));
      const assertDraft=async(expected,label)=>{
        const actual=await readDraft();
        assert.deepEqual({value:actual.value,start:actual.start,end:actual.end,direction:actual.direction},{value:expected.value,start:expected.start,end:expected.end,direction:expected.direction},label+' changed the draft or selection');
        assert.ok(Math.abs(actual.scrollTop-expected.scrollTop)<=1,label+' changed the textarea scroll position');
      };
      const guardSending=async mode=>{
        const count=observed.requests.length;
        for(const guard of [{isComposing:true},{keyCode:229},{repeat:true},{altKey:true},{shiftKey:true},{prevented:true}]){
          await desktop.getByTestId('prompt').evaluate((node,{mode,guard})=>{
            const event=new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true,cancelable:true,ctrlKey:mode==='modifier',...guard});
            if(guard.prevented)event.preventDefault();
            node.dispatchEvent(event);
          },{mode,guard});
          assert.equal(await desktop.getByTestId('prompt').isEnabled(),true,'A guarded Enter disabled the composer');
        }
        await desktop.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
        assert.equal(observed.requests.length,count,'Composition, repeated or modified Enter submitted a task');
      };
      const sendOnce=async(gesture,expected,count)=>{
        const before=(await api(context,'/api/v1/sessions/'+id)).value;
        await desktop.getByTestId('prompt').press(gesture);
        const completed=(await poll(()=>api(context,'/api/v1/sessions/'+id),result=>result.status===200&&result.value.state==='completed'&&result.value.cleanup_confirmed&&result.value.request_id!==before.request_id,'The sending gesture did not complete one real task')).value;
        await renderedTerminal(desktop,id,expected);
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'The real task receipt left the composer disabled');
        assert.equal(observed.requests.length,count,'One sending gesture submitted more than one mutation');
        const request=observed.requests.at(-1);
        assert.equal(request.path,'/api/v1/sessions/'+id+'/runs');assert.equal(request.body.prompt,expected);assert.equal(request.body.request_id,completed.request_id);
        const receipt=await api(context,'/api/v1/sessions/'+id+'/requests/'+completed.request_id);
        assert.equal(receipt.status,200);assert.equal(receipt.value.admitted,true);assert.equal(receipt.value.session_id,id);assert.equal(receipt.value.request_id,completed.request_id);assert.equal(receipt.value.prompt,expected);
        return completed.request_id;
      };
      try{
        await draftHome(desktop);
        const homeDraft='Keep the original English line.\n保留这段中文草稿。\nThe final line stays editable.';
        await desktop.getByTestId('prompt').fill(homeDraft);
        await desktop.locator('[data-action="suggestion"]').first().click();
        const appended=await desktop.getByTestId('prompt').inputValue();
        assert.ok(appended.startsWith(homeDraft+'\n\n')&&appended.length>homeDraft.length+2,'A home suggestion replaced or failed to append to the existing multiline draft');
        await selectConversation(desktop,id);await desktop.getByTestId('prompt').fill('Independent conversation draft.');
        await draftHome(desktop);assert.equal(await desktop.getByTestId('prompt').inputValue(),appended,'Changing conversations lost the home draft');
        await selectConversation(desktop,id);assert.equal(await desktop.getByTestId('prompt').inputValue(),'Independent conversation draft.');
        assert.equal(observed.requests.length,0,'Appending a suggestion or switching drafts created or ran a session');

        const longDraft=Array.from({length:100},(_,index)=>'Draft '+index+' · 中文 English — preserve selection and scroll.').join('\n');
        await desktop.getByTestId('prompt').fill(longDraft);
        const saved=await desktop.getByTestId('prompt').evaluate(node=>{
          node.setSelectionRange(1210,1290,'backward');node.scrollTop=Math.min(260,node.scrollHeight-node.clientHeight);
          return {value:node.value,start:node.selectionStart,end:node.selectionEnd,direction:node.selectionDirection,scrollTop:node.scrollTop};
        });
        assert.ok(saved.scrollTop>0,'The draft fixture did not exercise textarea scrolling');
        await openSettings(desktop);
        await desktop.getByTestId('send-mode').selectOption('enter');await assertDraft(saved,'Changing the send preference');
        await desktop.locator('[data-action="set-theme"][data-theme="dark"]').click();await assertDraft(saved,'Changing the theme');
        await desktop.locator('[data-action="set-language"][data-language="zh"]').click();await assertDraft(saved,'Changing the language');
        await desktop.locator('[data-action="set-language"][data-language="en"]').click();
        await desktop.locator('[data-action="set-theme"][data-theme="light"]').click();
        await byAttribute(desktop,'settings-tab','data-section','reading').click();
        await desktop.getByTestId('chat-font-size').selectOption('18');await desktop.getByTestId('code-font-size').selectOption('16');await assertDraft(saved,'Changing reading preferences');
        await desktop.getByTestId('reset-reading').click();
        await byAttribute(desktop,'settings-tab','data-section','general').click();await desktop.getByTestId('send-mode').selectOption('modifier');
        await closeModal(desktop);await assertDraft(saved,'Closing preferences');
        assert.equal(observed.requests.length,0,'Preferences submitted the unsent draft');
        await guardSending('modifier');await assertDraft(saved,'Composition and repeat guards');

        await desktop.getByTestId('prompt').fill('/chain');await desktop.getByTestId('prompt').press('End');await desktop.getByTestId('prompt').press('Enter');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain\n','Plain Enter did not insert a newline in modifier mode');
        assert.equal(observed.requests.length,0);
        const modifierReceipt=await sendOnce('Control+Enter','/chain\n',1);
        await openSettings(desktop);await desktop.getByTestId('send-mode').selectOption('enter');await closeModal(desktop);
        await desktop.getByTestId('prompt').fill('/chain');await desktop.getByTestId('prompt').press('End');await desktop.getByTestId('prompt').press('Shift+Enter');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain\n','Shift+Enter did not insert a newline in enter mode');
        await guardSending('enter');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'/chain\n','A guarded Enter changed the draft');
        const enterReceipt=await sendOnce('Enter','/chain\n',2);assert.notEqual(enterReceipt,modifierReceipt);
        const events=(await eventHistory(context,id)).events;
        assert.deepEqual(events.filter(item=>item.event.kind==='user_message').map(item=>item.event.text),['/chain\n','/chain\n'],'The two deliberate gestures did not correspond to exactly two actual user messages');
        assert.equal(observed.requests.filter(request=>/\/(?:approve|deny|cancel|resume)$/.test(request.path)).length,0);
        await openSettings(desktop);await desktop.getByTestId('send-mode').selectOption('modifier');await closeModal(desktop);
      }finally{observed.stop();}
    });
    await run('settings-and-shortcut-discovery',async()=>{
      await selectConversation(desktop,readingSession);await preferences(desktop,'en','light');
      const before=await eventHistory(context,readingSession),observed=observePosts(desktop);
      const assertFocus=async label=>{
        const focused=await desktop.evaluate(()=>{
          const node=document.activeElement,box=node?.getBoundingClientRect();
          return Boolean(node&&node!==document.body&&node.isConnected&&!node.disabled&&box?.width>0&&box?.height>0&&!node.closest('dialog:not([open])'));
        });
        assert.equal(focused,true,label+' did not restore a usable focus target');
      };
      try{
        await desktop.getByTestId('prompt').fill('Keep this draft while discovering settings and shortcuts.');
        await desktop.getByTestId('prompt').press('Control+,');
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'settings');
        for(let step=0;step<12&&!await desktop.evaluate(()=>document.activeElement?.matches('[data-testid="settings-tab"]'));step++)await desktop.keyboard.press('Tab');
        assert.equal(await desktop.evaluate(()=>document.activeElement?.matches('[data-testid="settings-tab"]')),true,'Keyboard focus could not enter the settings tabs');
        for(const [key,section] of [['Home','general'],['ArrowDown','reading'],['ArrowRight','models'],['End','about'],['ArrowLeft','models'],['ArrowUp','reading'],['Home','general']]){
          await desktop.keyboard.press(key);
          const tab=byAttribute(desktop,'settings-tab','data-section',section);
          assert.equal(await tab.getAttribute('aria-selected'),'true','The settings tab did not activate after '+key);
          assert.equal(await tab.evaluate(node=>document.activeElement===node),true,'The settings tab lost keyboard focus after '+key);
        }
        await desktop.keyboard.press('Enter');assert.equal(await byAttribute(desktop,'settings-tab','data-section','general').getAttribute('aria-selected'),'true');
        await desktop.keyboard.press('Control+k');
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'command','One command shortcut did not switch directly from settings');
        const command=desktop.locator('#command-search');await command.fill('');
        const options=desktop.locator('#command-list [role="option"]'),count=await options.count();assert.ok(count>2);
        await command.press('End');assert.equal(await command.getAttribute('aria-activedescendant'),await options.last().getAttribute('id'));
        await command.press('Home');assert.equal(await command.getAttribute('aria-activedescendant'),await options.first().getAttribute('id'));
        await command.fill('keyboard search');await command.press('Shift+Home');
        assert.equal(await command.evaluate(node=>node.selectionEnd-node.selectionStart),'keyboard search'.length,'Shift+Home no longer selects command search text');
        await command.press('Shift+End');assert.equal(await command.evaluate(node=>node.selectionStart),await command.evaluate(node=>node.selectionEnd),'Shift+End no longer extends the text selection to the end');
        await command.fill('');
        const selected=selectedSession(desktop);
        for(const guard of [{isComposing:true},{keyCode:229},{repeat:true}]){
          await command.evaluate((node,guard)=>node.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true,...guard})),guard);
          assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'command','An IME/repeat Enter executed a command');
          assert.equal(selectedSession(desktop),selected);
        }
        await command.press('Control+k');await desktop.locator('#modal').waitFor({state:'hidden'});await assertFocus('Closing the command palette');

        const tool=desktop.locator('#transcript > .tool-card').first();if(!(await tool.evaluate(node=>node.open)))await tool.locator('summary').click();
        await tool.locator('[data-action="open-tool-part"][data-part="output"]').click();
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'tool-output');
        await desktop.getByTestId('text-preview').press('Control+k');
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'command','One command shortcut did not switch directly from full text');
        await desktop.locator('#command-search').press('Escape');await desktop.locator('#modal').waitFor({state:'hidden'});await assertFocus('Leaving a modal-to-command transition');

        await desktop.keyboard.press('Control+/');
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'shortcuts');
        const search=desktop.getByTestId('shortcut-search'),rows=desktop.getByTestId('shortcut-row');
        await search.waitFor({state:'visible'});const total=await rows.count();assert.ok(total>=5,'The shortcut help is missing discoverable actions');
        const action=await rows.first().locator('strong').innerText();assert.ok(action.trim());
        await search.fill(action);assert.ok(await rows.count()>0);assert.ok((await rows.allTextContents()).some(text=>text.includes(action)),'Shortcut search did not match the action name');
        for(const key of ['Enter','Ctrl']){
          await search.fill(key);assert.ok(await rows.count()>0&&await rows.count()<=total,'Shortcut search did not match the key name '+key);
        }
        await search.fill('NO_SHORTCUT_MATCH_73051');assert.equal(await rows.count(),0);
        await desktop.getByTestId('shortcut-empty').waitFor({state:'visible'});assert.ok((await desktop.getByTestId('shortcut-empty').innerText()).trim().length>0,'The empty shortcut search has no visible feedback');
        await search.fill('');assert.equal(await rows.count(),total);
        await search.press('Tab');assert.equal(await desktop.evaluate(()=>document.activeElement?.id),'shortcut-results','Shortcut results cannot receive keyboard focus');
        await desktop.keyboard.press('PageDown');await poll(()=>desktop.locator('#shortcut-results').evaluate(node=>node.scrollTop),top=>top>0,'Keyboard scrolling did not reach the lower shortcut groups');
        await desktop.keyboard.press('Escape');await desktop.locator('#modal').waitFor({state:'hidden'});
        await desktop.keyboard.press('Control+/');await search.waitFor({state:'visible'});
        assert.equal(await desktop.locator('#shortcut-results').evaluate(node=>node.scrollTop),0,'Reopening shortcut help did not start at the first group');
        await assertLayout(desktop);
        await search.press('Escape');await desktop.locator('#modal').waitFor({state:'hidden'});await assertFocus('Closing shortcut help');
        await openSettings(desktop);await desktop.getByTestId('open-shortcuts').click();
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'shortcuts');await closeModal(desktop);await assertFocus('Closing help opened from settings');
        assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft while discovering settings and shortcuts.');
        assert.equal(observed.requests.length,0,'Discovering or navigating shortcuts executed a task or approval');
        assert.equal((await eventHistory(context,readingSession)).next_cursor,before.next_cursor,'Shortcut discovery changed the real conversation history');
      }finally{observed.stop();}
    });
    await run('reading-preferences-and-layout',async()=>{
      await selectConversation(desktop,readingSession);await preferences(desktop,'en','light');
      const observed=observePosts(desktop),phoneObserved=observePosts(mobile),before=await eventHistory(context,readingSession);
      const font=locator=>locator.evaluate(node=>parseFloat(getComputedStyle(node).fontSize));
      const assertFonts=async(chat,code)=>{
        assert.equal(await font(desktop.locator('#transcript .message.assistant .message-body').first()),chat,'The message reading size was not applied');
        assert.equal(await font(desktop.locator('#transcript .message.assistant .code-block code').first()),code,'The Markdown code size was not applied');
        assert.equal(await font(desktop.locator('#transcript .tool-output pre').first()),code,'The tool log size was not applied');
      };
      try{
        const composerSize=await font(desktop.getByTestId('prompt'));
        const anchor=desktop.locator('#transcript > .message.assistant').filter({hasText:'Review paragraph 1.'}).first(),anchorKey=await anchor.getAttribute('data-card-key');assert.ok(anchorKey);
        await anchor.evaluate(node=>{
          const box=document.querySelector('#conversation'),rect=node.getBoundingClientRect();
          box.scrollTop+=rect.top-box.getBoundingClientRect().top+Math.min(1000,rect.height/3);
        });
        const visibleCard=()=>desktop.evaluate(()=>{
          const box=document.querySelector('#conversation').getBoundingClientRect();
          return [...document.querySelectorAll('#transcript > [data-card-key]')].find(node=>{const rect=node.getBoundingClientRect();return rect.bottom>box.top+2&&rect.top<box.bottom;})?.dataset.cardKey;
        });
        assert.equal(await visibleCard(),anchorKey,'The reading fixture did not establish the expected message anchor');
        await openSettings(desktop,'reading');
        await desktop.getByTestId('chat-font-size').selectOption('18');await desktop.getByTestId('code-font-size').selectOption('16');
        assert.equal(await font(desktop.getByTestId('reading-preview')),18);assert.equal(await font(desktop.getByTestId('reading-code-preview')),16);
        await assertFonts(18,16);assert.equal(await font(desktop.getByTestId('prompt')),composerSize,'Reading preferences scaled the composer input');
        await screenshot(desktop,'ex-agent-desktop-settings-reading-en-light.png','en','light');
        await closeModal(desktop);
        await poll(visibleCard,key=>key===anchorKey,'Changing reading sizes moved away from the current message');
        if(!(await desktop.locator('#inspector').isVisible()))await desktop.getByTestId('toggle-inspector').click();
        await desktop.locator('[data-action="inspector-tab"][data-tab="results"]').click();await desktop.getByTestId('current-run-answer').waitFor({state:'visible'});
        assert.equal(await font(desktop.getByTestId('current-run-answer')),18,'The result body ignored the reading preference');
        const tool=desktop.locator('#transcript > .tool-card').first();if(!(await tool.evaluate(node=>node.open)))await tool.locator('summary').click();
        await tool.locator('[data-action="open-tool-part"][data-part="output"]').click();
        assert.equal(await font(desktop.getByTestId('text-preview')),16,'The full-text reader ignored the code preference');await closeModal(desktop);
        await selectConversation(desktop,codingSession);if(!(await desktop.locator('#inspector').isVisible()))await desktop.getByTestId('toggle-inspector').click();
        await desktop.locator('[data-action="inspector-tab"][data-tab="changes"]').click();await desktop.getByTestId('change-diff').waitFor({state:'visible'});
        assert.equal(await font(desktop.getByTestId('change-diff')),16,'The actual tool-produced diff ignored the code preference');
        await selectConversation(desktop,readingSession);
        await openSettings(desktop);await desktop.getByTestId('send-mode').selectOption('enter');await closeModal(desktop);
        await preferences(desktop,'zh','dark');await preferences(desktop,'en','light');await assertFonts(18,16);
        await desktop.reload({waitUntil:'domcontentloaded'});
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'Reloading reading preferences left the composer unavailable');
        await desktop.locator('#transcript .message.assistant .code-block code').first().waitFor({state:'attached'});await assertFonts(18,16);
        await openSettings(desktop,'reading');assert.equal(await desktop.getByTestId('chat-font-size').inputValue(),'18');assert.equal(await desktop.getByTestId('code-font-size').inputValue(),'16');
        await desktop.getByTestId('reset-reading').click();assert.equal(await desktop.getByTestId('chat-font-size').inputValue(),'14');assert.equal(await desktop.getByTestId('code-font-size').inputValue(),'12');
        await byAttribute(desktop,'settings-tab','data-section','general').click();assert.equal(await desktop.getByTestId('send-mode').inputValue(),'enter','Resetting reading sizes changed the send preference');
        assert.equal(await desktop.locator('[data-action="set-language"][data-language="en"]').getAttribute('aria-pressed'),'true');assert.equal(await desktop.locator('[data-action="set-theme"][data-theme="light"]').getAttribute('aria-pressed'),'true');
        await desktop.getByTestId('send-mode').selectOption('modifier');await closeModal(desktop);await assertFonts(14,12);
        assert.equal(await font(desktop.getByTestId('prompt')),composerSize);

        await selectConversation(mobile,readingSession);await mobile.getByTestId('mobile-conversation').click();await preferences(mobile,'zh','light');
        const phoneDraft='保留手机短屏草稿。\nKeep the phone draft while changing preferences.';
        for(const viewport of [{width:320,height:568},{width:320,height:448}]){
          await mobile.setViewportSize(viewport);await mobile.getByTestId('prompt').fill(phoneDraft);
          const phoneComposerSize=await font(mobile.getByTestId('prompt'));assert.ok(phoneComposerSize>=16,'Phone input text is smaller than 16px');
          await assertLayout(mobile,{composer:true});await openSettings(mobile);
          await assertReachable(mobile,mobile.getByTestId('send-mode'),'Short phone send preference');await mobile.getByTestId('send-mode').selectOption('enter');
          const activeChoice=await mobile.getByTestId('send-mode').evaluate(node=>{const box=node.getBoundingClientRect(),pane=node.closest('.settings-pane').getBoundingClientRect();return {top:box.top,bottom:box.bottom,paneTop:pane.top,paneBottom:pane.bottom};});
          assert.ok(activeChoice.top>=activeChoice.paneTop-1&&activeChoice.bottom<=activeChoice.paneBottom+1,'Changing the phone send mode clipped its active choice behind the footer');
          await assertLayout(mobile);if(viewport.height===568)await screenshot(mobile,'ex-agent-mobile-input-preferences-zh-light.png','zh','light');
          await byAttribute(mobile,'settings-tab','data-section','reading').click();
          for(const testId of ['chat-font-size','code-font-size','reset-reading'])await assertReachable(mobile,mobile.getByTestId(testId),'Short phone '+testId);
          await mobile.getByTestId('chat-font-size').selectOption('18');await mobile.getByTestId('code-font-size').selectOption('16');
          await assertLayout(mobile);assert.equal(await font(mobile.getByTestId('prompt')),phoneComposerSize,'Phone reading sizes scaled the input');
          await assertReachable(mobile,mobile.locator('#modal .modal-header [data-action="close-modal"]'),'Short phone settings close');await closeModal(mobile);
          await openSettings(mobile);await assertReachable(mobile,mobile.getByTestId('open-shortcuts'),'Short phone shortcut help');await mobile.getByTestId('open-shortcuts').click();
          await assertReachable(mobile,mobile.getByTestId('shortcut-search'),'Short phone shortcut search');await mobile.getByTestId('shortcut-search').fill('Enter');
          assert.ok(await mobile.getByTestId('shortcut-row').count()>0);await assertLayout(mobile);
          await assertReachable(mobile,mobile.locator('#modal .modal-header [data-action="close-modal"]'),'Short phone help close');await closeModal(mobile);
          assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);await assertLayout(mobile,{composer:true});
          await assertReachable(mobile,mobile.getByTestId('send-task'),'Short phone send button');
        }
        await mobile.setViewportSize({width:390,height:844});await openSettings(mobile,'reading');await mobile.getByTestId('reset-reading').click();
        await byAttribute(mobile,'settings-tab','data-section','general').click();await mobile.getByTestId('send-mode').selectOption('modifier');await closeModal(mobile);
        assert.equal(observed.requests.length,0,'Changing reading or display preferences executed a task/mutation');assert.equal(phoneObserved.requests.length,0);
        assert.equal((await eventHistory(context,readingSession)).next_cursor,before.next_cursor,'Reading preferences changed the actual event history');
      }finally{observed.stop();phoneObserved.stop();}
    });
    await run('parallel-task-center',async()=>{
      await preferences(desktop,'en','light');
      const first=await createConversation(desktop,'fixture','coding','workspace:'+workspacePath);
      const second=await createConversation(desktop,'fixture','coding','workspace:'+secondWorkspacePath);
      const observed=observePosts(desktop),phoneObserved=observePosts(mobile);
      const boardRow=(page,id)=>byAttribute(page,'task-board-row','data-session',id);
      const openBoard=async page=>{
        if((await page.viewportSize()).width<=760&&!(await page.locator('.shell').evaluate(node=>node.classList.contains('navigation-open'))))await page.getByTestId('open-navigation').click();
        if((await page.viewportSize()).width>760&&!(await page.getByTestId('task-board-trigger').isVisible()))await page.getByTestId('toggle-navigation').click();
        await page.getByTestId('task-board-trigger').click();
        await page.getByTestId('task-board-list').waitFor({state:'visible'});
        await page.getByTestId('refresh-task-board').click();
      };
      const firstDraft='Keep the first independent follow-up draft.';
      const secondDraft='Keep the second independent follow-up draft.';
      try{
        await selectConversation(desktop,first);
        await prompt(desktop,first,parallelPrompts[0],'running');
        await poll(()=>parallelControls.has(parallelPrompts[0]),Boolean,'First controlled model response not opened');
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'First running session left draft disabled');
        await desktop.getByTestId('prompt').fill(firstDraft);
        await selectConversation(desktop,second);
        await prompt(desktop,second,parallelPrompts[1],'running');
        await poll(()=>parallelControls.has(parallelPrompts[1]),Boolean,'Second controlled model response not opened');
        await poll(()=>desktop.getByTestId('prompt').isEnabled(),Boolean,'Second running session left draft disabled');
        await desktop.getByTestId('prompt').fill(secondDraft);
        const both=await Promise.all([first,second].map(id=>api(context,'/api/v1/sessions/'+id)));
        assert.ok(both.every(result=>result.status===200&&result.value.state==='running'),'Expected two independently admitted, simultaneously running tasks');
        await openBoard(desktop);
        await poll(async()=>[await boardRow(desktop,first).getAttribute('data-status'),await boardRow(desktop,second).getAttribute('data-status')],states=>states.every(s=>s==='running'),'Both running tasks missing from task center');
        await desktop.getByTestId('task-board-filter').selectOption('running');
        await desktop.getByTestId('task-board-environment').selectOption('workspace:'+workspacePath);
        await boardRow(desktop,first).waitFor({state:'visible'});
        assert.equal(await boardRow(desktop,second).count(),0,'Workspace filter mixed two workspaces');
        await desktop.getByTestId('task-board-environment').selectOption('');
        await boardRow(desktop,second).waitFor({state:'visible'});
        await assertLayout(desktop);
        await screenshot(desktop,'ex-agent-desktop-task-center-en-light.png','en','light');
        await boardRow(desktop,first).click();
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,first);
        assert.equal(await desktop.getByTestId('prompt').inputValue(),firstDraft);
        assert.equal((await api(context,'/api/v1/sessions/'+second)).value.state,'running','Switching conversations stopped the other task');
        await openBoard(desktop);await boardRow(desktop,second).click();
        await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,second);
        assert.equal(await desktop.getByTestId('prompt').inputValue(),secondDraft);
        await mobile.setViewportSize({width:320,height:568});
        await openBoard(mobile);
        await boardRow(mobile,first).waitFor({state:'visible'});
        await assertReachable(mobile,mobile.getByTestId('task-board-filter'),'Phone task status filter');
        await assertReachable(mobile,mobile.getByTestId('task-board-environment'),'Phone workspace filter');
        await assertReachable(mobile,boardRow(mobile,second),'Phone parallel task');
        await boardRow(mobile,second).click();
        await mobile.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,second);
        await mobile.setViewportSize({width:390,height:844});
        assert.equal(phoneObserved.requests.length,0,'Phone task navigation made a mutation');
        assert.equal(observed.requests.length,2,'Task center navigation made an extra mutation');
        assert.deepEqual(observed.requests.map(r=>r.path).sort(),[first,second].map(id=>'/api/v1/sessions/'+id+'/runs').sort());
        for(const control of parallelControls.values())control.finish();
        for(const [id,text] of [[first,parallelPrompts[0]],[second,parallelPrompts[1]]]){
          const completed=(await poll(()=>api(context,'/api/v1/sessions/'+id),r=>r.status===200&&r.value.state==='completed'&&r.value.cleanup_confirmed,'Parallel task did not complete')).value;
          assert.ok(completed.report.final_answer.includes(text));
          const history=await eventHistory(context,id);
          assert.deepEqual(history.events.filter(e=>e.event.kind==='user_message').map(e=>e.event.text),[text]);
        }
      }finally{for(const control of parallelControls.values())control.finish();observed.stop();phoneObserved.stop();}
    });
    await run('model-context-usage',async()=>{
      await preferences(desktop,'en','light');
      const catalog=(await api(context,'/api/v1/catalog')).value;
      assert.deepEqual(catalog.connections.filter(c=>c.id.startsWith('reason-')).map(c=>({id:c.id,effort:c.reasoning_effort})).sort((a,b)=>a.id.localeCompare(b.id)),[{id:'reason-high',effort:'high'},{id:'reason-low',effort:'low'}]);
      const low=await createConversation(desktop,'reason-low','basic');
      assert.match(await desktop.getByTestId('effort-control').innerText(),/Low/);
      const first=await prompt(desktop,low,'Test the low reasoning preset.');
      assert.equal(first.state,'completed');
      assert.equal(responsesRequests.at(-1).effort,'low');
      const draft='Keep this draft when creating a high-effort session.';
      await desktop.getByTestId('prompt').fill(draft);
      const observed=observePosts(desktop);
      try{
        await desktop.getByTestId('effort-control').click();
        assert.equal(await desktop.locator('#modal').getAttribute('data-kind'),'composer-picker');
        await choice(desktop,'reason-high').click();
        await desktop.getByTestId('session-model').waitFor({state:'visible'});
        assert.equal(await desktop.getByTestId('session-model').inputValue(),'reason-high');
        assert.ok((await desktop.getByTestId('task-preview').innerText()).includes(draft));
        assert.equal(observed.requests.length,0,'Selecting an effort mutated the existing conversation');
        await desktop.getByTestId('create-session').click();
        const high=await createdSession(desktop,low);
        assert.equal((await sessionConfig(context,low)).connection,'reason-low');
        assert.equal((await sessionConfig(context,high)).connection,'reason-high');
        await poll(()=>desktop.getByTestId('prompt').inputValue(),value=>value===draft,'Inherited draft was not retained');
        const result=await prompt(desktop,high,'Test the high reasoning preset.');
        assert.equal(responsesRequests.at(-1).effort,'high');
        const history=await eventHistory(context,high),plan=history.events.filter(e=>e.event.kind==='context_prepared').at(-1).event;
        assert.equal(plan.planning_window_tokens,4000000);assert.equal(plan.reserved_output_tokens,1024);
        assert.equal(plan.estimate.source,'estimated');assert.equal(result.report.stats.reported_total_tokens,168);
        await desktop.getByTestId('usage-control').click();
        const summary=desktop.locator('#modal').getByTestId('run-usage-summary');
        await summary.waitFor({state:'visible'});
        assert.equal(await summary.getByTestId('latest-input-tokens').innerText(),'123');
        assert.equal(await summary.getByTestId('latest-output-tokens').innerText(),'45');
        assert.equal(await summary.getByTestId('latest-total-tokens').innerText(),'168');
        assert.equal(await summary.getByTestId('run-total-tokens').innerText(),'168');
        assert.equal(await summary.getByTestId('planning-window').innerText(),'4,000,000');
        assert.ok((await summary.getByTestId('planning-percent').innerText()).endsWith('%'));
        const meter=summary.getByTestId('planning-meter');
        assert.equal(await meter.count(),1);
        assert.equal(await meter.evaluate(node=>node.tagName),'METER');
        const measured=await meter.evaluate(node=>({value:node.value,max:node.max,style:node.getAttribute('style'),width:node.getBoundingClientRect().width}));
        assert.equal(measured.max,100);
        assert.ok(Math.abs(measured.value-100*plan.estimate.tokens/(plan.planning_window_tokens-plan.reserved_output_tokens))<1e-8);
        assert.equal(measured.style,null,'Planning meter must work without an inline style or relaxed CSP');
        assert.ok(measured.width>0);

        await assertLayout(desktop);
        await screenshot(desktop,'ex-agent-desktop-model-context-usage-en-light.png','en','light');
        await closeModal(desktop);
        await selectConversation(mobile,high);await mobile.getByTestId('mobile-conversation').click();await preferences(mobile,'en','light');
        await mobile.setViewportSize({width:320,height:568});
        await assertReachable(mobile,mobile.getByTestId('usage-control'),'Phone context usage');
        await mobile.getByTestId('usage-control').click();
        await assertLayout(mobile);
        await assertReachable(mobile,mobile.locator('#modal .modal-header [data-action="close-modal"]'),'Phone close usage');
        await closeModal(mobile);await mobile.setViewportSize({width:390,height:844});
        assert.equal(observed.requests.filter(r=>r.path.endsWith('/runs')).length,1,'Read-only usage generated another task');
        await selectConversation(desktop,low);
        assert.equal(await desktop.getByTestId('prompt').inputValue(),draft);
      }finally{observed.stop();}
    });
    await run('adaptive-navigation',async()=>{
      await preferences(desktop,'en','light');await selectConversation(desktop,mainSession);
      const observed=observePosts(desktop),phoneObserved=observePosts(mobile);
      const draft='Keep the narrow-window draft across detail navigation.';
      const route=async(page,view)=>{
        await page.waitForFunction(({id,view})=>{
          const p=new URLSearchParams(location.hash.slice(1));
          return p.get('session')===id&&(p.get('view')??'conversation')===view;
        },{id:mainSession,view});
      };
      try{
        if(!(await desktop.locator('#session-search').isVisible()))await desktop.getByTestId('toggle-navigation').click();
        await desktop.getByTestId('prompt').fill(draft);
        await desktop.setViewportSize({width:820,height:580});
        await desktop.locator('#inspector').waitFor({state:'hidden'});
        await assertLayout(desktop,{composer:true});
        await desktop.getByTestId('toggle-inspector').click();
        await desktop.locator('.workspace.compact-detail').waitFor({state:'visible'});
        await desktop.getByTestId('prompt').waitFor({state:'hidden'});
        assert.equal(await desktop.getByTestId('resize-inspector').isVisible(),false);
        await desktop.locator('[data-action="inspector-tab"][data-tab="details"]').click();
        await route(desktop,'details');
        await desktop.locator('[data-action="inspector-tab"][data-tab="activity"]').click();
        await route(desktop,'activity');
        await desktop.evaluate(()=>history.back());await route(desktop,'details');
        await desktop.waitForFunction(()=>document.querySelector('[data-action="inspector-tab"][data-tab="details"]').getAttribute('aria-pressed')==='true');
        await desktop.evaluate(()=>history.forward());await route(desktop,'activity');
        await desktop.waitForFunction(()=>document.querySelector('[data-action="inspector-tab"][data-tab="activity"]').getAttribute('aria-pressed')==='true');
        await assertLayout(desktop);
        await screenshot(desktop,'ex-agent-desktop-narrow-detail-en-light.png','en','light');
        await desktop.reload({waitUntil:'domcontentloaded'});
        await desktop.locator('.workspace.compact-detail').waitFor({state:'visible'});await route(desktop,'activity');
        await desktop.waitForFunction(()=>document.querySelector('[data-action="inspector-tab"][data-tab="activity"]').getAttribute('aria-pressed')==='true');
        await desktop.getByTestId('toggle-inspector').click();await route(desktop,'conversation');
        await poll(()=>desktop.getByTestId('prompt').inputValue(),value=>value===draft,'Narrow detail navigation lost draft');
        await desktop.setViewportSize({width:1440,height:1000});
        await desktop.getByTestId('toggle-inspector').click();
        await desktop.locator('.workspace.inspector-open').waitFor({state:'visible'});
        await desktop.getByTestId('prompt').waitFor({state:'visible'});
        await assertLayout(desktop,{composer:true});
        await desktop.getByTestId('toggle-inspector').click();

        await mobile.setViewportSize({width:390,height:844});
        await selectConversation(mobile,mainSession);await mobile.getByTestId('mobile-conversation').click();
        await preferences(mobile,'en','light');
        const phoneDraft='Keep the phone draft when viewing details and returning.';
        await mobile.getByTestId('prompt').fill(phoneDraft);
        await mobile.getByTestId('mobile-results').click();await route(mobile,'results');
        await mobile.locator('[data-action="inspector-tab"][data-tab="details"]').click();await route(mobile,'details');
        assert.equal(await mobile.locator('.workspace.mobile-detail').isVisible(),true);
        assert.equal(await mobile.getByTestId('mobile-results').getAttribute('aria-current'),'page');
        await mobile.evaluate(()=>history.back());await route(mobile,'results');
        await mobile.waitForFunction(()=>document.querySelector('[data-action="inspector-tab"][data-tab="results"]').getAttribute('aria-pressed')==='true');
        await mobile.evaluate(()=>history.forward());await route(mobile,'details');
        await mobile.waitForFunction(()=>document.querySelector('[data-action="inspector-tab"][data-tab="details"]').getAttribute('aria-pressed')==='true');
        await mobile.getByTestId('mobile-conversation').click();await route(mobile,'conversation');
        assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);
        await mobile.getByTestId('open-navigation').click();
        assert.deepEqual(await mobile.evaluate(()=>({main:document.querySelector('.main').inert,sidebar:document.querySelector('.sidebar').inert,focus:document.activeElement.id})),{main:true,sidebar:false,focus:'session-navigation'});
        await mobile.keyboard.press('Escape');
        await mobile.waitForFunction(()=>!document.querySelector('.shell').classList.contains('navigation-open'));
        assert.deepEqual(await mobile.evaluate(()=>({main:document.querySelector('.main').inert,sidebar:document.querySelector('.sidebar').inert})),{main:false,sidebar:true});
        await mobile.getByTestId('prompt').focus();
        // Chromium's synthetic visual-viewport reduction exercises the same
        // layout event used when a platform keyboard reduces the visible area.
        // This is not a claim of a physical keyboard/device test.
        await mobile.evaluate(()=>{
          Object.defineProperty(window.visualViewport,'height',{configurable:true,value:480});
          window.visualViewport.dispatchEvent(new Event('resize'));
        });
        try{
          await mobile.waitForFunction(()=>document.documentElement.classList.contains('keyboard-viewport'));
          assert.equal(await mobile.locator('.mobile-navigation').isVisible(),false);
          const bounds=await mobile.getByTestId('send-task').boundingBox();
          assert.ok(bounds&&bounds.y+bounds.height<=481,'Send control extends below the reduced visual viewport');
          assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);
        }finally{
          await mobile.evaluate(()=>{delete window.visualViewport.height;window.visualViewport.dispatchEvent(new Event('resize'));});
        }
        await mobile.locator('.mobile-navigation').waitFor({state:'visible'});
        const previousHash=await mobile.evaluate(()=>location.hash);
        // The skip link must focus the transcript, not navigate away from its session.
        await mobile.locator('.skip-link').evaluate(node=>node.click());
        assert.equal(await mobile.evaluate(()=>location.hash),previousHash);
        assert.equal(await mobile.getByTestId('prompt').inputValue(),phoneDraft);
        assert.equal(observed.requests.length,0);assert.equal(phoneObserved.requests.length,0);
      }finally{observed.stop();phoneObserved.stop();await desktop.setViewportSize({width:1440,height:1000});await mobile.setViewportSize({width:390,height:844});}
    });
    await run('mobile-and-keyboard-layout',async()=>{
      await selectConversation(desktop,mainSession);await desktop.getByTestId('prompt').fill('Keep this draft while navigating');
      await desktop.getByTestId('toggle-navigation').click();
      await desktop.locator('#session-search').waitFor({state:'hidden'});
      assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft while navigating');
      await assertLayout(desktop,{composer:true});
      await desktop.getByTestId('toggle-navigation').click();
      await desktop.locator('#session-search').waitFor({state:'visible'});
      if(!(await desktop.locator('#inspector').isVisible()))await desktop.getByTestId('toggle-inspector').click();
      await desktop.getByTestId('focus-conversation').click();
      assert.equal(await desktop.getByTestId('focus-conversation').getAttribute('aria-pressed'),'true');
      await desktop.locator('#session-search').waitFor({state:'hidden'});await desktop.locator('#inspector').waitFor({state:'hidden'});
      assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft while navigating');
      await assertLayout(desktop,{composer:true});
      await desktop.getByTestId('focus-conversation').click();
      await desktop.locator('#session-search').waitFor({state:'visible'});await desktop.locator('#inspector').waitFor({state:'visible'});
      const resizer=desktop.getByTestId('resize-inspector');
      assert.equal(await resizer.getAttribute('role'),'separator');
      const beforeWidth=await desktop.locator('#inspector').evaluate(node=>node.getBoundingClientRect().width);
      await resizer.focus();await resizer.press('ArrowLeft');await resizer.press('ArrowLeft');
      await poll(()=>desktop.locator('#inspector').evaluate(node=>node.getBoundingClientRect().width),width=>width>beforeWidth,'Keyboard resizing did not enlarge the detail pane');
      await resizer.press('ArrowRight');await resizer.press('ArrowRight');
      await assertLayout(desktop,{composer:true});
      await desktop.getByTestId('prompt').press('Control+k');
      await desktop.locator('#command-search').fill(codingSession);
      await desktop.locator('#command-search').press('ArrowDown');await desktop.locator('#command-search').press('Enter');
      await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,codingSession);
      await desktop.getByTestId('prompt').press('Control+k');await desktop.locator('#command-search').fill('Review workspace');await desktop.locator('#command-search').press('Enter');
      await desktop.waitForFunction(id=>new URLSearchParams(location.hash.slice(1)).get('session')===id,mainSession);
      assert.equal(await desktop.getByTestId('prompt').inputValue(),'Keep this draft while navigating');
      await preferences(desktop,'zh','dark');await assertLayout(desktop,{composer:true});
      await selectConversation(mobile,mainSession);
      await mobile.waitForFunction(()=>document.querySelector('[data-testid="transcript"]').textContent.includes('/recover'));
      await assertLayout(mobile,{composer:true});
      await mobile.getByTestId('mobile-sessions').click();
      await assertLayout(mobile);
      await selectConversation(mobile,mainSession);
      await mobile.getByTestId('mobile-activity').click();await mobile.locator('.activity-item').first().waitFor({state:'visible'});
      await mobile.getByTestId('mobile-results').click();await mobile.locator('#inspector-content').waitFor({state:'visible'});
      await mobile.getByTestId('mobile-conversation').click();
      await preferences(mobile,'en','dark');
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
      await openSettings(mobile,'about');await mobile.locator('#modal a[href="https://github.com/xzcode/ex-agent"]').click();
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
      while(await desktop.locator('[data-action="load-more"]').isVisible()) {await desktop.locator('[data-action="load-more"]').click();await poll(()=>desktop.evaluate(()=>{const button=document.querySelector('[data-action="load-more"]');return button?button.disabled:false;}),value=>value===false,'Session page did not finish');}
      await desktop.locator('[data-testid="session-item"][data-session="'+tail+'"]').waitFor({state:'visible'});
      const metadata=(await api(other.context(),'/api/v1/sessions/'+tail+'/metadata')).value;
      assert.equal((await api(other.context(),'/api/v1/sessions/'+tail+'/metadata',{method:'POST',body:{title:'Updated on the second device',archived:false,expected_revision:metadata.revision}})).status,200);
      await desktop.locator('#connection-badge').click();
      await desktop.locator('[data-testid="session-item"][data-session="'+tail+'"]').filter({hasText:'Updated on the second device'}).waitFor({state:'visible'});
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
    assert.equal(report.screenshots.length,12,'The acceptance report must contain exactly 12 original screenshots');
    report.result='passed';report.completed_at=new Date().toISOString();
    await writeReport();console.log('PASS all '+report.cases.length+' real-service browser cases; '+report.screenshots.length+' original screenshots');
  } catch(error) {
    report.result='failed';report.error=cleanError(error);report.service_diagnostic=redact(serviceLog).slice(-4000);report.worker_diagnostic=redact(workerLog).slice(-4000);report.completed_at=new Date().toISOString();
    await writeReport();console.error(cleanError(error));process.exitCode=1;
  } finally {
    if(browser)await browser.close().catch(()=>{});
    for(const child of [service,worker])if(child&&child.pid&&child.exitCode===null){
      child.kill('SIGINT');
      await Promise.race([once(child,'exit').catch(()=>{}),new Promise(resolve=>setTimeout(resolve,5000))]);
      if(child.exitCode===null)child.kill('SIGKILL');
    }
    if(fixture)await new Promise(resolve=>fixture.close(resolve));
    await fs.rm(temp,{recursive:true,force:true});
  }
}
await main();
