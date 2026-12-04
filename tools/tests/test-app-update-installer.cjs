// Focused installer transaction failures, using only owned stub programs/directories.
'use strict';
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),crypto=require('node:crypto'),assert=require('node:assert/strict');const f=require('./app-update-fixtures.cjs'),platform=require('./platform.cjs');
const folder = platform.windows ? path.resolve('work/mcp-fixtures/update-installer-'+crypto.randomUUID())
  : fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'rocket-installer-'));
fs.mkdirSync(folder, {recursive:true});
const root = fs.realpathSync(folder);
const exe = path.resolve(process.env.ROCKET_UPDATE_INSTALLER_EXE || platform.exe('target/release/rocket'));
const oldExe = f.probe(root,'0.88.0'), newExe = f.probe(root,'9.0.0');
const report = {passed:false,root,exe_hash:f.sha(fs.readFileSync(exe)),cases:[]}, children = new Set();
const delay = ms => new Promise(resolve => setTimeout(resolve,ms));
async function until(fn,label){const end=performance.now()+15000;while(!fn()){assert(performance.now()<end,label+' timeout');await delay(50)}}
function child(program,args){const p=cp.spawn(program,args,{windowsHide:true,stdio:['pipe','pipe','pipe']});children.add(p);p.stdout.resume();p.stderr.resume();return p}
async function end(p){if(p.exitCode===null){p.stdin.end('done\n');await until(()=>p.exitCode!==null,'owned child exit')}children.delete(p)}
async function scenario(name,mode){const installed=async()=>{assert.equal(helper.exitCode,0);const receipt=JSON.parse(fs.readFileSync(path.join(job,'result.json')));assert.equal(receipt.code,'installed');assert.deepEqual(f.inventory(target),incoming);assert.deepEqual(f.inventory(backup),old);assert(!fs.existsSync(stage));assert(!fs.existsSync(lock));await until(()=>fs.existsSync(path.join(job,'restarted')),'new app started');assert.equal(fs.readFileSync(path.join(job,'restarted'),'utf8').split('\n')[0],'9.0.0');children.delete(helper);report.cases.push(name);console.log('PASS '+name)};const dir=path.join(root,name),target=path.join(dir,'installation'),stage=path.join(dir,'.rocket-next-test'),backup=path.join(dir,'.rocket-previous-test'),lock=path.join(dir,'.installation.rocket-update-lock'),job=path.join(dir,'job');fs.mkdirSync(job,{recursive:true,mode:0o700});f.writeBundle(target,f.bundle('0.88.0',oldExe));
 const version=mode==='older-version'?'0.1.0':'9.0.0';
 const payload=f.bundle(version,mode==='bad-image'?Buffer.from('not a PE image'):newExe);
 if(mode==='bad-file-digest'){
  const original=f.sha(payload['rocket-update.json']),manifest=JSON.parse(payload['rocket-update.json']);
  manifest.files.find(file=>file.path===f.entrypoint).sha256='0'.repeat(64);
  payload['rocket-update.json']=Buffer.from(JSON.stringify(manifest));
  payload['SHA256SUMS.txt']=Buffer.from(payload['SHA256SUMS.txt'].toString().replace(original,f.sha(payload['rocket-update.json'])));
 }
 f.writeBundle(stage,payload);if(mode==='bad-image'&&!platform.windows)fs.chmodSync(path.join(stage,f.entrypoint),0o644);const old=f.inventory(target),incoming=f.inventory(stage),parent=child(process.execPath,['-e',"process.stdin.once('data',()=>process.exit(0));process.stdin.resume()"]);fs.writeFileSync(lock,job);const plan={schema:1,target,stage,backup,lock,old,new:incoming,parent:parent.pid,version,repositories:[]};if(mode==='outside-stage')plan.stage=path.join(root,'unrelated');const planFile=path.join(job,'install.json');fs.writeFileSync(planFile,JSON.stringify(plan));const helper=child(exe,['--rocket-apply-update',planFile]);let holder;
 if(mode==='outside-stage'){await until(()=>helper.exitCode!==null,'invalid plan rejected');assert.notEqual(helper.exitCode,0);assert.deepEqual(f.inventory(target),old);assert(!fs.existsSync(backup));await end(parent)}else{
  await until(()=>fs.existsSync(path.join(job,'ready'))||helper.exitCode!==null,'helper ready');assert.equal(helper.exitCode,null);
  if(mode==='cancel'){fs.writeFileSync(path.join(job,'cancel'),'cancel')}else if(mode!=='unapproved'){fs.writeFileSync(path.join(job,'approved.json'),JSON.stringify({install:true}))}
  if(mode==='changed-stage')fs.appendFileSync(path.join(stage,f.entrypoint),'external edit');
  if(mode==='changed-target')fs.appendFileSync(path.join(target,'資料/README.md'),'external edit');
  const expected=f.inventory(target);
  if(mode==='locked'){holder=child(path.join(root,platform.exe('probe-0.88.0')),['--hold-directory',target]);let ready=false;holder.stdout.on('data',chunk=>{if(chunk.toString().includes('ready'))ready=true});await until(()=>ready,'directory lock')}
  if(mode!=='cancel')await end(parent);
  await until(()=>helper.exitCode!==null,'installer outcome');if(mode==='install'){await installed();return}assert.notEqual(helper.exitCode,0);const receipt=JSON.parse(fs.readFileSync(path.join(job,'result.json')));const code=mode==='bad-image'?'rolled_back':['cancel','unapproved'].includes(mode)?'cancelled':'unchanged';assert.equal(receipt.code,code);assert.deepEqual(f.inventory(target),expected);assert(!fs.existsSync(backup));assert(fs.existsSync(stage));assert(!fs.existsSync(lock));if(mode==='cancel'){assert.equal(parent.exitCode,null);assert(!fs.existsSync(path.join(job,'restarted')));await end(parent)}else{await until(()=>fs.existsSync(path.join(job,'restarted')),'old app reopened');assert.equal(fs.readFileSync(path.join(job,'restarted'),'utf8').split('\n')[0],'0.88.0')}if(holder)await end(holder);
 }children.delete(helper);report.cases.push(name);console.log('PASS '+name)
}
(async()=>{try{for(const [name,mode]of [['cancel before parent closes','cancel'],['missing user approval','unapproved'],['prepared files changed externally','changed-stage'],['installed files changed externally','changed-target'],...(platform.windows?[['installation locked by another process','locked']]:[]),['bad executable rolls back and reopens old app','bad-image'],['transaction path outside installation rejected','outside-stage'],['staged file digest disagrees with manifest','bad-file-digest'],['older staged version refused','older-version'],['approved update installs and restarts without a signing key','install']])await scenario(name,mode);report.passed=true}catch(e){report.error=e.stack;console.error(e.stack);process.exitCode=1}finally{for(const p of children)try{await end(p)}catch{if(p.exitCode===null){if(platform.windows)cp.execFileSync('taskkill',['/PID',String(p.pid),'/T','/F'],{windowsHide:true,stdio:'pipe'});else p.kill('SIGKILL')}report.forced_cleanup=true;report.passed=false;process.exitCode=1}fs.writeFileSync(path.join(root,'result.json'),JSON.stringify(report,null,2));if(fs.existsSync('tools/maintenance/app-updates-20261101'))fs.writeFileSync('tools/maintenance/app-updates-20261101/installer-latest.json',JSON.stringify(report,null,2));console.log('Evidence: '+root)}})();
