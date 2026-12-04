// Tiny store-only ZIP writer and synthetic installation fixtures. No downloads.
'use strict';
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),crypto=require('node:crypto');
const {windows,exe}=require('./platform.cjs');
// BINARIES in crates/rocket-ui/src/app_updates/package.rs; Linux has no terminal host.
const binaries=windows?['rocket.exe','rocket-mcp.exe','rocket-cli.exe','rocket-rebase-editor.exe','rocket-terminal-host.exe','rocket-lua-host.exe','rocket-ssh.exe']:['rocket','rocket-mcp','rocket-cli','rocket-rebase-editor','rocket-lua-host','rocket-ssh'];
const entrypoint=binaries[0],platform=windows?'windows-x64':'linux-x64';
const sha=data=>crypto.createHash('sha256').update(data).digest('hex');
function inventory(root){const result={};function visit(dir){for(const e of fs.readdirSync(dir,{withFileTypes:true})){const p=path.join(dir,e.name);if(e.isDirectory())visit(p);else if(e.isFile())result[path.relative(root,p).replaceAll('\\','/')]=sha(fs.readFileSync(p));else throw Error('Unexpected fixture link')}}visit(root);return result}
function probe(root,version){const dest=path.join(root,exe('probe-'+version));cp.execFileSync('rustc',[path.resolve('tools/helpers/app-update-probe.rs'),'--edition','2024','-C','debuginfo=0','-o',dest],{env:{...process.env,ROCKET_UPDATE_PROBE_VERSION:version},windowsHide:true,stdio:'pipe'});return fs.readFileSync(dest)}
function bundle(version,executable){const files={};for(const name of binaries)files[name]=name===entrypoint?executable:Buffer.from('Synthetic helper '+name);files['資料/README.md']=Buffer.from('Synthetic release '+version);const records=Object.entries(files).map(([name,data])=>({path:name,sha256:sha(data),size:data.length}));files['rocket-update.json']=Buffer.from(JSON.stringify({schema:1,version,platform,entrypoint,files:records}));files['SHA256SUMS.txt']=Buffer.from(Object.entries(files).map(([name,data])=>sha(data)+'  '+name+'\n').join(''));return files}
function writeBundle(root,files){fs.mkdirSync(root,{recursive:true});for(const [name,bytes]of Object.entries(files)){const p=path.join(root,name);fs.mkdirSync(path.dirname(p),{recursive:true});fs.writeFileSync(p,bytes);if(binaries.includes(name))fs.chmodSync(p,0o755)}}
function crc(bytes){let c=0xffffffff;for(const b of bytes){c^=b;for(let n=0;n<8;n++)c=(c>>>1)^((c&1)?0xedb88320:0)}return (c^0xffffffff)>>>0}
function zip(files){let offset=0;const local=[],central=[];for(const [name,bytes]of Object.entries(files)){const filename=Buffer.from(name),l=Buffer.alloc(30),c=Buffer.alloc(46),checksum=crc(bytes);l.writeUInt32LE(0x04034b50);l.writeUInt16LE(20,4);l.writeUInt16LE(0x800,6);l.writeUInt32LE(checksum,14);l.writeUInt32LE(bytes.length,18);l.writeUInt32LE(bytes.length,22);l.writeUInt16LE(filename.length,26);local.push(l,filename,bytes);c.writeUInt32LE(0x02014b50);c.writeUInt16LE(20,4);c.writeUInt16LE(20,6);c.writeUInt16LE(0x800,8);c.writeUInt32LE(checksum,16);c.writeUInt32LE(bytes.length,20);c.writeUInt32LE(bytes.length,24);c.writeUInt16LE(filename.length,28);c.writeUInt32LE(offset,42);central.push(c,filename);offset+=l.length+filename.length+bytes.length}const directory=Buffer.concat(central),end=Buffer.alloc(22),count=Object.keys(files).length;end.writeUInt32LE(0x06054b50);end.writeUInt16LE(count,8);end.writeUInt16LE(count,10);end.writeUInt32LE(directory.length,12);end.writeUInt32LE(offset,16);return Buffer.concat([...local,directory,end])}
function release(version, archive) {
  const name = 'Rocket-' + version + '-' + platform + (windows ? '.zip' : '.tar.gz');
  const assets = [{id:7, name, state:'uploaded', size:archive.length, digest:'sha256:' + sha(archive)}];
  return {tag_name:'v'+version,draft:false,prerelease:false,html_url:'https://github.com/JasXTD/Rocket/releases/tag/v'+version,body:'Synthetic update 日本語\n\nPRIVATE_UPDATE_NOTES\n'+('Release notes line.\n'.repeat(40)),assets};
}
module.exports={sha,inventory,probe,bundle,writeBundle,zip,release,binaries,entrypoint};
