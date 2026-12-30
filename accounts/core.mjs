// Start the existing Rust service privately. Only local commands are forwarded.
import {spawn} from 'node:child_process';
import fs from 'node:fs';
import {join} from 'node:path';
import {Message} from './oauth.mjs';
export async function core(root){
  const paths=process.platform==='win32'?['target/release/relay-core.exe','engine/relay-core.exe']:['target/release/relay-core'];
  const bin=paths.map(p=>join(root,p)).find(p=>fs.existsSync(p));
  if(!bin)return null;
  const env={RELAY_PORT:'0',RELAY_EPHEMERAL:'1',RELAY_WORKSPACE:root};
  for(const [name,value] of Object.entries(process.env)){
    if(/^(path|systemroot|windir|comspec|pathext|temp|tmp|tmpdir|lang|locales?|programfiles|programfiles\(x86\)|programdata)$/i.test(name))env[name]=value;
  }
  const proc=spawn(bin,['serve'],{env,cwd:root,windowsHide:true,stdio:['ignore','pipe','ignore']});
  let addr;
  try{
    addr=await new Promise((ok,fail)=>{
      const timer=setTimeout(()=>fail(Error()),12000);
      let buf='';
      function end(){clearTimeout(timer);fail(Error())}
      proc.once('error',end);proc.once('exit',end);
      proc.stdout.on('data',v=>{
        buf=(buf+v).slice(-4096);
        const m=buf.match(/(http:\/\/127\.0\.0\.1:\d+)\/#([-\w]{43})/);
        if(m){clearTimeout(timer);ok({origin:m[1],auth:m[2]})}
      });
    });
  }catch{proc.kill();throw new Message('Не удалось запустить локальное ядро Rust. Распакуй архив целиком.')}
  const ask=async (path,body,signal)=>{
    const res=await fetch(addr.origin+path,{method:body?'POST':'GET',body:body?JSON.stringify(body):undefined,signal,
      headers:{'Content-Type':'application/json',Authorization:'Bearer '+addr.auth},redirect:'error'});
    if(!res.ok)throw new Message('Ядро Permit! недоступно. Запусти приложение заново.');
    return res;
  };
  return {
    close(){if(!proc.killed)proc.kill()},
    async files(){return (await (await ask('/api/project')).json()).paths},
    async local(message,signal){
      const response=await ask('/api/chat/stream',{provider:'local',message},signal);
      for(const row of (await response.text()).split('\n')){
        if(!row.startsWith('data: '))continue;
        const e=JSON.parse(row.slice(6));
        if(e.event==='error')throw new Message(e.message);
        if(e.event==='done')return e.text.replace(/^Relay (?=0\.2)/,'Permit! · Rust ');
      }
      throw new Message('Не удалось выполнить локальную команду.');
    }
  };
}
