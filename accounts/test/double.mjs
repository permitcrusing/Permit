// Offline test fixtures. No request in this module can reach a provider.
import {createHash,generateKeyPairSync,sign} from 'node:crypto';
import assert from 'node:assert/strict';
import {writeFileSync,mkdtempSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as wait} from 'node:timers/promises';
const issuer='https://auth.openai.com',api='https://api.openai.com/v1';
const gapi='https://generativelanguage.googleapis.com/v1beta';
const {privateKey,publicKey}=generateKeyPairSync('rsa',{modulusLength:2048});
const pub={...publicKey.export({format:'jwk'}),kid:'fixture',use:'sig',alg:'RS256'};
const base=x=>Buffer.from(JSON.stringify(x)).toString('base64url');
function signed(data){
 const part=base({alg:'RS256',kid:'fixture'})+'.'+base(data);
 return part+'.'+sign('RSA-SHA256',Buffer.from(part),privateKey).toString('base64url');
}
export function localTestDir(){
 const dir=mkdtempSync(join(tmpdir(),'permit-test-'));
 writeFileSync(join(dir,'google-client.json'),JSON.stringify({installed:{
   client_id:'local-test.apps.googleusercontent.com',project_id:'local-test',client_secret:'fixture-config'}}));
 return dir;
}
const send=(d,s=200)=>Response.json(d,{status:s});
function stream(objects){
 const data=Buffer.from(objects.map(o=>'data: '+JSON.stringify(o)+'\r\n\r\n').join(''));
 let cut=data.indexOf(Buffer.from('Я'))+1;
 if(cut===0)cut=7;
 return new Response(new ReadableStream({start(c){c.enqueue(data.subarray(0,cut));c.enqueue(data.subarray(cut));c.close()}}),
   {headers:{'Content-Type':'text/event-stream'}});
}
export function newDouble(){
 const conf={exchanges:0,refresh:0,revocations:0,history:[],attempts:[],claims:{},limited:false};
 const qwen={
   installed:()=>true,
   async login(_dir,_id,url,signal){url('https://chat.qwen.ai/fixture');await wait(300,null,{signal})},
   async chat(_dir,_id,messages){return 'Тест Qwen — '+messages.at(-1).content}
 };
 const engine={close:()=>{},files:async()=>['README.md'],async local(message){
   if(message==='/files')return 'README.md';
   if(message==='/read README.md')return 'Source text for test';
   return 'Локальная проверка';
 }};
 async function net(url,options){
   assert.equal(options.redirect,'error');
   const b=options.body, a=options.headers?.Authorization;
   if(url===issuer+'/.well-known/jwks.json')return send({keys:[pub]});
   if(url===issuer+'/.well-known/openid-configuration')return send({issuer,revocation_endpoint:issuer+'/revoke'});
   if(url===issuer+'/revoke'||url==='https://oauth2.googleapis.com/revoke'){
     conf.revocations++;assert.match(b.get('token'),/^fixture-refresh-/);
     return new Response(null,{status:conf.revokeStatus||200});
   }
   if(url===issuer+'/api/accounts/oauth/token'||url==='https://oauth2.googleapis.com/token'){
     const open=url.startsWith(issuer);
     assert.equal(b.get('client_id'),open?'oaiapp_fixture':'local-test.apps.googleusercontent.com');
     if(open){assert.equal(b.get('resource'),api);assert.equal(b.has('client_secret'),false)}
     else assert.equal(b.get('client_secret'),'fixture-config');
     const refresh=b.get('grant_type')==='refresh_token';
     if(refresh){
       assert.equal(b.get('refresh_token'),'fixture-refresh-'+conf.refresh);
       conf.refresh++;await wait(40);
     }else{
       conf.exchanges++;
       assert.equal(b.get('grant_type'),'authorization_code');
       assert.match(b.get('redirect_uri'),/^http:\/\/127\.0\.0\.1:\d+\/auth\/(google\/)?callback$/);
       assert.equal(createHash('sha256').update(b.get('code_verifier')).digest('base64url'),conf.challenge);
     }
     if(conf.delay)await wait(conf.delay);
     const claims={iss:issuer,sub:'local-subject',aud:'oaiapp_fixture',exp:Math.floor(Date.now()/1000)+3600,nonce:conf.nonce,...conf.claims};
     return send({access_token:'fixture-access-'+conf.refresh,refresh_token:'fixture-refresh-'+conf.refresh,
       id_token:open?signed(claims):undefined,expires_in:3600,token_type:'Bearer',
       scope:conf.noScope?'openid':open?'openid profile email offline_access resource.invoke chatgpt.tokens.use.direct':'https://www.googleapis.com/auth/cloud-platform'});
   }
   assert.match(a,/^Bearer fixture-access-/);
   if(conf.unauthorized){conf.unauthorized=false;return send({},401)}
   if(url.startsWith(gapi))assert.equal(options.headers['x-goog-user-project'],'local-test');
   if(url===api+'/models')return send({models:conf.empty?[]:[
     {slug:'test-model',display_name:'Model A',visibility:'list'},
     {slug:'other-model',display_name:'Model B',visibility:'list'},
     {slug:'hidden-model',display_name:'Internal',visibility:'hide'}]});
   if(url===gapi+'/models?pageSize=200')return send({models:[
     {name:'models/gemini-test',displayName:'Gemini Test',supportedGenerationMethods:['generateContent']}]});
   if(url===api+'/responses'){
     conf.attempts.push('openai');
     if(conf.limited)return send({},429);
     const body=JSON.parse(b);
     assert.equal(body.store,false);assert.equal(body.stream,true);
     assert.ok(Array.isArray(body.input));
     conf.history.push(body.input);
     const chunks=[{type:'response.output_text.delta',delta:'Я на связи.'}];
     if(!conf.truncate)chunks.push({type:'response.completed',response:{status:'completed'}});
     return stream(chunks);
   }
   if(url===gapi+'/models/gemini-test:streamGenerateContent?alt=sse'){
     conf.attempts.push('google');conf.history.push(JSON.parse(b).contents);
     return stream([{candidates:[{content:{parts:[{text:'Ответ Gemini.'}]},finishReason:'STOP'}]}]);
   }
   throw Error('Unrecognized fixture route');
 }
 return {net,qwen,engine,conf};
}
