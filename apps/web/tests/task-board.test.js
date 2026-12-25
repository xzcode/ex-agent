import test from 'node:test';
import assert from 'node:assert/strict';
import {projectTaskBoard} from '../domain.js';

const entry=(id,state,workspace=null,worker=null,extra={})=>({config:{id,workspace,worker,connection:'mock',profile:'basic'},view:{id,state,request_id:'r-'+id,cleanup_confirmed:true,...extra.view},metadata:{archived:false,...extra.metadata}});
test('task board prioritizes attention and groups real environments without merging identities',()=>{
  const rows=[entry('run','running','/one/work'),entry('review','waiting_approval','/two/work'),entry('worker','running',null,'worker-1'),entry('done','completed'),entry('idle','idle')];
  const board=projectTaskBoard(rows);
  assert.deepEqual(board.rows.map(r=>r.id),['review','run','worker']);
  assert.deepEqual(board.counts,{work:3,running:2,attention:1,finished:1,all:5});
  assert.deepEqual(board.groups.map(g=>g.key),['workspace:/one/work','workspace:/two/work','worker:worker-1','general']);
  assert.equal(board.groups[1].attention,1);
  assert.deepEqual(projectTaskBoard(rows,{filter:'running',environment:'worker:worker-1'}).rows.map(r=>r.id),['worker']);
  assert.equal(projectTaskBoard(rows,{filter:'all',environment:'workspace:/one/work'}).workCount,3);
});
test('locally unresolved receipts and controls override cached states without assuming admission',()=>{
  const rows=[entry('a','completed'),entry('b','running'),entry('c','completed'),entry('d','idle')];
  const board=projectTaskBoard(rows,{submissions:{a:{requestId:'new-a'}},uncertain:new Map([['b',{}]]),admitted:new Map([['c',{requestId:'new-c'}],['d',{requestId:'r-d'}]])});
  assert.deepEqual(board.rows.map(r=>[r.id,r.status]),[['a','unconfirmed'],['b','unconfirmed'],['c','synchronizing']]);
  assert.equal(board.attentionCount,2);
  assert.equal(board.counts.finished,0);
});
test('selected authoritative view wins over cached list; matching off-screen receipt can show current snapshot',()=>{
  const rows=[entry('selected','completed'),entry('remote','running')];
  let b=projectTaskBoard(rows,{selectedId:'selected',view:{id:'selected',state:'running'},admitted:new Map([['remote',{requestId:'r-remote'}]])});
  assert.deepEqual(b.rows.map(r=>[r.id,r.status,r.selected]),[['selected','running',true],['remote','running',false]]);
  b=projectTaskBoard(rows,{selectedId:'selected',view:{id:'foreign',state:'running'},admitted:new Map([['selected',{requestId:'r-selected'}]])});
  assert.equal(b.rows.find(r=>r.id==='selected').status,'synchronizing');
});
test('terminal cleanup remains follow-up work; archived active tasks are never silently hidden',()=>{
  const rows=[entry('cleanup','completed',null,null,{view:{cleanup_confirmed:false}}),entry('archive-done','completed',null,null,{metadata:{archived:true}}),entry('archive-run','running',null,null,{metadata:{archived:true}}),entry('unknown','unknown')];
  const board=projectTaskBoard(rows);
  assert.deepEqual(board.rows.map(r=>[r.id,r.status]),[['unknown','unknown'],['archive-run','running'],['cleanup','finalizing']]);
  assert.equal(board.counts.finished,0);
  assert.equal(board.counts.all,3);
});
test('invalid identities, duplicate rows and inherited submission names cannot create board tasks',()=>{
  const rows=[entry('constructor','idle'),entry('toString','idle'),entry('valid','running'),entry('valid','failed'),entry('bad/id','running'),entry('foreign','running',null,null,{view:{id:'other'}})];
  const board=projectTaskBoard(rows,{filter:'invalid',environment:'absent'});
  assert.equal(board.filter,'work');assert.equal(board.environment,'');
  assert.deepEqual(board.rows.map(r=>r.id),['valid']);
  assert.equal(board.counts.all,3);
});
