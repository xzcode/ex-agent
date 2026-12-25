import test from 'node:test';
import assert from 'node:assert/strict';
import {currentRunProjection, projectRunUsage, configuredReasoningEffort} from '../domain.js';

const event=(sequence,step,attempt,kind,fields={},run_id=2,session_id='session')=>({version:2,session_id,run_id,turn_id:1,step,attempt,sequence,event:{kind,...fields}});
const estimate=(tokens,window=1000,reserve=200)=>({estimate:{source:'estimated',tokens,method:'utf8_json_bytes_plus_envelope_v1'},compacted_turns:2,planning_window_tokens:window,reserved_output_tokens:reserve});
const reported=(input_tokens,output_tokens,total_tokens=null)=>({source:'reported',input_tokens,output_tokens,total_tokens,cached_input_tokens:2,reasoning_tokens:1});
const usageEvent=usage=>({event:{kind:'usage_updated',usage}});
const running={id:'session',state:'running',run_id:2,request_id:'request-2'};

test('reasoning effort requires a real Responses connection and known explicit value',()=>{
  assert.equal(configuredReasoningEffort({provider:'openai_responses',reasoning_effort:'xhigh'}),'xhigh');
  assert.equal(configuredReasoningEffort({provider:'openai_responses',reasoning_effort:'max'}),'max');
  for(const input of [{provider:'mock',reasoning_effort:'high'},{provider:'openai_responses'},{provider:'openai_responses',reasoning_effort:'arbitrary'},null])assert.equal(configuredReasoningEffort(input),null);
});

test('context usage is scoped to latest attempt; older snapshots never leak',()=>{
  const events=[event(1,1,1,'context_prepared',estimate(400),1),event(2,1,1,'context_prepared',estimate(200)),event(3,1,1,'model',usageEvent(reported(40,5,45))),event(4,1,2,'context_prepared',estimate(600)),event(5,1,2,'model_requested'),event(6,1,2,'model',usageEvent(reported(10,5,15)),2,'foreign')];
  const usage=projectRunUsage(currentRunProjection(running,events));
  assert.equal(usage.planning.tokens,600);assert.equal(usage.planning.inputBudget,800);assert.equal(usage.planning.ratio,.75);assert.equal(usage.planning.compactedTurns,2);
  assert.equal(usage.attempt,2);assert.equal(usage.latest,null);assert.equal(usage.runTotal,null);
});

test('latest reported usage is a snapshot, not sum of event updates or subsets',()=>{
  const events=[event(1,1,1,'context_prepared',estimate(500)),event(2,1,1,'model_requested'),event(3,1,1,'model',usageEvent(reported(10,2,12))),event(4,1,1,'model',usageEvent(reported(10,5,null))),event(5,1,1,'model_turn_received',{turn:{usage:reported(10,5,15),text:'ok',calls:[]}})];
  const usage=projectRunUsage(currentRunProjection(running,events));
  assert.deepEqual(usage.latest,{input:10,output:5,total:15,cached:2,reasoning:1});
  events.push(event(6,1,1,'model',usageEvent({source:'estimated',input_tokens:100})));
  assert.equal(projectRunUsage(currentRunProjection(running,events)).latest,null);
});

test('old context events and absent budgets never invent a percentage',()=>{
  const old=estimate(450);delete old.planning_window_tokens;delete old.reserved_output_tokens;
  for(const fields of [old,estimate(450,100,100),estimate(450,-1,10)]){
    const usage=projectRunUsage(currentRunProjection(running,[event(1,1,1,'context_prepared',fields)]));
    assert.equal(usage.planning.tokens,450);assert.equal(usage.planning.ratio,null);
  }
});

test('completed report distinguishes confirmed cumulative total from partial or unknown usage',()=>{
  const stats={attempts:3,unreported_attempts:1,incomplete_usage_attempts:1,reported_total_tokens:30};
  const report=fields=>({...running,state:'completed',cleanup_confirmed:true,report:{session_id:'session',run_id:2,status:'completed',stats:fields}});
  assert.deepEqual(projectRunUsage(currentRunProjection(report(stats),[])).runTotal,{tokens:30,partial:true,missing:1,incomplete:1});
  assert.deepEqual(projectRunUsage(currentRunProjection(report({...stats,unreported_attempts:0,incomplete_usage_attempts:0}),[])).runTotal,{tokens:30,partial:false,missing:0,incomplete:0});
  assert.equal(projectRunUsage(currentRunProjection(report({...stats,unreported_attempts:3,reported_total_tokens:0}),[])).runTotal,null);
  assert.equal(projectRunUsage(currentRunProjection(running,[])).runTotal,null);
});
