import test from 'node:test';
import assert from 'node:assert/strict';
import {parseRoute, workspaceLayout, keyboardViewport} from '../domain.js';
test('all details routes require a valid conversation identity',()=>{
  for(const view of ['details','activity','results','changes'])assert.deepEqual(parseRoute('#session=session-1&view='+view),{session:'session-1',view});
  assert.deepEqual(parseRoute('#view=details'),{session:null,view:'conversation'});
  assert.deepEqual(parseRoute('#session=a&view=approve'),{session:'a',view:'conversation'});
  assert.deepEqual(parseRoute('#session=../../private&view=changes'),{session:null,view:'conversation'});
});
test('narrow desktop preserves conversation space and uses a full detail pane only on explicit navigation',()=>{
  const base=workspaceLayout(820,'a','conversation',true,false);
  assert.equal(base.detailVisible,false);
  assert.deepEqual(workspaceLayout(820,'a','changes',true,false),{mobile:false,mobileDetail:false,compactDetail:true,split:false,detailVisible:true});
  assert.equal(workspaceLayout(820,'a','changes',true,true).split,true);
  assert.equal(workspaceLayout(1440,'a','conversation',true,false).split,true);
});
test('mobile keeps all four detail panes accessible across viewport changes, never shows one without a session',()=>{
  for(const tab of ['details','activity','results','changes']){
    assert.equal(workspaceLayout(390,'a',tab,true,false).mobileDetail,true);
    assert.equal(workspaceLayout(1440,'a',tab,false,false).split,true);
  }
  assert.equal(workspaceLayout(390,'a','conversation',true,false).detailVisible,false);
  assert.equal(workspaceLayout(390,null,'results',true,false).detailVisible,false);
});
test('keyboard adjustment requires a reduced normal-scale viewport and editable focus',()=>{
  assert.equal(keyboardViewport(844,{height:484,scale:1},true),484);
  assert.equal(keyboardViewport(844,{height:484,scale:1},false),null);
  assert.equal(keyboardViewport(844,{height:484,scale:2},true),null);
  assert.equal(keyboardViewport(844,{height:780,scale:1},true),null);
  assert.equal(keyboardViewport(844,null,true),null);
  assert.equal(keyboardViewport(844,{height:-2,scale:1},true),null);
});
