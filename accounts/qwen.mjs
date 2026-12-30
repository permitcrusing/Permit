import {spawn} from 'node:child_process';
import {join,dirname,resolve,isAbsolute,delimiter} from 'node:path';
import fs from 'node:fs';
import {setTimeout as sleep} from 'node:timers/promises';
import {random,Message} from './oauth.mjs';

export function qwenCommand(){
  const explicit=process.env.PERMIT_QWEN_BIN;
  const win=process.platform==='win32';
  if(explicit&&isAbsolute(explicit)&&fs.existsSync(explicit)){
    if(/\.[cm]?js$/i.test(explicit))return [process.execPath,explicit];
    if(!win||/\.exe$/i.test(explicit))return [explicit];
  }
  const dirs=[...(process.env.PATH||'').split(delimiter),dirname(process.execPath)];
  if(process.env.APPDATA)dirs.push(join(process.env.APPDATA,'npm'));
  for(const d of dirs.filter(x=>isAbsolute(x))){
    try{
      const p=join(d,win?'qwen.exe':'qwen');
      if(fs.statSync(p,{throwIfNoEntry:false})?.isFile())return [p];
      const root=join(d,'node_modules','@qwen-code','qwen-code');
      const pack=JSON.parse(fs.readFileSync(join(root,'package.json'),'utf8'));
      const entry=resolve(root,typeof pack.bin==='string'?pack.bin:pack.bin.qwen);
      if(pack.name==='@qwen-code/qwen-code'&&fs.statSync(entry).isFile())return [process.execPath,entry];
    }catch{}
  }
}
function homeFor(dir,id){
  if(!/^[a-zA-Z0-9_-]{43}$/.test(id))throw new Message('Неверный профиль.');
  return join(dir,'qwen-'+id);
}
export function unlinkQwen(dir,id){
  fs.rmSync(homeFor(dir,id),{recursive:true,force:true,maxRetries:3});
}
export function safeQwenURL(url){
  let u;
  try{u=new URL(url)}catch{}
  if(!u||!['https://chat.qwen.ai','https://qwen.ai','https://auth.qwen.ai','https://account.qwen.ai'].includes(u.origin)||u.username||u.password)
    throw new Message('Адрес авторизации Qwen не распознан. Вход остановлен.');
  return u.href;
}
const fail='Qwen Code не ответил. Нужна актуальная версия с поддержкой входа через подписку.';
function cli(dir,id,args,signal,extra={}){
  const bin=qwenCommand();
  if(!bin)throw new Message('Установи Qwen Code, затем перезапусти Permit!.');
  const home=homeFor(dir,id),cwd=join(home,'workspace');
  fs.mkdirSync(cwd,{recursive:true,mode:0o700});
  const env={};
  for(const [k,v] of Object.entries(process.env)){
    if(/^(path|systemroot|windir|comspec|pathext|temp|tmp|tmpdir|lang|locales?|programfiles|programfiles\(x86\)|programdata|https?_proxy|no_proxy|node_extra_ca_certs)$/i.test(k))env[k]=v;
  }
  Object.assign(env,{HOME:home,USERPROFILE:home,APPDATA:join(home,'roaming'),LOCALAPPDATA:join(home,'local'),
    XDG_CONFIG_HOME:join(home,'config'),NO_COLOR:'1',...extra});
  const child=spawn(bin[0],[...bin.slice(1),...args],{cwd,env,signal,windowsHide:true,stdio:['pipe','pipe','pipe']});
  child.stdin.on('error',()=>{});
  return {child,cwd};
}
async function address(child){
  return new Promise((ok,failStart)=>{
    let buf='';
    const timer=setTimeout(()=>reject(),25000);
    function reject(){clearTimeout(timer);failStart(new Message(fail))}
    const take=b=>{
      buf=(buf+b).slice(-4096);
      const m=buf.match(/listening on (http:\/\/127\.0\.0\.1:\d{1,5})\b/i);
      if(m){clearTimeout(timer);ok(m[1])}
    };
    child.stdout.on('data',take);child.stderr.on('data',take);
    child.once('error',reject);child.once('exit',reject);
  });
}
export async function qwenFlow(api,cwd,onUrl,signal,delay=1400){
  let flow=await api('/auth/subscription/flows?paywallScene=cli',{});
  flow=flow.flow||flow;
  const id=flow.id;
  if(!/^[a-z0-9_-]{1,160}$/i.test(id||''))throw new Message(fail);
  for(;;){
    signal.throwIfAborted();
    if(flow.authorizationUrl)onUrl(safeQwenURL(flow.authorizationUrl));
    const status=flow.status||flow.state||flow.phase;
    if(status==='ready')break;
    if(['error','failed','expired','cancelled','canceled','denied'].includes(status))
      throw new Message('Qwen не подтвердил доступ. Проверь подписку и повтори вход.');
    await sleep(delay,undefined,{signal});
    const result=await api('/auth/subscription/flows/'+id);
    flow=result.flow||result;
  }
  const ws=await api('/workspaces');
  const list=Array.isArray(ws)?ws:ws.workspaces||[];
  const primary=list.find(x=>x.primary||x.isPrimary||x.cwd===cwd)||list[0];
  const workspace=primary?.workspaceId||primary?.id||ws.primaryWorkspaceId||cwd;
  const result=await api('/workspaces/'+encodeURIComponent(workspace)+'/auth/subscription',{flowId:id});
  if(result?.success===false||result?.error)throw new Message(fail);
}
export async function qwenLogin(dir,id,onUrl,signal){
  const key=random();
  const {child,cwd}=cli(dir,id,['serve','--hostname','127.0.0.1','--port','0','--require-auth','--no-web'],signal,{QWEN_SERVER_TOKEN:key});
  child.stdin.end();
  try{
    const origin=await address(child);
    async function api(route,form){
      const response=await fetch(origin+route,{method:form?'POST':'GET',body:form?JSON.stringify(form):undefined,
        redirect:'error',signal:AbortSignal.any([signal,AbortSignal.timeout(20000)]),
        headers:{authorization:'Bearer '+key,'Content-Type':'application/json'}});
      if(!response.ok)throw new Message(fail+' HTTP '+response.status+'.');
      return response.status===204?{}:response.json();
    }
    await qwenFlow(api,cwd,onUrl,signal);
  }finally{child.kill()}
}
export async function qwenChat(dir,id,history,signal){
  const {child}=cli(dir,id,['--safe-mode','--max-tool-calls','0','--max-session-turns','1',
    '--approval-mode','plan','--output-format','text','-p','Answer the last user message from the JSON conversation on stdin in their language. Text only. Do not use any tools.'],signal);
  return new Promise((ok,reject)=>{
    let text='';
    child.stderr.resume();child.stdout.setEncoding('utf8');
    child.stdout.on('data',s=>{text+=s;if(text.length>524288)child.kill()});
    child.once('error',()=>reject(new Message(fail)));
    child.once('close',code=>{
      if(code!==0||!text.trim()||text.length>524288)reject(new Message('Qwen Code не завершил запрос. Проверь доступ к подписке или войди заново.'));
      else ok(text.trim());
    });
    child.stdin.end(JSON.stringify(history));
  });
}
