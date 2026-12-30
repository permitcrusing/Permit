import {randomBytes,createHash,createPublicKey,verify} from 'node:crypto';
import {readFileSync,existsSync} from 'node:fs';
import {join} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';

const oa='https://auth.openai.com', resource='https://api.openai.com/v1';
const gapi='https://generativelanguage.googleapis.com/v1beta';
const gt='https://oauth2.googleapis.com/token';
const oscope='openid profile email offline_access resource.invoke chatgpt.tokens.use.direct';
const gscope='https://www.googleapis.com/auth/cloud-platform';
export const random=()=>randomBytes(32).toString('base64url');
export class Message extends Error{constructor(text,code=400){super(text);this.code=code}}
export function explain(err){return err instanceof Message?err.message:'Не удалось связаться с сервисом. Проверь интернет и повтори вход.'}
function check(v,msg='Сервис вернул неполные данные. Повтори вход.'){if(!v)throw new Message(msg)}
const hash=x=>createHash('sha256').update(x).digest('base64url');
const trueString=x=>typeof x==='string'&&x.length>0&&x.length<65536;
const jwtError='Не удалось подтвердить, что этот ответ пришёл от OpenAI. Вход отменён.';
export function googleConfig(root){
  const file=join(root,'google-client.json');
  if(!existsSync(file))return null;
  try{
    const c=JSON.parse(readFileSync(file,'utf8').replace(/^\uFEFF/,'')).installed;
    if(/^[a-zA-Z0-9_-]+\.apps\.googleusercontent\.com$/.test(c?.client_id)&&
       /^[a-z][a-z0-9-]{4,28}[a-z0-9]$/.test(c?.project_id)&&trueString(c.client_secret))
      return {id:c.client_id,secret:c.client_secret,project:c.project_id};
  }catch{}
  return null;
}
export function begin(provider,origin,v,google,fresh=false){
  const open=provider==='openai';
  check(open||provider==='google');
  if(!open&&!google)throw new Message('Рядом с Permit.cmd нужен файл google-client.json для приложения типа Desktop.');
  const saved=open&&!fresh?v.issued:null;
  const client=open?saved?.client||'dynamic_agent_client':google.id;
  const state=random(),verifier=random(),nonce=random();
  const redirect=origin+(open?'/auth/callback':'/auth/google/callback');
  const url=new URL(open?oa+'/api/accounts/authorize':'https://accounts.google.com/o/oauth2/v2/auth');
  url.search=new URLSearchParams({response_type:'code',client_id:client,redirect_uri:redirect,
    state,code_challenge:hash(verifier),code_challenge_method:'S256',scope:open?oscope:gscope,
    ...(open?{resource,ext_agent_host_id:v.host,nonce,...(!saved?{agent_name_hint:'Permit!'}:{})}:
      {access_type:'offline',prompt:'consent select_account'})});
  return {state,nonce,verifier,redirect,provider,client,saved,url:url.href};
}
async function boundedJSON(res,max=2_000_000){
  let size=0;const chunks=[];
  if(res.body)for await(const chunk of res.body){
    size+=chunk.length;
    check(size<=max);chunks.push(chunk);
  }
  try{return JSON.parse(Buffer.concat(chunks).toString())}catch{throw new Message('Получен некорректный ответ от сервиса.')}
}
function timed(signal,ms=20000){
  return signal?AbortSignal.any([signal,AbortSignal.timeout(ms)]):AbortSignal.timeout(ms);
}
async function verifyIdentity(net,jwt,client,nonce,signal){
  try{
    const parts=jwt.split('.');
    check(parts.length===3&&parts.every(x=>/^[a-zA-Z0-9_-]+$/.test(x)));
    const unpack=x=>JSON.parse(Buffer.from(x,'base64url').toString('utf8'));
    const h=unpack(parts[0]);
    check(h.alg==='RS256'&&trueString(h.kid)&&!h.crit);
    const res=await net(oa+'/.well-known/jwks.json',{signal:timed(signal),redirect:'error'});
    check(res.ok);
    const {keys}=await boundedJSON(res,256000);
    const j=keys.find(k=>k.kid===h.kid&&k.kty==='RSA'&&(!k.use||k.use==='sig')&&(!k.alg||k.alg===h.alg));
    check(j && verify('RSA-SHA256',Buffer.from(parts[0]+'.'+parts[1]),createPublicKey({key:j,format:'jwk'}),Buffer.from(parts[2],'base64url')));
    const c=unpack(parts[1]),now=Date.now()/1000;
    const aud=Array.isArray(c.aud)?c.aud:[c.aud];
    check(c.iss===oa&&trueString(c.sub)&&aud.includes(client));
    if(c.azp!==undefined||aud.length>1)check(c.azp===client);
    check(Number.isFinite(c.exp)&&c.exp>now&&(!c.nbf||c.nbf<=now+30)&&(!c.iat||c.iat<=now+30));
    if(nonce)check(c.nonce===nonce);
    return c.sub;
  }catch{throw new Message(jwtError)}
}
async function exchange(net,provider,client,payload,google,signal,prev,nonce){
  const open=provider==='openai';
  check(open||google?.id===client,'Изменилась конфигурация Google. Подключи его заново.');
  const res=await net(open?oa+'/api/accounts/oauth/token':gt,{
    redirect:'error',method:'POST',signal:timed(signal),
    body:new URLSearchParams({client_id:client,...payload,...(open?{resource}:{client_secret:google.secret})})
  });
  if(!res.ok){
    if(res.status>=500)throw new Message('Сервис авторизации временно недоступен. Попробуй позже.',502);
    throw new Message('Сервис отклонил авторизацию. Начни вход заново.',403);
  }
  const r=await boundedJSON(res,262144);
  check(trueString(r.access_token)&&r.token_type?.toLowerCase()==='bearer'&&Number(r.expires_in)>0);
  const scopes=r.scope?.split(/\s+/)||prev?.scopes||[];
  if(open)check(scopes.includes('chatgpt.tokens.use.direct')&&scopes.includes('resource.invoke'),
      'Вход выполнен, но нет разрешения использовать план ChatGPT. Проверь согласие и доступность функции для аккаунта.');
  else check(scopes.includes(gscope),'Нет доступа к проекту Google Cloud. Разрешение на использование Gemini API не получено.');
  let subject=prev?.subject;
  if(open&&(!prev||r.id_token)){
    const sub=await verifyIdentity(net,r.id_token,client,nonce,signal);
    check(!subject||subject===sub,'Изменился аккаунт ChatGPT. Выполни вход повторно.'); subject=sub;
  }
  const refresh=r.refresh_token||prev?.refresh;
  check(trueString(refresh),'Не получено разрешение на сохранение сеанса. Подключи аккаунт ещё раз.');
  return {client,subject,access:r.access_token,refresh,expires:Date.now()+Number(r.expires_in)*1000,
    scopes};
}
export async function finish(net,job,q,google,signal){
  const once=k=>q.getAll(k).length===1?q.get(k):null;
  check(once('state')===job.state,'Ссылка для входа устарела.');
  check(!q.has('error'),'Вход отменён или разрешение не выдано.');
  const code=once('code');check(trueString(code));
  let client=job.client;
  if(client==='dynamic_agent_client'){
    client=once('client_id');
    check(client&&/^[A-Za-z0-9._-]{4,256}$/.test(client)&&client!=='dynamic_agent_client','OpenAI не завершил регистрацию приложения. Повтори вход.');
  } else if(q.has('client_id'))check(once('client_id')===client,'Ответ предназначен другому приложению.');
  const token=await exchange(net,job.provider,client,{grant_type:'authorization_code',code,
      redirect_uri:job.redirect,code_verifier:job.verifier},google,signal,null,job.nonce);
  check(!job.saved||token.subject===job.saved.subject,'Вернулся другой аккаунт. Выбери «Другой аккаунт» и повтори вход.');
  return token;
}
const locks=new WeakMap();
export async function access(net,p,google,save,signal,force=false){
  if(!force&&p.auth.expires>Date.now()+90000)return p.auth.access;
  if(locks.has(p))return locks.get(p);
  const work=(async()=>{
    const a=await exchange(net,p.provider,p.auth.client,{grant_type:'refresh_token',refresh_token:p.auth.refresh},google,signal,p.auth);
    p.auth=a;save();return a.access;
  })();
  locks.set(p,work);
  try{return await work}finally{locks.delete(p)}
}
export async function revoke(net,p){
  if(!p.auth?.refresh)return false;
  for(let i=0;i<2;++i){
    try{
      const open=p.provider==='openai';
      let url='https://oauth2.googleapis.com/revoke';
      if(open){
        const d=await net(oa+'/.well-known/openid-configuration',{redirect:'error',signal:AbortSignal.timeout(4500)});
        if(!d.ok)throw Error();
        const doc=await boundedJSON(d);
        const endpoint=new URL(doc.revocation_endpoint);
        if(doc.issuer!==oa||endpoint.origin!==oa||endpoint.username||endpoint.password)return false;
        url=endpoint.href;
      }
      const res=await net(url,{method:'POST',redirect:'error',signal:AbortSignal.timeout(4500),
        body:new URLSearchParams({token:p.auth.refresh,...(open?{token_type_hint:'refresh_token',client_id:p.auth.client}:{})})});
      if(res.status===200)return true;
      if(res.status<500)return false;
    }catch{}
    if(!i)await sleep(450);
  }
  return false;
}
async function authorized(net,p,google,save,signal,url,body){
  const open=p.provider==='openai';
  const base=open?resource:gapi;
  for(let attempt=0;attempt<2;attempt++){
    const bearer=await access(net,p,google,save,signal,attempt===1);
    const headers={Authorization:'Bearer '+bearer};
    if(!open){
      check(google?.id===p.auth.client&&google.project===p.project,'Проверь настройки проекта Google и войди заново.');
      headers['x-goog-user-project']=google.project;
    }
    const res=await net(base+url,{headers:{...headers,...(body?{'Content-Type':'application/json'}:{})},
      redirect:'error',signal:timed(signal,body?150000:20000),method:body?'POST':'GET',body:body?JSON.stringify(body):undefined});
    if(res.ok)return res;
    await res.body?.cancel();
    if(res.status===401&&!attempt)continue;
    if(res.status===429)throw new Message('Достигнут лимит провайдера. Дождись сброса или выбери другой аккаунт.',429);
    if(res.status===403||res.status===401)throw new Message(open?'План не разрешает доступ. Проверь разрешения ChatGPT.':'Проверь доступ к проекту и включён ли Gemini API в Google Cloud.',403);
    throw new Message('Провайдер вернул HTTP '+res.status+'. Попробуй обновить список моделей.',502);
  }
}
export async function catalog(net,p,google,save,signal){
  const open=p.provider==='openai';
  const r=await authorized(net,p,google,save,signal,open?'/models':'/models?pageSize=200');
  const raw=await boundedJSON(r);
  const models=(raw.models||[]).filter(m=>open?m.visibility==='list':
      m.name?.startsWith('models/gemini-')&&m.supportedGenerationMethods?.includes('generateContent'))
    .map(m=>open?{id:m.slug,name:m.display_name||m.slug}:{id:m.name.slice(7),name:m.displayName||m.name.slice(7)})
    .filter(m=>typeof m.id==='string'&&/^[a-zA-Z0-9:_.-]{1,140}$/.test(m.id)&&typeof m.name==='string');
  check(models.length,'Сервис не предоставил ни одной доступной модели. Проверь доступ к плану или проекту.');
  return models;
}
async function *events(body){
  const decoder=new TextDecoder('utf-8',{fatal:true});
  let rest='',total=0;
  for await(const b of body){
    total+=b.length;check(total<8388608,'Слишком большой ответ.');
    rest+=decoder.decode(b,{stream:true});
    let i;
    while((i=rest.indexOf('\n'))>=0){
      const line=rest.slice(0,i).trim();rest=rest.slice(i+1);
      if(!line.startsWith('data:'))continue;
      const data=line.slice(5).trim();
      if(data&&data!=='[DONE]')yield JSON.parse(data);
    }
  }
  rest+=decoder.decode();
  if(rest.startsWith('data:')&&rest.slice(5).trim()!=='[DONE]')yield JSON.parse(rest.slice(5));
}
export async function inference(net,p,google,save,signal,history,emit){
  const open=p.provider==='openai';
  const url=open?'/responses':'/models/'+encodeURIComponent(p.model)+':streamGenerateContent?alt=sse';
  const body=open?{model:p.model,store:false,stream:true,input:history}:
   {contents:history.map(x=>({role:x.role==='assistant'?'model':'user',parts:[{text:x.content}]}))};
  const r=await authorized(net,p,google,save,signal,url,body);
  let done=false,answer='';
  const append=t=>{if(typeof t==='string'&&t){answer+=t;emit(t)}};
  for await(const e of events(r.body)){
    if(e.error||['error','response.failed','response.incomplete'].includes(e.type))throw new Message('Модель не завершила ответ.');
    if(open){
      if(e.type==='response.output_text.delta')append(e.delta);
      if(e.type==='response.completed'){
        check(!e.response?.status||e.response.status==='completed');
        if(!answer)for(const item of e.response?.output||[])for(const part of item.content||[])if(part.type==='output_text')append(part.text);
        done=true;break;
      }
    }else{
      const c=e.candidates?.[0];
      for(const part of c?.content?.parts||[])if(!part.thought)append(part.text);
      if(c?.finishReason==='STOP')done=true;
      else if(c?.finishReason)throw new Message('Gemini остановил ответ. Попробуй переформулировать запрос.');
    }
  }
  check(done&&answer.trim(),'Поток оборвался. Неполный ответ не сохранён в истории.');
  return answer;
}
