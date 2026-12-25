import test from 'node:test';
import assert from 'node:assert/strict';
import {projectChanges,filterChangeRecords,projectDiffLines} from '../domain.js';

const makeTool = (name, callId, output) => ({kind:'tool',name,callId,runId:1,status:'completed',output});
const diff = path => '--- a/'+path+'\n+++ b/'+path+'\n@@ -7,3 +12,4 @@\n same\n---- text beginning with dashes\n++++ text beginning with pluses\n+new\n end\n';
test('diff review distinguishes file headers from plus/minus content and numbers both sides',()=>{
  const text=diff('资料/example.txt');
  const [change]=projectChanges([makeTool('file_diff','p',{path:'资料/example.txt',diff:text})]);
  assert.equal(change.statsComplete,true);
  const view=projectDiffLines(change);
  assert.equal(view.numbered,true);
  assert.equal(view.rows.map(r=>r.text).join(''),text);
  assert.deepEqual(view.rows.slice(3,8).map(r=>[r.kind,r.old,r.next]),[
    ['context',7,12],['remove',8,null],['add',null,13],['add',null,14],['context',9,15]
  ]);
  assert.deepEqual(view.rows.slice(0,3).map(r=>[r.old,r.next]),[[null,null],[null,null],[null,null]]);
});
test('line counters reset for each file and zero-length hunk sides',()=>{
  const text='diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -0,0 +1,2 @@\n+first\n+second\ndiff --git a/b b/b\n--- a/b\n+++ b/b\n@@ -25,1 +24,0 @@\n-removed\n';
  const [change]=projectChanges([makeTool('git_diff','g',{stdout:text,executed:true,exit_code:0,timed_out:false,cancelled:false,output_truncated:false})]);
  assert.equal(change.statsComplete,true);
  assert.deepEqual(change.paths,['a','b']);
  assert.deepEqual(projectDiffLines(change).rows.filter(r=>r.old!==null||r.next!==null).map(r=>[r.old,r.next]),[[null,1],[null,2],[25,null]]);
});
test('unverified, truncated, combined, malformed and overflowing hunk ranges get no line numbers',()=>{
  for(const change of [
    {text:diff('a'),statsComplete:false},
    {text:diff('a'),statsComplete:true,truncated:true},
    {text:diff('a').replace('@@ -7,3 +12,4 @@','@@ -7,4 +12,4 @@'),statsComplete:true},
    {text:'diff --cc a\n@@@ -1 -1 +1 @@@\n++merged\n',statsComplete:true},
    {text:'--- a/a\n+++ b/a\n@@ -9007199254740991,2 +1,2 @@\n x\n y\n',statsComplete:true}
  ]){
    const result=projectDiffLines(change);
    assert.equal(result.numbered,false);
    assert.ok(result.rows.every(r=>r.old===null&&r.next===null));
    assert.equal(result.rows.map(r=>r.text).join(''),change.text);
  }
});
test('viewer row limit preserves original prefix and leaves complete source available',()=>{
  const text=diff('a').replaceAll('\n','\r\n');
  const [change]=projectChanges([makeTool('file_patch','p',{path:'a',diff:text})]);
  const result=projectDiffLines(change,5);
  assert.equal(result.limited,true);
  assert.equal(result.numbered,true);
  assert.equal(result.rows.map(r=>r.text).join(''),text.split('\n').slice(0,5).join('\n')+'\n');
  assert.equal(change.text,text);
});
test('filter by kind and actual file paths without conflating separate tool records',()=>{
  const records=projectChanges([
    makeTool('file_write','a',{path:'src/a',diff:diff('src/a')}),
    makeTool('file_patch','b',{path:'src/a',diff:diff('src/a')}),
    makeTool('file_diff','c',{path:'src/b',diff:diff('src/b')}),
    makeTool('file_diff','d',{path:'src/a',diff:diff('src/a')}),
  ]);
  const all=filterChangeRecords(records);
  assert.deepEqual(all.files,['src/a','src/b']);
  assert.deepEqual(all.counts,{all:4,applied:2,preview:2,snapshot:0});
  assert.deepEqual(filterChangeRecords(records,'applied','src/a').records.map(r=>r.callId),['a','b']);
  assert.deepEqual(filterChangeRecords(records,'preview','src/a').records.map(r=>r.callId),['d']);
  assert.deepEqual(filterChangeRecords(records,'snapshot','src/a').records,[]);
  assert.equal(filterChangeRecords(records,'invalid','absent').kind,'all');
  assert.equal(filterChangeRecords(records,'all','absent').file,'');
});
