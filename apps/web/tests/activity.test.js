import test from 'node:test';
import assert from 'node:assert/strict';
import { currentRunProjection, projectRunActivity } from '../domain.js';

const e = (sequence, event, overrides = {}) => ({version:2,session_id:'s',run_id:2,turn_id:2,step:1,attempt:1,sequence,event,...overrides});
const view={id:'s',state:'running',run_id:2,request_id:'r'};
test('activity is scoped to the current run and excludes streaming fragments',()=>{
  const projection=currentRunProjection(view,[
    e(1,{kind:'run_started'},{run_id:1}),
    e(2,{kind:'run_started'}),
    e(3,{kind:'model_requested'}),
    e(4,{kind:'model',event:{kind:'text_delta',text:'not a step'}}),
    e(5,{kind:'tool_started',name:'read',call_id:'a'}),
    e(6,{kind:'tool_finished',result:{name:'read',call_id:'a',is_error:false}}),
    e(7,{kind:'retry_waiting',delay_ms:500}),
    e(8,{kind:'tool_started',name:'write',call_id:'b'}),
    e(9,{kind:'tool_unknown',call_id:'b'}),
    e(10,{kind:'run_finished'},{session_id:'foreign'}),
  ]);
  const all=projectRunActivity(projection);
  assert.deepEqual(all.totals,{all:7,tools:4,model:2,control:1});
  assert.deepEqual(all.counts,{planned:0,running:0,completed:1,error:0,unknown:1});
  assert.equal(all.requests,1);
  assert.equal(all.retries,1);
  assert.deepEqual(all.rows.map(r=>r.envelope.sequence),[9,8,7,6,5,3,2]);
  assert.equal(all.rows[0].detail,'write');
  assert.equal(all.rows[0].status,'unknown');
  assert.equal(all.rows[3].status,'completed');
  const filtered=projectRunActivity(projection,'tools',2);
  assert.equal(filtered.matched,4);
  assert.deepEqual(filtered.rows.map(r=>r.envelope.sequence),[9,8]);
  assert.deepEqual(filtered.counts,all.counts);
});
test('activity reports failed and running calls separately and preserves exact retry interval',()=>{
  const p=currentRunProjection(view,[
    e(1,{kind:'model_requested'}),
    e(2,{kind:'model_failed'}),
    e(3,{kind:'retry_waiting',delay_ms:100}),
    e(4,{kind:'model_requested'},{attempt:2}),
    e(5,{kind:'tool_finished',result:{call_id:'x',name:'read',is_error:true}}),
    e(6,{kind:'tool_started',call_id:'y',name:'search'}),
  ]);
  const a=projectRunActivity(p,'model');
  assert.equal(a.requests,2);
  assert.equal(a.retries,1);
  assert.equal(a.rows[1].envelope.event.delay_ms,100);
  assert.equal(a.rows[2].status,'error');
  assert.deepEqual(a.counts,{planned:0,running:1,completed:0,error:1,unknown:0});
});
test('missing admission identity does not inherit earlier activity',()=>{
  const p=currentRunProjection({...view,run_id:null},[e(1,{kind:'model_requested'})]);
  const a=projectRunActivity(p,'invalid');
  assert.deepEqual(a.rows,[]);
  assert.equal(a.filter,'all');
  assert.equal(a.requests,0);
  assert.equal(a.matched,0);
});
