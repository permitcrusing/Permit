// Run the actual client script against the real HTTP app and synthetic providers.
// This tests handlers without browser services. Visual and popup checks live in browser.py.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync,rmSync} from 'node:fs';
import {runInNewContext} from 'node:vm';
import {setTimeout as wait} from 'node:timers/promises';
import {serve} from '../server.mjs';
import {newDouble,localTestDir} from './double.mjs';

class Element {
  constructor(tag,id){
    this.tag=tag;this.id=id;this.kids=[];this.dataset={};this.hidden=false;this.open=false;
    this.classList={add(){},remove(){},toggle(){}};this.value='';this.content='';
  }
  get options(){return this.kids}
  append(...els){this.kids.push(...els)}
  add(el){this.append(el)}
  get textContent(){return this.content+this.kids.map(x=>typeof x==='string'?x:x.textContent).join('')}
  set textContent(s){this.content=s;this.kids=[]}
  replaceChildren(...els){this.kids=[];this.content='';this.append(...els)}
  setAttribute(k,v){this[k]=v}
  removeAttribute(k){delete this[k]}
  showModal(){this.open=true}
  close(){this.open=false}
  click(){return this.onclick?.()}
}
async function until(f){
 for(let tries=0;tries<250;tries++){if(f())return;await wait(12)}
 assert.fail('Timed out waiting for '+String(f))
}
async function ui(t,block=false){
 const dir=localTestDir(),d=newDouble();
 const app=await serve({dir,root:dir,...d});
 t.after(()=>{app.close();rmSync(dir,{recursive:true,force:true})});
 const html=await (await fetch(app.origin)).text();
 const ids=new Map([...html.matchAll(/<(\w+)\b[^>]*?\bid="([^"]+)"/g)].map(([,tag,id])=>[id,new Element(tag,id)]));
 const $=id=>ids.get(id);
 $('usage').href='https://chatgpt.com/settings/usage';
 $('provider').value='local';
 const files=new Element('button');files.dataset.cmd='/files';
 const tabs=[],storage=new Map();let cookie='';
 const window={open(){
   if(block)return null;
   const tab={closed:false,close(){this.closed=true},location:{replace(v){tab.destination=v}}};tabs.push(tab);return tab;
 }};
 const doc={
   body:new Element('body'),getElementById:$,createElement:t=>new Element(t),
   createTextNode:text=>({textContent:text}),querySelector:q=>q.includes('/files')?files:null,
   querySelectorAll:q=>q==='.models'?$('profiles').kids:q==='[data-cmd]'?[files]:[]
 };
 const context={window,document:doc,location:new URL(app.url),history:{replaceState(...args){context.location=new URL(args[2],app.origin)}},
   sessionStorage:{setItem:(k,v)=>storage.set(k,v),getItem:k=>storage.get(k)},confirm:()=>true,
   Option:class extends Element {constructor(name,id){super('option');this.textContent=name;this.value=id}},
   TextDecoder,AbortController,setTimeout,clearTimeout,
   fetch:async(path,opts)=>{
     const response=await fetch(app.origin+path,opts);
     const set=response.headers.get('set-cookie');if(set)cookie=set.split(';')[0];
     return response;
   }};
 runInNewContext(readFileSync(new URL('../public/app.js',import.meta.url),'utf8'),context);
 await until(()=>$('host').textContent==='Сервер работает');
 assert.equal(context.location.hash,'');
 const auth=async(provider,outcome='accept')=>{
    await $('add').click();
    assert.ok($('connect').open);
    const row=$('buttons').kids.find(x=>x.dataset.login===provider);
    assert.ok(row);
    row.click();
    await until(()=>$('openagain').href);
    const destination=$('openagain').href;
    if(!block)assert.equal(tabs.at(-1).destination,destination);
    const url=new URL(destination);
    assert.equal(url.hostname,{openai:'auth.openai.com',google:'accounts.google.com',qwen:'chat.qwen.ai'}[provider]);
    if(outcome==='cancel'){await $('cancel').click();return}
    if(provider!=='qwen'){
     const q=url.searchParams;
     d.conf.nonce=q.get('nonce');d.conf.challenge=q.get('code_challenge');
     const cb=new URL(q.get('redirect_uri'));
     cb.searchParams.set('state',q.get('state'));
     if(outcome==='deny')cb.searchParams.set('error','access_denied');
     else{
       cb.searchParams.set('code','test');
       if(provider==='openai')cb.searchParams.set('client_id','oaiapp_fixture');
     }
     await fetch(cb,{headers:{cookie},redirect:'manual'});
    }
    if(outcome==='deny'){await until(()=>$('linkerror').textContent.includes('отменён'));return}
    await until(()=>$('provider').value===provider&&!$('connect').open);
    if($('notice').open)await $('gotit').click();
 };
 async function send(text){
   $('prompt').value=text;$('send').onsubmit({preventDefault(){}});
   await until(()=>$('stop').hidden);
   return $('feed').kids.at(-1).textContent;
 }
 return {$,auth,send,storage,d};
}
test('real UI handlers: select accounts, switch models, chat, clear and unlink',async t=>{
 const {$,auth,send,storage}=await ui(t);
 await auth('openai');
 assert.equal($('profiles').kids.length,1);assert.equal($('provider').value,'openai');
 $('profiles').kids[0].kids[1].click();$('model').value='other-model';await $('update').click();
 assert.match($('subtitle').textContent,/Model B/);
 assert.match(await send('hi'),/Я на связи/);
 await auth('google');
 assert.match(await send('hello'),/Ответ Gemini/);
 await auth('qwen');assert.match(await send('hi'),/Тест Qwen/);
 assert.equal($('profiles').kids.length,3);
 $('profiles').kids[0].kids[1].click();await $('remove').click();assert.equal($('profiles').kids.length,2);
 await $('new').click();assert.equal($('feed').kids.length,0);
 assert.equal(storage.size,1);assert.ok(![...storage.values()].join('').includes('fixture-'));
});
test('blocked popups have a manual link, denial and cancellation create no profile',async t=>{
 const {$,auth,send}=await ui(t,true);
 await auth('openai','deny');assert.equal($('profiles').kids.length,0);
 await auth('openai','cancel');assert.equal($('profiles').kids.length,0);
 assert.match(await send('/check'),/Permit!/);
});
