// Executable-level GitHub delivery tests. Only numeric loopback, synthetic credentials,
// and a marked temporary checkout are used. No GitHub account or network access needed.
const assert = require('node:assert/strict');
const {execFile} = require('node:child_process');
const crypto = require('node:crypto');
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const {once} = require('node:events');

const exe = path.resolve(process.env.ROCKET_CLI_EXE || 'target/release/rocket-cli.exe');
const root = path.resolve('work/cli-github-' + crypto.randomUUID());
const repo = path.join(root, 'checkout 資料');
const logs = path.join(root, 'logs');
const tmp = path.join(root, 'temp');
const config = path.join(root, 'empty.config');
fs.mkdirSync(path.join(repo,'.git'), {recursive:true});
fs.mkdirSync(tmp);
fs.writeFileSync(path.join(repo,'.git','rocket-ui-fixture'),'local');
fs.writeFileSync(config,'');
const token = 'rocket-disposable-fixture';
const env = {...process.env};
for (const k of Object.keys(env)) {
  if (/^(GIT_|GCM_|SSH_|CODEX_|OPENAI_|ANTHROPIC_)|_TOKEN$|_PROXY$/i.test(k)) delete env[k];
}
Object.assign(env, {GIT_CONFIG_GLOBAL:config, GIT_CONFIG_SYSTEM:config, GIT_CONFIG_NOSYSTEM:'1',
  GIT_TERMINAL_PROMPT:'0', GIT_ALLOW_PROTOCOL:'file', http_proxy:'http://127.0.0.1:1',
  all_proxy:'http://127.0.0.1:1', NO_PROXY:'', ROCKET_TEST_TOKEN:token, TEMP:tmp, TMP:tmp, TMPDIR:tmp});

const base = '/github/repos/acme/demo';
const sha = data => crypto.createHash('sha256').update(data).digest('hex');
const head = 'a'.repeat(40), other = 'b'.repeat(40);
const tag = 'v1.2.3';
const bytes = Buffer.concat([Buffer.from([0,255,127,13,10]), Buffer.alloc(1024*1024,27)]);
const file = path.join(root,'Rocket-win.zip'), notes = path.join(root,'notes.md');
const body = 'Private fixture notes\n\nUnicode 資料, "quoted" and \\paths\n';
fs.writeFileSync(file,bytes);
fs.writeFileSync(notes,body);
const state = {branch:head, tag:null, login:'maintainer', repoId:12, writes:[], runHead:head,
  assets:[], extra:[], draft:null, workflowState:'active', releasePage2:[], badDigest:false};
let error, port, requests = 0;
const uploadUrl = 'https://uploads.github.com/repos/acme/demo/releases/42/assets{?name,label}';
function route(req, raw, send) {
  requests++;
  assert.equal(req.headers.authorization,'Bearer '+token);
  const url = new URL(req.url,'http://127.0.0.1');
  const get = req.method === 'GET';
  if (get && url.pathname==='/github/user') return send(200,{id:7, login:state.login});
  assert.equal(req.headers['x-github-api-version'],'2026-03-10');
  assert(url.pathname.startsWith(base));
  const endpoint = url.pathname.slice(base.length);
  if (!get) state.writes.push([req.method,endpoint]);
  if (get && endpoint==='') {
    if (state.changeSource && --state.changeSource===0) fs.writeFileSync(file,'replaced after snapshot');
    if (state.changeBranch && --state.changeBranch===0) state.branch=other;
    return send(200,{id:state.repoId,full_name:'acme/demo',private:false,archived:false});
  }
  if (get && endpoint==='/git/ref/heads/main') {
    return send(200,{ref:'refs/heads/main',object:{type:'commit',sha:state.branch}});
  }
  if (get && endpoint.startsWith('/git/ref/tags/')) {
    const name = endpoint.slice('/git/ref/tags/'.length);
    if (name==='baseline') return send(200,{ref:'refs/tags/baseline',object:{type:'tag',sha:other}});
    const commit = name===tag ? state.tag : state.ambiguous;
    return commit ? send(200,{ref:'refs/tags/'+name,object:{type:'commit',sha:commit}}) : send(404,{});
  }
  if (get && endpoint==='/git/tags/'+other) return send(200,{sha:other,object:{type:'commit',sha:head}});
  if (get && endpoint==='/git/ref/heads/baseline') return send(404,{});
  if (get && endpoint==='/commits/'+head) return send(200,{sha:head});
  if (get && ['/actions/workflows/macos-arm64.yml','/actions/workflows/88'].includes(endpoint)) {
    return send(200,{id:88,path:'.github/workflows/macos-arm64.yml',state:state.workflowState});
  }
  if (req.method==='POST' && endpoint==='/actions/workflows/88/dispatches') {
    assert.deepEqual(JSON.parse(raw),{ref:'main',inputs:{architecture:'arm64',checks:'followups'}});
    if (state.redirect) return send(307,{}, {Location:'/never-follow'});
    return send(200,{workflow_run_id:123});
  }
  if (get && endpoint==='/actions/runs/123') {
    return send(200,{id:123,workflow_id:88,event:'workflow_dispatch',head_sha:state.runHead});
  }
  if (get && (endpoint==='/releases' || endpoint==='/releases/42/assets')) {
    assert.equal(url.searchParams.get('per_page'),'100');
    const page = url.searchParams.get('page');
    const list = endpoint==='/releases';
    const next = list ? state.releasePage2 : state.extra;
    if (page==='2') return send(200,next);
    assert.equal(page,'1');
    const link = next.length ? {Link:'<http://127.0.0.1:1/untrusted>; rel="next"'} : {};
    return send(200,list ? [state.draft || {tag_name:'v1.2.2'}] : state.assets,link);
  }
  if (req.method==='POST' && endpoint==='/releases') {
    assert.deepEqual(JSON.parse(raw),{tag_name:tag,target_commitish:head,name:'Rocket 1.2.3',body,
      draft:true,prerelease:false,make_latest:'false'});
    state.draft = {...JSON.parse(raw),id:42,upload_url:uploadUrl};
    return send(201,state.draft);
  }
  if (get && ['/releases/42','/releases/latest'].includes(endpoint)) return send(200,state.draft);
  if (req.method==='POST' && endpoint==='/releases/42/assets') {
    assert.equal(req.headers['content-type'],'application/octet-stream');
    assert.equal(Number(req.headers['content-length']),bytes.length);
    assert.equal(url.searchParams.get('name'),'Rocket-win.zip');
    assert(raw.equals(bytes),'incorrect binary upload');
    const asset = {id:987,state:'uploaded',name:'Rocket-win.zip',size:raw.length,digest:'sha256:'+sha(raw)};
    if (state.badDigest) return send(201,{...asset,digest:'sha256:'+'c'.repeat(64)});
    if (state.publishDuringUpload) { state.draft.draft=false; return send(201,asset); }
    state.assets.push(asset);
    return send(201,asset);
  }
  if (req.method==='PATCH' && endpoint==='/releases/42') {
    assert.deepEqual(JSON.parse(raw),{draft:false,target_commitish:head,make_latest:'true'});
    state.draft.draft = false;
    state.tag = head;
    return send(200,state.draft);
  }
  throw new Error('unexpected request '+req.method+' '+req.url);
}
const server = http.createServer((req,res)=>{
  const chunks = [];
  req.on('data',chunk=>chunks.push(chunk));
  req.on('end',()=>{
    const send = (code,value,headers={})=>{
      res.writeHead(code,{'Content-Type':'application/json',...headers});
      res.end(JSON.stringify(value));
    };
    try { route(req,Buffer.concat(chunks),send); }
    catch(e) { error=e; send(500,{message:'Private response body'}); }
  });
});

async function cli(args, exit=0, credential=token) {
  const command = ['--repo',repo,'--json','--log-dir',logs,...args,'--repository','acme/demo',
    '--token-env','ROCKET_TEST_TOKEN','--fixture-api-port',String(port)];
  const before = state.writes.length;
  const result = await new Promise(resolve=>execFile(exe,command,{env:{...env,ROCKET_TEST_TOKEN:credential},
    windowsHide:true,timeout:60000},(err,out,stderr)=>resolve({err,out,stderr})));
  if (error) throw error;
  const {err,out,stderr} = result;
  assert(!(out+stderr).includes(credential));
  assert(!out.includes('Private response body'));
  assert.equal(err ? err.code : 0,exit,out+'\n'+stderr);
  const value = JSON.parse(out);
  assert.equal(value.schema_version,1);
  assert.equal(value.command,args.slice(0,2).join('-')+(args.includes('--preview')?'-preview':''));
  assert.equal(state.writes.length-before, value.data?.remote_outcome==='confirmed'||value.data?.remote_outcome==='unknown' ? 1 : 0);
  if (value.data?.remote_outcome) assert.equal(value.data.automatic_retry,false);
  return value;
}
async function preview(args) {
  const {data} = await cli([...args,'--preview']);
  assert.equal(data.remote_outcome,'not_attempted');
  assert.equal(data.preview.commit,head);
  assert.match(data.preview.review_sha256,/^[a-f0-9]{64}$/);
  return data.preview;
}
const submit = (args,p,exit=0)=>cli([...args,'--expect-review',p.review_sha256],exit);
async function stale(args,p) {
  const value=await submit(args,p,1);
  assert.equal(value.error.code,'workflow_review_stale');
  assert.equal(value.data.remote_outcome,'not_attempted');
}
async function unknown(args,p) {
  const value=await submit(args,p,1);
  assert.equal(value.error.code,'hosting_outcome_unknown');
  assert.equal(value.data.remote_outcome,'unknown');
}
async function test() {
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  port = server.address().port;
  const run = ['actions','run','macos-arm64.yml','--ref','main','--input','architecture=arm64','--input','checks=followups'];
  const create = ['release','create',tag,'--target','main','--title','Rocket 1.2.3','--notes-file',notes];
  const upload = ['release','upload','42',file];
  const publish = ['release','publish','42','--latest'];

  await cli([...run,'--preview'],1,'not-a-fixture-token');
  assert.equal(requests,0);
  const action = await preview(run);
  assert.equal(action.workflow_id,88);
  assert.equal(action.workflow_url,'https://github.com/acme/demo/blob/'+head+'/.github/workflows/macos-arm64.yml');
  assert.equal(action.inputs.architecture,'arm64');
  assert.equal((await preview(['actions','run','88','--ref','baseline'])).ref_type,'tag');
  state.branch=other; await stale(run,action); state.branch=head;
  state.changeBranch=2;
  assert.equal((await submit(run,action,1)).error.code,'workflow_review_stale');
  state.branch=head;
  state.login='somebody'; await stale(run,action); state.login='maintainer';
  state.repoId++; await stale(run,action); state.repoId--;
  await stale([...run.slice(0,-1),'checks=platform'],action);
  state.workflowState='disabled_manually'; await cli([...run,'--preview'],1); state.workflowState='active';
  state.ambiguous=head; await cli([...run,'--preview'],1); state.ambiguous=null;
  state.runHead=other; await unknown(run,action); state.runHead=head;
  state.redirect=true; await unknown(run,action); state.redirect=false;
  assert.equal((await submit(run,action)).data.result.run_id,123);
  console.log('PASS actions run, annotated tags, input/ref/account/repository pins, redirects and wrong-run detection');

  const release = await preview(create);
  assert.equal(release.draft,true);
  assert.equal(release.notes,body);
  fs.writeFileSync(notes,body+'edited'); await stale(create,release);
  fs.writeFileSync(notes,'ghp_'+'a'.repeat(36)); await cli([...create,'--preview'],1);
  fs.writeFileSync(notes,body);
  state.tag=other; await cli([...create,'--preview'],1); state.tag=null;
  state.releasePage2=[{tag_name:tag}]; await cli([...create,'--preview'],1); state.releasePage2=[];
  assert.deepEqual((await submit(create,release)).data.result,{release_id:42,draft:true});
  await cli([...create,'--preview'],1);
  console.log('PASS release create, notes, secret blocking, existing tags and paginated draft detection');

  const transfer = await preview(upload);
  assert.equal(transfer.upload.sha256,sha(bytes));
  assert.equal(transfer.upload.size,bytes.length);
  fs.writeFileSync(file,Buffer.alloc(bytes.length)); await stale(upload,transfer); fs.writeFileSync(file,bytes);
  state.draft.upload_url='https://elsewhere.invalid/collect'; await cli([...upload,'--preview'],1);
  state.draft.upload_url=uploadUrl;
  state.badDigest=true; await unknown(upload,transfer); state.badDigest=false;
  state.publishDuringUpload=true; await unknown(upload,transfer); state.publishDuringUpload=false;
  state.draft.draft=true;
  state.changeSource=2;
  const uploaded = (await submit(upload,transfer)).data.result.asset;
  assert.equal(uploaded.sha256,sha(bytes));
  assert.equal(fs.readFileSync(file,'utf8'),'replaced after snapshot');
  fs.writeFileSync(file,bytes);
  await cli([...upload,'--preview'],1);
  console.log('PASS release upload, byte-for-byte binary transfer, changed file, unsafe URL, checksum mismatch and overwrite refusal');

  const reviewed = await preview(publish);
  assert.deepEqual(reviewed.assets,[uploaded]);
  await stale(publish.slice(0,-1),reviewed);
  state.draft.body+='edited'; await stale(publish,reviewed); state.draft.body=body;
  state.assets[0].label='Different link'; await stale(publish,reviewed); state.assets[0].label=null;
  state.extra=[{...state.assets[0],name:'other.zip',id:999}]; await stale(publish,reviewed);
  state.extra[0].state='starter'; await cli([...publish,'--preview'],1); state.extra=[];
  state.draft.prerelease=true; await cli([...publish,'--preview'],1); state.draft.prerelease=false;
  assert.deepEqual((await submit(publish,reviewed)).data.result,{release_id:42,draft:false});
  await cli([...publish,'--preview'],1);
  await cli([...upload,'--preview'],1);
  console.log('PASS release publish, all asset pages, metadata drift, prerelease/latest and draft-only protection');

  const log = fs.readFileSync(path.join(logs,'rocket.jsonl'),'utf8');
  for (const part of [token,'Private fixture notes','Rocket-win.zip','architecture=arm64','ghp_']) {
    assert(!log.includes(part),'sensitive details in diagnostics');
  }
  for (const op of ['actions-run','release-create','release-upload','release-publish']) assert(log.includes(op));
  assert(!fs.readdirSync(tmp).some(n=>n.startsWith('rocket-request-')));
  console.log('PASS diagnostic redaction and snapshot cleanup');
}
test().catch(e=>{ console.error(e);process.exitCode=1; }).finally(()=>server.close());
