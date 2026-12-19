import test from 'node:test';
import assert from 'node:assert/strict';
import { safeId, utf8Length, escapeHtml, sessionTitle, filterSessions, validateEventPage, receiptMatches, projectEvents, parseRoute, recordObject, isPreAdmissionRefusal } from '../domain.js';
import { markdown } from '../markdown.js';
import { messages } from '../i18n.js';

const envelope = (sequence, event, overrides={}) => ({ version:2, session_id:'session-a', run_id:1, turn_id:1, step:0, attempt:1, sequence, event, ...overrides });
const page = events => ({events,next_cursor:events.at(-1)?.sequence??0,has_more:false});

test('event cursor accepts only continuous events from the selected session and version', () => {
  assert.equal(validateEventPage(page([envelope(8,{kind:'run_started'}),envelope(9,{kind:'user_message',text:'hello'})]),'session-a',7),9);
  for (const event of [envelope(9,{kind:'run_started'}),envelope(8,{kind:'run_started'},{session_id:'session-b'}),envelope(8,{kind:'run_started'},{version:3})]) {
    assert.throws(()=>validateEventPage(page([event]),'session-a',7));
  }
});

test('event cursor rejects mismatched high-water marks and unproductive continuation pages', () => {
  assert.throws(()=>validateEventPage({events:[envelope(1,{kind:'run_started'})],next_cursor:100,has_more:false},'session-a',0));
  assert.throws(()=>validateEventPage({events:[],next_cursor:7,has_more:true},'session-a',7));
  assert.equal(validateEventPage({events:[],next_cursor:7,has_more:false},'session-a',7),7);
});

test('event cursor refuses unsafe JavaScript integer sequences', () => {
  assert.throws(()=>validateEventPage({events:[envelope(Number.MAX_SAFE_INTEGER+1,{kind:'run_started'})],next_cursor:Number.MAX_SAFE_INTEGER+1,has_more:false},'session-a',Number.MAX_SAFE_INTEGER));
});

test('read-only receipt matching requires exact immutable identity and prompt', () => {
  const submission={sessionId:'session-a',requestId:'run-1',prompt:'请检查\n文件，不要重复执行。'};
  const receipt={session_id:'session-a',request_id:'run-1',prompt:submission.prompt,admitted:true};
  assert.equal(receiptMatches(receipt,submission),true);
  for(const changed of [{session_id:'session-b'},{request_id:'run-2'},{prompt:submission.prompt+' '},{admitted:false}]) {
    assert.equal(receiptMatches({...receipt,...changed},submission),false);
  }
  assert.equal(receiptMatches(null,submission),false);
});

test('canonical model turn replaces visible stream and never renders provider replay', () => {
  const events=[
    envelope(1,{kind:'user_message',text:'Hello'}),
    envelope(2,{kind:'model',event:{kind:'text_delta',text:'part'}}),
    envelope(3,{kind:'model',event:{kind:'text_delta',text:'ial'}}),
    envelope(4,{kind:'model_turn_received',turn:{text:'Complete answer',calls:[],replay:{payload:'PRIVATE_PROVIDER_REPLAY'}}}),
  ];
  const cards=projectEvents(events);
  assert.deepEqual(cards.map(c=>[c.kind,c.text]),[['user','Hello'],['assistant','Complete answer']]);
  assert.equal(cards[1].streaming,false);
  assert.ok(!JSON.stringify(cards).includes('PRIVATE_PROVIDER_REPLAY'));
});

test('model steps in one user turn keep their text, streaming state and tool order', () => {
  const events=[
    envelope(1,{kind:'user_message',text:'Review the file'}),
    envelope(2,{kind:'model',event:{kind:'text_delta',text:'I will read it.'}},{step:1,attempt:1}),
    envelope(3,{kind:'model_turn_received',turn:{text:'I will read it.',calls:[{id:'read-1',name:'read',arguments:'{}'}]}},{step:1,attempt:1}),
    envelope(4,{kind:'tool_started',call_id:'read-1',name:'read'},{step:1,attempt:1}),
    envelope(5,{kind:'tool_finished',result:{call_id:'read-1',name:'read',is_error:false,output:'Contents'}},{step:1,attempt:1}),
    envelope(6,{kind:'model',event:{kind:'text_delta',text:'The review'}},{step:2,attempt:2}),
    envelope(7,{kind:'model',event:{kind:'text_delta',text:' is complete.'}},{step:2,attempt:2}),
  ];
  const streaming=projectEvents(events);
  assert.deepEqual(streaming.map(c=>c.kind),['user','assistant','tool','assistant']);
  assert.equal(streaming[1].text,'I will read it.');
  assert.equal(streaming[1].streaming,false);
  assert.equal(streaming[3].text,'The review is complete.');
  assert.equal(streaming[3].streaming,true);
  const final=projectEvents([...events,envelope(8,{kind:'model_turn_received',turn:{text:'Reviewed successfully.',calls:[]}},{step:2,attempt:2})]);
  assert.deepEqual(final.filter(c=>c.kind==='assistant').map(c=>c.text),['I will read it.','Reviewed successfully.']);
  assert.equal(final.at(-1).streaming,false);
});

test('a retry never joins text from a failed stream to the next attempt', () => {
  const cards=projectEvents([
    envelope(1,{kind:'model',event:{kind:'text_delta',text:'Interrupted partial answer'}},{step:1,attempt:1}),
    envelope(2,{kind:'model_failed',error:{message:'Connection interrupted'}},{step:1,attempt:1}),
    envelope(3,{kind:'retry_waiting',delay_ms:100},{step:1,attempt:1}),
    envelope(4,{kind:'model',event:{kind:'text_delta',text:'New answer'}},{step:1,attempt:2}),
    envelope(5,{kind:'model_turn_received',turn:{text:'New answer completed.',calls:[]}},{step:1,attempt:2}),
  ]);
  assert.deepEqual(cards.map(c=>[c.kind,c.text]),[
    ['assistant','Interrupted partial answer'],
    ['notice','Connection interrupted'],
    ['assistant','New answer completed.'],
  ]);
  assert.equal(cards[0].streaming,false);
  assert.equal(cards[2].streaming,false);
});

test('tool IDs are scoped to their run and retain actual error outcomes', () => {
  const events=[
    envelope(1,{kind:'tool_started',call_id:'call-1',name:'write'}),
    envelope(2,{kind:'tool_finished',result:{call_id:'call-1',name:'write',is_error:true,output:{error:'denied'}}}),
    envelope(3,{kind:'tool_started',call_id:'call-1',name:'write'},{run_id:2}),
    envelope(4,{kind:'tool_finished',result:{call_id:'call-1',name:'write',is_error:false,output:{ok:true}}},{run_id:2}),
  ];
  const cards=projectEvents(events);
  assert.equal(cards.length,2);
  assert.equal(cards[0].status,'error');
  assert.equal(cards[1].status,'completed');
  assert.deepEqual(cards[0].output,{error:'denied'});
});

test('unknown tool outcomes remain distinct from completed results', () => {
  const cards=projectEvents([envelope(1,{kind:'tool_started',call_id:'call-1',name:'write'}),envelope(2,{kind:'tool_unknown',call_id:'call-1'})]);
  assert.equal(cards[0].status,'unknown');
  assert.equal(cards[0].output,undefined);
});

test('Markdown escapes HTML and fenced source instead of executing it', () => {
  const output=markdown('<script>alert(1)</script>\n\n```html\n<img src=x onerror=alert(1)>\n```');
  assert.ok(!output.includes('<script>'));
  assert.ok(!output.includes('<img '));
  assert.ok(output.includes('&lt;script&gt;'));
  assert.ok(output.includes('&lt;img src=x onerror=alert(1)&gt;'));
});

test('Markdown refuses executable or credential-bearing links', () => {
  for(const target of ['javascript:alert(1)','data:text/html,hello','file:///etc/passwd','https://user:password@example.com/']) {
    const output=markdown('[open]('+target+')');
    assert.ok(!output.includes('<a '),target);
  }
});

test('safe external links include opener isolation and escaped labels', () => {
  const output=markdown('[<example>](https://example.com/path?q=hello)');
  assert.ok(output.includes('rel="noopener noreferrer"'));
  assert.ok(output.includes('&lt;example&gt;'));
  assert.ok(output.includes('href="https://example.com/path?q=hello"'));
});

test('inline code preserves literal Markdown and angle brackets', () => {
  const output=markdown('Use `<div> **literal**` here.');
  assert.ok(output.includes('<code>&lt;div&gt; **literal**</code>'));
  assert.ok(!output.includes('<strong>literal</strong>'));
});

test('session archive and attention filters do not claim an archived task was stopped', () => {
  const entries=[
    {config:{id:'a',connection:'demo'},view:{state:'running'},metadata:{title:'Archived task',archived:true}},
    {config:{id:'b',connection:'real'},view:{state:'unknown'},metadata:{title:'Needs review',archived:false}},
    {config:{id:'c',connection:'real'},view:{state:'completed'},metadata:{title:null,archived:false},last_prompt:'A finished task'},
  ];
  assert.deepEqual(filterSessions(entries,'','all').map(x=>x.config.id),['b','c']);
  assert.deepEqual(filterSessions(entries,'','archived').map(x=>x.config.id),['a']);
  assert.deepEqual(filterSessions(entries,'','attention').map(x=>x.config.id),['b']);
  assert.deepEqual(filterSessions(entries,'Needs review','all').map(x=>x.config.id),['b']);
  assert.equal(entries[0].view.state,'running');
});

test('custom conversation title wins over the prompt without mutating it', () => {
  const entry={metadata:{title:'  My report  '},last_prompt:'Original task input'};
  assert.equal(sessionTitle(entry,'Fallback'),'My report');
  assert.equal(entry.last_prompt,'Original task input');
});

test('route parser admits only session IDs and known panes, never arbitrary paths', () => {
  assert.deepEqual(parseRoute('#session=session-a&view=results'),{session:'session-a',view:'results'});
  assert.deepEqual(parseRoute('#session=../../private&view=https://evil.invalid'),{session:null,view:'conversation'});
  assert.equal(safeId('hello-world_42'),true);
  assert.equal(safeId('你好'),false);
  assert.equal(safeId('a'.repeat(129)),false);
});

test('prompt limits count actual UTF-8 bytes', () => {
  assert.equal(utf8Length('你好'),6);
  assert.equal(utf8Length('😀'),4);
  assert.equal(utf8Length('hello'),5);
});

test('untrusted strings are escaped in text and attribute contexts', () => {
  assert.equal(escapeHtml('<a x="\'">&'),'&lt;a x=&quot;&#39;&quot;&gt;&amp;');
});

test('Chinese and English contain the same user-facing keys', () => {
  assert.deepEqual(Object.keys(messages.zh).sort(),Object.keys(messages.en).sort());
});

test('session draft and submission maps accept prototype-named IDs as ordinary keys', () => {
  const source=JSON.parse('{"constructor":"draft one","__proto__":"draft two","toString":"draft three"}');
  const map=recordObject(source);
  assert.equal(Object.getPrototypeOf(map),null);
  assert.equal(map.constructor,'draft one');
  assert.equal(map.__proto__,'draft two');
  assert.equal(map.toString,'draft three');
  assert.equal(recordObject(null).constructor,undefined);
  assert.equal({}.polluted,undefined);
});

test('only validated known pre-admission errors release a submission', () => {
  assert.equal(isPreAdmissionRefusal({status:409,code:'conflict'}),true);
  assert.equal(isPreAdmissionRefusal({status:403,code:'csrf_required'}),true);
  for(const error of [{status:409,code:'invalid_response'},{status:413,code:'response_limit'},{status:400,code:'transport_unknown'},{status:403,code:'service_error'},{status:500,code:'host_error'}]) assert.equal(isPreAdmissionRefusal(error),false);
});
