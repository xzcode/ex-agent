import test from 'node:test';
import assert from 'node:assert/strict';
import {capabilityConfig, capabilityInventory, filterCapabilityTools, currentRunProjection, projectAuthorizationHistory} from '../domain.js';

const inventory = {session_id:'s',status:'loaded',profile:'coding',worker:null,tools:[
  {name:'file_read',effect:'read_only',parallel_safe:true,selected:true},
  {name:'file_write',effect:'side_effect',parallel_safe:false,selected:true},
  {name:'add',effect:'pure',parallel_safe:true,selected:false},
],loaded_skills:['review'],loaded_source_count:2};
test('capability inventory validates session identity and never treats an unloaded session as empty loaded',()=>{
  assert.equal(capabilityInventory(inventory,'other'),null);
  assert.equal(capabilityInventory({...inventory,status:'unloaded'},'s'),null);
  const unloaded=capabilityInventory({...inventory,status:'unloaded',tools:[],loaded_skills:[],loaded_source_count:0},'s');
  assert.equal(unloaded.status,'unloaded');
  assert.equal(capabilityInventory({...inventory,tools:[...inventory.tools,inventory.tools[0]]},'s'),null);
  assert.equal(capabilityInventory({...inventory,tools:[{...inventory.tools[0],effect:'granted'}]},'s'),null);
});
test('filters use real names and declared effects, not approval labels',()=>{
  const data=capabilityInventory(inventory,'s');
  assert.deepEqual(filterCapabilityTools(data,'FILE','all').map(x=>x.name),['file_read','file_write']);
  assert.deepEqual(filterCapabilityTools(data,'','side_effect').map(x=>x.name),['file_write']);
  assert.deepEqual(filterCapabilityTools(data,'','selected').map(x=>x.name),['file_read','file_write']);
  assert.deepEqual(filterCapabilityTools(data,'absent','all'),[]);
});
test('configured MCP is not connected or granted; older catalogs are unknown',()=>{
  assert.equal(capabilityConfig(undefined),null);
  const config=capabilityConfig({mcp_servers:[{id:'mcp-one',transport:'http',service_enabled:false}],profiles:[{profile:'coding',selected_tools:['file_read'],configured_skills:['review'],project_instructions:true}]});
  assert.deepEqual(config.mcp,[{id:'mcp-one',transport:'http',enabled:false}]);
  assert.deepEqual(config.profiles[0].skills,['review']);
  assert.equal(capabilityConfig({mcp_servers:[{id:'mcp-one',transport:'http'}],profiles:[]}),null);
});
test('authorization history is scoped to the current run and retains separate exact checks',()=>{
  const e=(sequence,event,run_id=2,session_id='s')=>({version:2,session_id,run_id,turn_id:1,step:1,attempt:1,sequence,event});
  const view={id:'s',state:'running',run_id:2,request_id:'r'};
  const p=currentRunProjection(view,[
    e(1,{kind:'authorization_checked',call_id:'x',authorization:{status:'allowed'}},1),
    e(2,{kind:'model_turn_received',turn:{text:'',calls:[{id:'x',name:'file_write',arguments:{}}]}}),
    e(3,{kind:'authorization_checked',call_id:'x',authorization:{status:'approval_required'}}),
    e(4,{kind:'authorization_checked',call_id:'x',authorization:{status:'allowed'}}),
    e(5,{kind:'authorization_checked',call_id:'x',authorization:{status:'denied'}},2,'foreign')
  ]);
  assert.deepEqual(projectAuthorizationHistory(p).map(x=>[x.sequence,x.name,x.status]),[[4,'file_write','allowed'],[3,'file_write','approval_required']]);
  assert.deepEqual(projectAuthorizationHistory(currentRunProjection({...view,run_id:null},p.events)),[]);
});
