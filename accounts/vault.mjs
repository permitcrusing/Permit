import fs from 'node:fs';
import {join} from 'node:path';
import {spawnSync} from 'node:child_process';
import {randomBytes,randomUUID,createCipheriv,createDecipheriv} from 'node:crypto';

export function atomic(file, data) {
  const temp=file+'.'+randomUUID()+'.tmp';
  try {
    fs.writeFileSync(temp,data,{flag:'wx',mode:0o600});
    fs.renameSync(temp,file);
  } finally { fs.rmSync(temp,{force:true}); }
}
// DPAPI accepts the current user's data only. Secret bytes travel over anonymous pipes.
function dpapi(buf,seal){
  const ps=join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0','powershell.exe');
  const op=seal?'Protect':'Unprotect';
  const script="$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Security; "+
    "$x=[Convert]::FromBase64String([Console]::In.ReadToEnd());"+
    "$y=[Security.Cryptography.ProtectedData]::"+op+"($x,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser);"+
    "[Console]::Out.Write([Convert]::ToBase64String($y))";
  const r=spawnSync(ps,['-NoLogo','-NonInteractive','-NoProfile','-Command',script],
      {input:buf.toString('base64'),windowsHide:true,timeout:12000});
  if(r.status!==0||!r.stdout?.length) throw Error('DPAPI unavailable');
  return Buffer.from(r.stdout.toString('ascii').trim(),'base64');
}
export function openVault(dir){
  fs.mkdirSync(dir,{recursive:true,mode:0o700});
  if(fs.lstatSync(dir).isSymbolicLink())throw Error('Storage must be a private directory');
  const win=process.platform==='win32';
  if(!win)fs.chmodSync(dir,0o700);
  const file=join(dir,'accounts.bin'),keyfile=join(dir,win?'profile.dpapi':'profile.key');
  if(!fs.existsSync(keyfile)){
    if(fs.existsSync(file))throw Error('Missing local key');
    const master=randomBytes(32);
    fs.writeFileSync(keyfile,win?dpapi(master,true):master,{flag:'wx',mode:0o600});
    master.fill(0);
  }
  const bytes=fs.readFileSync(keyfile);
  const key=win?dpapi(bytes,false):bytes;
  if(key.length!==32)throw Error('Wrong local key');
  const aad=Buffer.from('permit/local-accounts/v1');
  function save(data){
    const iv=randomBytes(12);
    const c=createCipheriv('aes-256-gcm',key,iv);
    c.setAAD(aad);
    const body=Buffer.concat([c.update(JSON.stringify(data),'utf8'),c.final()]);
    atomic(file,Buffer.concat([iv,c.getAuthTag(),body]));
  }
  let data;
  if(fs.existsSync(file)){
    const b=fs.readFileSync(file);
    const d=createDecipheriv('aes-256-gcm',key,b.subarray(0,12));
    d.setAAD(aad);
    d.setAuthTag(b.subarray(12,28));
    data=JSON.parse(Buffer.concat([d.update(b.subarray(28)),d.final()]).toString());
    if(!data.host?.startsWith('urn:uuid:')||!Array.isArray(data.profiles))throw Error('Invalid storage');
  } else {
    data={host:'urn:uuid:'+randomUUID(),profiles:[],issued:null,welcome:false};
    save(data);
  }
  return {data,save:()=>save(data),close:()=>key.fill(0)};
}
