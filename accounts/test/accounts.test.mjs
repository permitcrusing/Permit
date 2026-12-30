import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync,rmSync,statSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {newDouble,localTestDir} from './double.mjs';
import {serve} from '../server.mjs';
import {access} from '../oauth.mjs';
import {openVault} from '../vault.mjs';
import {qwenFlow,safeQwenURL} from '../qwen.mjs';
async function start(t,ttl){
 const dir=localTestDir(),d=newDouble(),{conf}=d;
 let app=await serve({dir,root:dir,...d,ttl});
 t.after(()=>{app.close();rmSync(dir,{recursive:true,force:true})});
 async function api(path,body,more={}){
   const res=await fetch(app.origin+'/api/'+path,{method:body?'POST':'GET',headers:{
    Authorization:'Bearer '+new URL(app.url).hash.slice(1),'Content-Type':'application/json',...more},body:body?JSON.stringify(body):undefined});
   const text=await res.text();
   assert.doesNotMatch(text,/fixture-access-|fixture-refresh-|fixture-config|local-subject|hidden-model/);
   return {code:res.status,cookie:res.headers.get('set-cookie')?.split(';')[0],
     body:text.startsWith('data:')?text.trim().split('\n\n').map(x=>JSON.parse(x.slice(5))):JSON.parse(text)};
 }
 async function login(provider='openai',fresh=false){
  const init=await api('login',{provider,fresh});
  assert.equal(init.code,200);
  const a=new URL(init.body.url),q=a.searchParams;
  assert.equal(a.origin,provider==='openai'?'https://auth.openai.com':'https://accounts.google.com');
  assert.equal(q.get('code_challenge_method'),'S256');
  assert.equal(q.get('response_type'),'code');assert.ok(q.get('state').length>32);
  assert.ok(!q.has('client_secret')&&!q.has('access_token'));
  conf.nonce=q.get('nonce');conf.challenge=q.get('code_challenge');
  const callback=async(extra={},cookie=init.cookie)=>{
    const dest=new URL(q.get('redirect_uri'));
    dest.search=new URLSearchParams({state:q.get('state'),code:'fixture-code',
      ...(provider==='openai'?{client_id:'oaiapp_fixture'}:{}),...extra});
    return fetch(dest,{headers:{Cookie:cookie},redirect:'manual'});
  };
  return {callback,q,status:async()=>(await api('login?id='+init.body.id)).body,id:init.body.id};
 }
 async function connect(p='openai'){
   const flow=await login(p);
   const r=await flow.callback();
   assert.equal(r.status,303);
   const state=await flow.status();
   assert.equal(state.phase,'done',state.message);
   assert.equal(r.headers.get('location'),'/complete');
   return flow;
 }
 return {dir,conf,api,login,connect,origin:()=>app.origin,
  async restart(){app.close();app=await serve({dir,root:dir,...d,ttl})}};
}
test('real loopback HTTP denies anonymous, cross-origin and password submissions',async t=>{
 const h=await start(t);
 assert.equal((await h.api('accounts',null,{Authorization:''})).code,401);
 assert.equal((await h.api('accounts',null,{Origin:'https://example.invalid'})).code,403);
 for(const key of ['password','api_key','token','endpoint','user_id'])assert.equal((await h.api('login',{provider:'openai',[key]:'ignored'})).code,400);
 assert.equal((await h.api('login',{provider:'__proto__'})).code,400);
 const doc=await (await fetch(h.origin()+'/')).text();
 assert.match(doc,/Permit!/);assert.doesNotMatch(doc,/type="password"|id="key"/);
});
test('integrated registration, model visibility, signed identity, UTF-8 SSE, context',async t=>{
 const h=await start(t);const f=await h.connect();
 assert.equal(f.q.get('agent_name_hint'),'Permit!');assert.equal(f.q.get('client_id'),'dynamic_agent_client');
 assert.equal((await f.callback()).status,403);
 const r=await h.api('accounts');assert.equal(r.body.profiles[0].models.length,2);
 assert.equal((await h.api('model',{provider:'openai',model:'hidden-model'})).code,400);
 assert.equal((await h.api('model',{provider:'openai',model:'other-model'})).body.model,'other-model');
 assert.equal((await h.api('chat',{provider:'openai',message:'Тест'})).body.at(-1).text,'Я на связи.');
 await h.api('chat',{provider:'openai',message:'Дальше'});
 assert.equal(h.conf.history.at(-1)[0].content,'Тест');
 await h.api('clear',{});await h.api('chat',{provider:'openai',message:'После очистки'});
 assert.equal(h.conf.history.at(-1).length,1);
});
test('wrong browser, wrong state, denied consent and cancel never exchange a code',async t=>{
 const h=await start(t),f=await h.login();
 assert.equal((await f.callback({state:'no'})).status,403);
 assert.equal((await f.callback({},'fake=1')).status,403);
 assert.equal((await h.api('login',{provider:'google'})).code,409);
 await f.callback({error:'access_denied'});
 assert.equal((await f.status()).phase,'error');
 const b=await h.login();await h.api('login/cancel',{id:b.id});
 assert.equal((await b.callback()).status,403);
 assert.equal(h.conf.exchanges,0);
});
test('time-limited authorization and cancel during exchange never activate the profile',async t=>{
 const h=await start(t,200);
 const a=await h.login();await wait(250);assert.equal((await a.callback()).status,403);
 const f=await h.login();h.conf.delay=80;
 const r=f.callback();await wait(25);await h.api('login/cancel',{id:f.id});await r;
 assert.equal((await h.api('accounts')).body.profiles.length,0);
});
for(const [field,value] of [['nonce','incorrect'],['aud','another-app'],['exp',1],['iss','https://invalid.example']]){
 test('untrusted identity refused: '+field,async t=>{
   const h=await start(t);h.conf.claims[field]=value;
   const f=await h.login();await f.callback();
   assert.equal((await f.status()).phase,'error');assert.equal((await h.api('accounts')).body.profiles.length,0);
 });
}
test('missing consent or no usable models is not shown as connected',async t=>{
 const h=await start(t);h.conf.noScope=true;
 let f=await h.login();await f.callback();assert.equal((await f.status()).phase,'error');
 h.conf.noScope=false;h.conf.empty=true;
 f=await h.login();await f.callback();assert.equal((await f.status()).phase,'error');
 assert.equal((await h.api('accounts')).body.profiles.length,0);
});
test('new process reads encrypted profiles, refreshes, revokes and reuses host and issued ID',async t=>{
 const h=await start(t);const f=await h.connect();await h.api('welcome',{});
 const file=join(h.dir,'accounts.bin');
 assert.equal(readFileSync(file).includes('fixture-access'),false);
 if(process.platform!=='win32')assert.equal(statSync(file).mode&0o777,0o600);
 await h.restart();const a=await h.api('accounts');
 assert.equal(a.body.profiles[0].provider,'openai');assert.equal(a.body.first,false);
 h.conf.unauthorized=true;assert.equal((await h.api('refresh',{provider:'openai'})).code,200);
 assert.equal(h.conf.refresh,1);
 assert.equal((await h.api('disconnect',{provider:'openai'})).body.remote,true);
 assert.equal(h.conf.revocations,1);
 await h.restart();
 const again=await h.login();
 assert.equal(again.q.get('client_id'),'oaiapp_fixture');assert.equal(again.q.has('agent_name_hint'),false);
 assert.equal(again.q.get('ext_agent_host_id'),f.q.get('ext_agent_host_id'));
 await again.callback({client_id:'oaiapp_other'});assert.equal((await again.status()).phase,'error');
 const switcher=await h.login('openai',true);assert.equal(switcher.q.get('client_id'),'dynamic_agent_client');
});
test('Google OAuth, detached histories, manual fallback then opt-in, no file forwarding',async t=>{
 const h=await start(t);await h.connect();await h.connect('google');
 assert.equal((await h.api('chat',{provider:'google',message:'Gemini'})).body.at(-1).text,'Ответ Gemini.');
 h.conf.limited=true;
 let r=await h.api('chat',{provider:'openai',message:'try'});
 assert.equal(r.body.at(-1).alternate,'google');assert.equal(h.conf.attempts.at(-1),'openai');
 await h.api('auto',{auto:true});
 r=await h.api('chat',{provider:'openai',message:'try again'});
 assert.equal(r.body.at(-1).provider,'google');
 assert.equal(h.conf.history.at(-1).some(x=>x.parts[0].text==='try'),false);
 r=await h.api('chat',{provider:'openai',message:'file',attachment:'README.md'});
 assert.equal(r.body.at(-1).kind,'error');assert.equal(h.conf.attempts.at(-1),'openai');
 assert.equal((await h.api('chat',{provider:'google',message:'read',attachment:'../.env'})).code,400);
});
test('incomplete result never enters conversation memory',async t=>{
 const h=await start(t);await h.connect();h.conf.truncate=true;
 assert.equal((await h.api('chat',{provider:'openai',message:'first'})).body.at(-1).kind,'error');
 h.conf.truncate=false;await h.api('chat',{provider:'openai',message:'second'});
 assert.equal(h.conf.history.at(-1).length,1);
});
test('one refresh operation per account under concurrent access',async()=>{
 const d=newDouble(),p={provider:'openai',auth:{client:'oaiapp_fixture',expires:0,subject:'local-subject',refresh:'fixture-refresh-0'}};
 await Promise.all(Array.from({length:15},()=>access(d.net,p,null,()=>{})));
 assert.equal(d.conf.refresh,1);assert.equal(p.auth.refresh,'fixture-refresh-1');
});
test('vault corruption stops startup without overwriting',()=>{
 const dir=localTestDir();try{
   openVault(dir).close();const f=join(dir,'accounts.bin'),b=readFileSync(f);b[33]^=1;writeFileSync(f,b);
   assert.throws(()=>openVault(dir));assert.deepEqual(readFileSync(f),b);
 }finally{rmSync(dir,{recursive:true,force:true})}
});
test('Qwen browser link allowlist and workspace activation',async()=>{
 assert.throws(()=>safeQwenURL('https://chat.qwen.ai.invalid/'));
 assert.throws(()=>safeQwenURL('http://chat.qwen.ai/'));
 const calls=[];let seen;
 const api=async(path,body)=>{
  calls.push([path,body]);return [{id:'first',status:'pending'},{authorizationUrl:'https://chat.qwen.ai/device',status:'pending'},
    {status:'ready'},{workspaces:[{primary:true,id:'test-id'}]},{success:true}][calls.length-1];
 };
 await qwenFlow(api,'/tmp/test',s=>seen=s,new AbortController().signal,1);
 assert.equal(seen,'https://chat.qwen.ai/device');assert.equal(calls.at(-1)[0],'/workspaces/test-id/auth/subscription');
});
test('Qwen test connection, chat and local unlink',async t=>{
 const h=await start(t);const p=await h.api('login',{provider:'qwen'});
 assert.match(p.body.url,/^https:\/\/chat.qwen.ai/);
 await wait(350);assert.equal((await h.api('accounts')).body.profiles[0].provider,'qwen');
 assert.equal((await h.api('chat',{provider:'qwen',message:'ping'})).body.at(-1).text,'Тест Qwen — ping');
 await h.api('disconnect',{provider:'qwen'});assert.equal((await h.api('accounts')).body.profiles.length,0);
});

test('short and daily request windows are scoped to a profile and survive restarts',async t=>{
 const h=await start(t);
 await h.connect();
 await h.connect('google');
 const probe=async()=>h.api('chat',{provider:'openai',message:'test'});
 for(let i=0;i<5;i++)assert.equal((await probe()).body.at(-1).kind,'done');
 await h.restart();
 const rows=(await h.api('accounts')).body.profiles;
 assert.equal(rows[0].allowance[1].used,5);assert.equal(rows[1].allowance[1].used,0);
 if(rows[0].allowance[0].used===5){
   const r=(await probe()).body.at(-1);
   assert.equal(r.kind,'error');assert.equal(r.alternate,'google');
   assert.equal(h.conf.history.length,5);
 }
});

test('automatic forwarding consent resets when the account list changes',async t=>{
 const h=await start(t);
 await h.connect();
 assert.equal((await h.api('auto',{auto:true})).code,400);
 await h.connect('google');
 assert.equal((await h.api('auto',{auto:true})).code,200);
 await h.api('chat',{provider:'openai',message:'old'});
 await h.api('disconnect',{provider:'google'});
 assert.equal((await h.api('accounts')).body.auto,false);
 await h.connect('google');
 assert.equal((await h.api('accounts')).body.auto,false);
 await h.api('chat',{provider:'openai',message:'new'});
 assert.equal(h.conf.history.at(-1).length,1);
});
test('pending sign-in can be resumed in the same browser and no code appears on the final URL',async t=>{
 const h=await start(t),f=await h.login();
 const j=(await h.api('accounts')).body.login;
 assert.equal(j.id,f.id);
 assert.equal(j.phase,'authorize');
 assert.ok(!j.verifier&&!j.binding);
 const cb=await f.callback();
 assert.equal(cb.headers.get('location'),'/complete');
 assert.match(cb.headers.get('set-cookie'),/Max-Age=0/);
 assert.equal((await h.api('accounts')).body.login,null);
 assert.equal((await f.status()).url,undefined);
 assert.equal((await h.api('login',{provider:'openai'})).code,409);
});
test('disconnect clears local session when remote revocation is refused',async t=>{
 const h=await start(t);
 await h.connect();
 h.conf.revokeStatus=403;
 assert.equal((await h.api('disconnect',{provider:'openai'})).body.remote,false);
 await h.restart();
 assert.equal((await h.api('accounts')).body.profiles.length,0);
 assert.equal((await h.api('chat',{provider:'openai',message:'test'})).code,400);
});
