const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),net=require('node:net'),crypto=require('node:crypto'),assert=require('node:assert/strict');
const {RocketMcpClient}=require('../mcp/mcp-client.cjs'),{RocketHttpClient}=require('../mcp/mcp-http-client.cjs');
const version=fs.readFileSync('Cargo.toml','utf8').match(/\[workspace\.package\][\s\S]*?version\s*=\s*"([^"]+)"/)[1];
// Build before launching either native process, so the test never exercises a stale executable.
const buildProfile=process.env.ROCKET_TEST_PROFILE==='debug'?'debug':'release';
const build=cp.spawnSync('cargo',['build',...(buildProfile==='release'?['--release']:[]),'--offline','--locked','-p','rocket-ui','-p','rocket-mcp'],{cwd:path.resolve('.'),windowsHide:true,encoding:'utf8',timeout:600000});
assert.equal(build.status,0,build.stderr);
// New Repository correctly refuses any destination inside the source checkout.
const scope=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'rocket-http-')),root=path.join(scope,'fixtures');
fs.mkdirSync(root,{recursive:true});fs.writeFileSync(path.join(root,'empty.config'),'');fs.mkdirSync(path.join(root,'hooks'));
const env={...process.env};for(const key of Object.keys(env))if(/^(GIT_|SSH_|ROCKET_MCP_HTTP_PROFILE$)|_PROXY$/i.test(key))delete env[key];
Object.assign(env,{GIT_CONFIG_GLOBAL:path.join(root,'empty.config'),GIT_CONFIG_SYSTEM:path.join(root,'empty.config'),GIT_CONFIG_NOSYSTEM:'1',GIT_TERMINAL_PROMPT:'0',GIT_ALLOW_PROTOCOL:'file',GIT_TEMPLATE_DIR:path.join(root,'hooks')});
function fixture(folder){const repo=path.join(root,folder,'client');fs.mkdirSync(repo,{recursive:true});const git=args=>{const p=cp.spawnSync('git',args,{cwd:repo,env,windowsHide:true,encoding:'utf8'});assert.equal(p.status,0,p.stderr);return p.stdout;};git(['init','--initial-branch=rocket-ui-test/http']);git(['config','user.name','Rocket Fixture']);git(['config','user.email','fixture@example.invalid']);git(['config','commit.gpgsign','false']);git(['config','core.hooksPath',path.join(root,'hooks')]);fs.writeFileSync(path.join(repo,'fixture'),'local MCP fixture\n');git(['add','fixture']);git(['commit','-m','Synthetic HTTP fixture']);fs.writeFileSync(path.join(repo,'.git/rocket-ui-fixture'),'rocket-ui-test/http');return repo;}
const controllerRepo=fixture('controller'),httpRepo=fixture('window'),profile=path.join(root,'controller','rocket-ui-state','mcp');
const stdio=new RocketMcpClient(path.resolve('target',buildProfile,'rocket-mcp.exe'),scope,env);let remote,state,servicePid;
const report={root,cases:[]};const pass=message=>{report.cases.push(message);console.log('PASS '+message);};
async function settle(client=stdio){for(let i=0;i<8;i++){const s=await client.tool('rocket_wait',{timeout_ms:15000});if(!s.busy&&!s.input_pending)return s;}throw Error('MCP did not settle');}
async function click(target){await stdio.tool('rocket_click',{target,expected_tab:state.active_tab});state=await settle();}
async function type(target,text){await stdio.tool('rocket_type',{target,text,expected_tab:state.active_tab});state=await settle();}
async function capture(client,name){const r=await client.request('tools/call',{name:'rocket_capture',arguments:{}});assert(!r.isError);fs.writeFileSync(path.join(root,name+'.png'),Buffer.from(r.content.find(c=>c.type==='image').data,'base64'));}
async function closed(client,cleanup=false){
  for(let i=0;i<150;i++){
    const s=await client.tool('rocket_state');
    if(s.window==='closed')return s;
    if(cleanup && s.dialog?.kind==='quit'){
      await client.tool('rocket_click',{target:'dialog-submit',expected_tab:s.active_tab});
      cleanup=false;
    }
    await new Promise(r=>setTimeout(r,50));
  }
  throw Error('Window did not close');
}
async function freePort(){const server=net.createServer();await new Promise(r=>server.listen(0,'127.0.0.1',r));const port=server.address().port;await new Promise(r=>server.close(r));return port;}
async function main(){try{
  const initialRoot=path.join(profile,'fixtures');fs.mkdirSync(initialRoot,{recursive:true});fs.writeFileSync(path.join(profile,'settings'),`ROCKET-MCP-1\n${await freePort()}\n${initialRoot}\n`);
  await stdio.initialize();await stdio.tool('rocket_open',{path:controllerRepo});state=await settle();
  const initialTab=state.active_tab,initialView=state.tabs[0].view;
  const toolbar=state.controls.find(c=>c.id==='toolbar-mcp'),repoTab=state.controls.find(c=>c.id==='tab-'+initialTab);
  // MCP is a status-bar chip (since the 2026-10-23 UI audit), below the repository tabs.
  assert(toolbar&&repoTab&&toolbar.rect[1]>=repoTab.rect[3]&&toolbar.rect[1]>=state.viewport[1]-40&&toolbar.rect[3]<=state.viewport[1]+1,'MCP chip placement '+JSON.stringify({chip:toolbar.rect,tab:repoTab.rect,viewport:state.viewport}));
  assert.deepEqual(toolbar.rect,state.controls.find(c=>c.id==='tab-mcp').rect);
  // MCP server settings are a Preferences page in a modal; the repository behind it takes no input.
  const covered=async target=>{const r=await stdio.request('tools/call',{name:'rocket_click',arguments:{target,expected_tab:state.active_tab}});assert(r.isError&&r.content[0].text.includes('active dialog'),target+' is covered by Preferences: '+JSON.stringify(r));};
  await click('toolbar-mcp');assert(state.mcp.visible);assert.equal(state.dialog?.kind,'other');assert(!state.mcp.running);assert(!state.mcp.error);
  await covered('view-changes');
  await click('mcp-back');assert(!state.mcp.visible);assert(!state.dialog);assert.equal(state.active_tab,initialTab);assert.equal(state.tabs[0].view,initialView);
  await click('view-changes');await type('commit-message','Fixture MCP review draft');await click('toolbar-mcp');await click('mcp-back');assert(!state.mcp.visible);assert.equal(state.tabs[0].view,'Changes');assert(state.tabs[0].draft_present);
  await type('commit-message','');await click('view-commits');await click('toolbar-console');assert(state.console_visible);await click('toolbar-mcp');assert(state.console_visible&&state.controls.some(c=>c.id==='console-close'),'the Activity drawer stays behind Preferences');await covered('console-close');await click('mcp-back');assert(state.console_visible);assert(state.controls.some(c=>c.id==='console-close'));await click('toolbar-console');await click('toolbar-mcp');
  pass('MCP status-bar placement, legacy control alias, Preferences return navigation, covered repository and drawer input, draft and Console visibility preservation');
  await click('mcp-back');await click('menu-file');await click('repository-new');assert.equal(state.dialog.kind,'init');
  await type('dialog-init-path',path.join(root,'new-project'));await type('dialog-init-branch','main');
  const deadline=Date.now()+10000;
  while(!state.controls.find(c=>c.id==='dialog-submit').enabled && Date.now()<deadline) state=await settle();
  assert(state.controls.find(c=>c.id==='dialog-submit').enabled);
  await capture(stdio,'new-repository-dialog');await click('dialog-cancel');assert(!fs.existsSync(path.join(root,'new-project')));
  await click('menu-repository');await click('repository-settings-menu');for(let i=0;i<8;i++){const c=state.controls.find(c=>c.id==='repository-settings');if(c&&c.rect[3]-c.rect[1]>=28)break;state=await settle();await new Promise(r=>setTimeout(r,100));state=await settle();}await click('repository-settings');assert.equal(state.dialog.kind,'identity');assert(state.dialog.identity_loaded);
  await type('dialog-identity-name','UI Review Fixture');await type('dialog-identity-email','ui-review@example.invalid');
  assert(!JSON.stringify(state.dialog).includes('ui-review@example.invalid'));
  await stdio.tool('rocket_resize',{width:780,height:620});state=await settle();await capture(stdio,'identity-narrow');
  await click('dialog-submit');assert.equal(cp.spawnSync('git',['-C',controllerRepo,'config','--local','user.name'],{env,windowsHide:true,encoding:'utf8'}).stdout.trim(),'UI Review Fixture');
  await stdio.tool('rocket_resize',{width:1480,height:920});state=await settle();await click('toolbar-mcp');
  pass('new repository dialog cancellation and repository identity form, narrow layout, private state and local save');
  await capture(stdio,'mcp-stopped');const original=fs.readFileSync(path.join(profile,'settings'),'utf8');await type('mcp-port','80');await click('mcp-save');assert(state.mcp.error);assert.equal(fs.readFileSync(path.join(profile,'settings'),'utf8'),original);
  const occupied=net.createServer();await new Promise(r=>occupied.listen(0,'127.0.0.1',r));const port=occupied.address().port;
  try {await type('mcp-port',String(port));await type('mcp-root',scope);await click('mcp-save');assert(state.mcp.error.includes('already in use'));await capture(stdio,'mcp-port-conflict');await click('mcp-start');assert(state.mcp.error.includes('already in use'));}finally{await new Promise(r=>occupied.close(r));}
  await click('mcp-status');assert(!state.mcp.error);assert(!state.mcp.running);assert.equal(state.mcp.port,String(port));pass('native MCP tab validates settings, reports an occupied port and recovers after it is released');
  const tokenHash=()=>crypto.createHash('sha256').update(fs.readFileSync(path.join(profile,'access-token'))).digest('hex');const before=tokenHash();await click('mcp-rotate');await click('mcp-rotate-cancel');assert.equal(tokenHash(),before);await click('mcp-rotate');await click('mcp-rotate-confirm');assert.notEqual(tokenHash(),before);pass('token rotation requires confirmation and persists without exposing its value');
  const blocked=await stdio.request('tools/call',{name:'rocket_click',arguments:{target:'mcp-copy-token',expected_tab:state.active_tab}});assert(blocked.isError);pass('automation cannot copy the access token');
  await click('mcp-start');assert(state.mcp.running);assert(!state.mcp.error);await capture(stdio,'mcp-running');remote=new RocketHttpClient(profile);const init=await remote.initialize();assert.equal(init.serverInfo.version,version);const tools=await remote.request('tools/list');assert.deepEqual(tools.tools.map(t=>t.name).sort(),['rocket_ai_conflict_get','rocket_ai_conflict_list','rocket_ai_conflict_propose','rocket_cancel_input','rocket_capture','rocket_click','rocket_close','rocket_drag','rocket_drop_files','rocket_escape','rocket_logs','rocket_menu','rocket_open','rocket_resize','rocket_review_capture','rocket_review_click','rocket_review_resize','rocket_scroll','rocket_shortcut','rocket_state','rocket_terminal_enter','rocket_terminal_probe','rocket_type','rocket_wait']);servicePid=(await remote.tool('rocket_state')).pid;report.port=port;report.pid=servicePid;pass('native Start launches authenticated HTTP and discovers all 24 current tools');
  for(const [headers,status] of [[{Authorization:''},401],[{Authorization:'Bearer wrong'},401],[{Host:'evil.invalid'},403],[{Origin:'https://evil.invalid'},403]])assert.equal((await remote.raw('GET','/health','',headers)).status,status);
  assert.equal((await remote.raw('GET','/mcp')).status,405);assert.equal((await remote.raw('POST','/mcp','[]')).status,400);assert.equal((await remote.raw('POST','/mcp',JSON.stringify({jsonrpc:'2.0',id:3,method:'ping'}),{'MCP-Protocol-Version':'invalid'})).status,400);pass('HTTP rejects missing/wrong authentication, foreign Host/Origin and malformed requests');
  await remote.tool('rocket_open',{path:httpRepo});let rs=await settle(remote);const oldTab=rs.active_tab;assert.equal(rs.pid,servicePid);assert.equal(rs.window_count,1);
  await remote.tool('rocket_click',{target:'toolbar-mcp',expected_tab:rs.active_tab});rs=await settle(remote);assert(rs.mcp.visible&&rs.mcp.hosted&&rs.mcp.running);await capture(remote,'mcp-hosted');
  await click('mcp-stop');assert(state.mcp.error.includes('Close the MCP test window'));assert.equal((await remote.tool('rocket_state')).pid,servicePid);pass('Stop refuses to discard an open test window');
  await remote.tool('rocket_close');await closed(remote);await remote.tool('rocket_open',{path:httpRepo});rs=await settle(remote);assert.equal(rs.pid,servicePid);assert.notEqual(rs.active_tab,oldTab);
  const stale=await remote.request('tools/call',{name:'rocket_click',arguments:{target:'view-remotes',expected_tab:oldTab}});assert(stale.isError);assert(stale.content[0].text.includes('Active repository changed'));pass('same service reopens a native window and rejects stale tab IDs');
  const fresh=new RocketHttpClient(profile);await fresh.initialize();assert.equal((await fresh.tool('rocket_state')).pid,servicePid);await remote.finish();remote=fresh;pass('fresh HTTP client reconnects to the existing window without restarting the service');
  const resized=await remote.tool('rocket_resize',{width:780,height:620});assert(resized.resize_requested);await settle(remote);rs=await remote.tool('rocket_state');await remote.tool('rocket_click',{target:'toolbar-mcp',expected_tab:rs.active_tab});await settle(remote);await capture(remote,'mcp-narrow');await remote.tool('rocket_resize',{width:1480,height:920});await settle(remote);
  await remote.tool('rocket_close');await closed(remote);
  const management=cp.spawn(process.execPath,['tools/tests/test-mcp-management.cjs'],{cwd:path.resolve('.'),env:{...env,ROCKET_MCP_HTTP_PROFILE:profile,ROCKET_TEST_FIXTURE_ROOT:scope},windowsHide:true,stdio:['ignore','pipe','pipe']});
  const transcript=[];management.stdout.on('data',b=>transcript.push(b));management.stderr.on('data',b=>transcript.push(b));const code=await new Promise(r=>management.on('exit',r));fs.writeFileSync(path.join(root,'management.log'),Buffer.concat(transcript));assert.equal(code,0,Buffer.concat(transcript).toString());const managementReport=JSON.parse(Buffer.concat(transcript).toString());assert(managementReport.passed);assert.equal(managementReport.cases.length,9);report.management=managementReport;assert.equal((await remote.tool('rocket_state')).pid,servicePid);pass('all nine remotes, all-branch history and search scenarios pass over HTTP');
  await closed(remote);
  await click('mcp-status');assert(state.mcp.running);await click('mcp-stop');assert(!state.mcp.running);assert(!state.mcp.error);await assert.rejects(()=>remote.raw('GET','/health'));pass('native Stop releases the listener after the test window closes');
  const oldControllerTab=state.active_tab;await stdio.tool('rocket_close');await closed(stdio);await stdio.tool('rocket_open',{path:controllerRepo});state=await settle();assert.notEqual(state.active_tab,oldControllerTab);await click('toolbar-mcp');assert.equal(state.mcp.port,String(port));assert.equal(state.mcp.root,scope);assert(!state.mcp.running);pass('saved MCP settings survive native close/reopen on the same connection');
  await stdio.tool('rocket_close');await closed(stdio);await stdio.finish();report.passed=true;
}finally{if(!report.passed&&remote){try{const current=await remote.tool('rocket_state');if(current.window==='running'){await remote.tool('rocket_close');await closed(remote,true);}const stopped=await remote.raw('POST','/shutdown');assert.equal(stopped.status,202);}catch(error){report.cleanupError=error.message;}}fs.writeFileSync(path.join(root,'last-state.json'),JSON.stringify(state??null,null,2));fs.writeFileSync(path.join(root,'result.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report,null,2));if(!stdio.exited){try{await stdio.finish();}catch{stdio.terminateOwnedProcess();}}}}
main().catch(e=>{console.error(e);process.exitCode=1;});
