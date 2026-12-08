'use strict';
// Exercise a real unavailable service, not a fabricated AppKit response. No
// system configuration changes, other users' processes or learned words.
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),assert=require('node:assert/strict'),readline=require('node:readline');
assert.equal(process.platform,'darwin');assert.equal(process.env.GITHUB_ACTIONS,'true');
assert.equal(process.env.ROCKET_MACOS_SANDBOX_DISPOSABLE_USER,'1');assert.notEqual(process.getuid(),0);
const out=fs.realpathSync(process.argv[2]),exe=path.join(out,'rocket-mcp');
const report={passed:false,phases:[],native:[]};let child,paused=[];
const ps=pid=>cp.execFileSync('/bin/ps',['-p',String(pid),'-o','uid=,comm='],{encoding:'utf8',timeout:5000}).trim();
function resume(){for(const item of paused){try{assert.equal(ps(item.pid),item.identity);process.kill(item.pid,'SIGCONT')}catch(e){report.resume_error=e.message;throw e}}paused=[]}
async function run(){try{
 child=cp.spawn(exe,[],{env:{...process.env,ROCKET_SPELL_OBSERVE:'1',DYLD_INSERT_LIBRARIES:path.join(out,'observer.dylib')},stdio:['pipe','pipe','pipe']});
 const exited=new Promise(resolve=>child.once('close',(code,signal)=>resolve({code,signal})));let stderr='';child.stderr.on('data',part=>{stderr+=part;assert(stderr.length<1048576)});
 const lines=readline.createInterface({input:child.stdout,crlfDelay:Infinity});const queue=[];let waiter;
 lines.on('line',line=>{queue.push(JSON.parse(line));if(waiter){waiter();waiter=null}});
 async function phase(name){let timer;try{await Promise.race([new Promise(resolve=>{if(queue.length)resolve();else waiter=resolve}),new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('Timed out at '+name)),30000)})]);const row=queue.shift();assert.equal(row.phase,name);report.phases.push(row);return row}finally{clearTimeout(timer)}}
 assert.equal((await phase('warm')).result,3);
 const pids=cp.execFileSync('/usr/bin/pgrep',['-x','-u',String(process.getuid()),'AppleSpell'],{encoding:'utf8',timeout:5000}).trim().split(/\s+/).map(Number);
 assert(pids.length>0&&pids.length<=4&&pids.every(Number.isSafeInteger));
 for(const pid of pids){const identity=ps(pid);assert.match(identity,new RegExp('^'+process.getuid()+'\\s+/System/Library/Services/AppleSpell\\.service/Contents/MacOS/AppleSpell$'));paused.push({pid,identity});process.kill(pid,'SIGSTOP')}
 child.stdin.write('paused\n');assert.equal((await phase('paused')).result,-1);resume();child.stdin.write('resumed\n');
 assert((await phase('resumed')).result>0);
 const result=await exited;assert.equal(result.code,0);assert.equal(result.signal,null);
 report.native=stderr.split(/\r?\n/).filter(l=>l.startsWith('ROCKET_SPELL_TRACE ')).map(l=>JSON.parse(l.slice(19)));
 report.timeouts=stderr.split(/\r?\n/).filter(l=>/NSSpellServer.*timed out/.test(l)).map(l=>l.replace(/^.*NSSpellServer/,'NSSpellServer'));
 assert(report.timeouts.length>0,'Did not exercise an actual service timeout');report.passed=true;
}catch(e){report.error=e.stack;process.exitCode=1}finally{
 try{resume()}catch(e){report.passed=false;process.exitCode=1}
 if(child&&child.exitCode===null&&child.signalCode===null)child.kill('SIGTERM');
 fs.writeFileSync(path.join(out,'timeout.json'),JSON.stringify(report,null,2),{flag:'wx'});
 console.log(JSON.stringify(report));
}}
run().catch(e=>{console.error(e.message);process.exitCode=1});
