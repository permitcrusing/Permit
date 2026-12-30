'use strict';
const $=id=>document.getElementById(id);
const names={openai:'ChatGPT',google:'Gemini',qwen:'Qwen',local:'Локальные команды'};
let session=location.hash.slice(1);
try{
 session=session||sessionStorage.getItem('permit_local');
 if(session)sessionStorage.setItem('permit_local',session);
}catch{}
history.replaceState(null,'','/');
let status={profiles:[]},controller,manage,job,tab,opening=false,timer;
const node=(tag,text,cls)=>{const e=document.createElement(tag);if(cls)e.className=cls;if(text)e.textContent=text;return e};
function notify(message){
 const x=node('button','×','ico');x.onclick=()=>$('toast').hidden=true;
 $('toast').hidden=false;$('toast').replaceChildren(document.createTextNode(message),x);
}
async function request(path,data,signal){
 let res;
 try{res=await fetch('/api/'+path,{method:data?'POST':'GET',headers:{Authorization:'Bearer '+session,'Content-Type':'application/json'},body:data?JSON.stringify(data):undefined,signal})}
 catch(e){if(e.name==='AbortError')throw e;throw new Error('Проверь, открыто ли окно Permit!')}
 if(!res.ok){
   if(res.status===401&&!$('lockscreen').open)$('lockscreen').showModal();
   const error=await res.json().catch(()=>({}));throw new Error(error.message||'Ошибка '+res.status)
 }
 if(res.headers.get('content-type')?.includes('event-stream'))return res;
 return res.json()
}
const hide=()=>document.body.classList.remove('open');
$('show').onclick=()=>document.body.classList.add('open');$('hide').onclick=$('shade').onclick=hide;
$('lockscreen').oncancel=e=>e.preventDefault();
const close=id=>{if($(id).open)$(id).close()};
for(const el of document.querySelectorAll('[data-dismiss]'))el.onclick=()=>close(el.dataset.dismiss);
function selected(){return status.profiles.find(p=>p.provider===$('provider').value)}
function use(provider){
 $('provider').value=provider;
 const p=selected();
 $('join').hidden=!!p;
 $('attachment').hidden=!p||!status.project;
 $('attachment').value='';
 $('subtitle').textContent=p?p.name+' · '+(p.models.find(x=>x.id===p.model)?.name||p.model):
   'Выбери сервис и войди в свой аккаунт. Пароль останется у провайдера.';
 $('prompt').placeholder=p?'Сообщение для '+p.name:'Введи /check или подключи аккаунт';
 $('caption').textContent=p?'Enter — отправить, Shift + Enter — новая строка.':'Диагностика работает без входа.';
 if(provider==='openai'){
  const a=node('a','Управление лимитами ↗');a.href=$('usage').href;a.target='_blank';a.rel='noopener noreferrer';
  $('caption').replaceChildren('Используется план ChatGPT · ',a)
 }
 for(const b of document.querySelectorAll('.models'))b.classList.toggle('active',b.dataset.id===provider);
}
$('provider').onchange=()=>use($('provider').value);
$('attachment').onchange=()=>{if($('attachment').value)notify('Только этот файл будет отправлен выбранному сервису вместе со следующим запросом.')};
async function refresh(preferred){
 const s=await request('accounts');status=s;
 $('host').textContent='Сервер работает';$('storage').textContent=s.profiles.some(p=>p.provider==='qwen')?'Qwen хранит сеанс в своём профиле':'Сеансы зашифрованы локально';
 $('auto').checked=!!s.auto;$('auto').disabled=s.profiles.length<2;$('provider').replaceChildren(new Option(names.local,'local'));$('profiles').replaceChildren();
 $('refreshAll').disabled=!s.profiles.length;
 document.querySelector('[data-cmd="/files"]').hidden=!s.project;
 for(const p of s.profiles){
   const label=p.models.find(m=>m.id===p.model)?.name||p.model;
   $('provider').add(new Option(p.name+' · '+label,p.provider));
   const row=node('div',null,'models');row.dataset.id=p.provider;
   const b=node('button');b.append(node('b',p.name),node('small',label));b.onclick=()=>{use(p.provider);hide()};
   const c=node('button','•••','ico');c.setAttribute('aria-label','Настройки '+p.name);c.onclick=()=>settings(p);
   row.append(b,c);$('profiles').append(row)
 }
 use(s.profiles.some(p=>p.provider===preferred)||preferred==='local'?preferred:s.profiles[0]?.provider||'local');
 if(s.project&&$('attachment').options.length===1){
  const files=await request('project');
  for(const path of files.paths)$('attachment').add(new Option(path,path))
 }
 if(s.first&&!$('connect').open&&!$('notice').open)$('notice').showModal();
 if(s.login&&!job){job=s.login;showLogin();waiting(job);poll(job.id)}
}
$('gotit').onclick=async()=>{try{await request('welcome',{});close('notice')}catch(e){notify(e.message)}};
$('notice').oncancel=e=>{e.preventDefault();$('gotit').click()};
function settings(p){
 $('quotas').replaceChildren();
 const now=Date.now();
 for(const w of p.allowance||[]){
   const used=w.reset>now?w.used:0;
   const box=node('div',null,'metric');
   const label=w.cap===5?'Минута':'Сутки';
   const bar=node('progress');bar.max=w.cap;bar.value=used;
   box.append(node('span',label+' · '+used+' из '+w.cap),bar,node('small','Локальный предел приложения'));
   $('quotas').append(box)
 }
 manage=p;$('mtitle').textContent=p.name;$('manageerror').textContent='';
 $('usage').hidden=p.provider!=='openai';$('mnote').textContent=p.provider==='qwen'?'Вход через подписку Qwen Code':'Модели, полученные от провайдера';
 $('model').replaceChildren(...p.models.map(m=>new Option(m.name,m.id)));$('model').value=p.model;
 $('manage').showModal()
}
$('update').onclick=async()=>{
 try{await request('model',{provider:manage.provider,model:$('model').value});close('manage');await refresh(manage.provider)}
 catch(e){$('manageerror').textContent=e.message}
};
$('remove').onclick=async()=>{
 const p=manage;if(!confirm('Отключить '+p.name+' и стереть локальный сеанс? Текущий диалог очистится для всех сервисов.'))return;
 $('remove').disabled=true;$('update').disabled=true;$('remove').textContent='Отключаю…';
 try{
  const result=await request('disconnect',{provider:p.provider});
  close('manage');$('feed').replaceChildren();$('welcome').hidden=false;
  await refresh();
  notify(p.name+' отключён.'+(result.remote?'':p.provider==='qwen'?' Локальный профиль удалён.':' Удалённый отзыв доступа не подтверждён. Проверь настройки аккаунта у провайдера.'))
 }catch(e){$('manageerror').textContent=e.message}
 finally{$('remove').disabled=false;$('update').disabled=false;$('remove').textContent='Отключить аккаунт'}
};
$('refreshAll').onclick=async()=>{
 try{for(const p of status.profiles)await request('refresh',{provider:p.provider});await refresh($('provider').value);notify('Списки моделей обновлены.')}
 catch(e){notify(e.message)}
};
$('auto').onchange=async()=>{try{await request('auto',{auto:$('auto').checked})}catch(e){$('auto').checked=!$('auto').checked;notify(e.message)}};
function showLogin(){
 hide();$('buttons').replaceChildren();$('linkerror').textContent='';$('setup').open=false;
 $('choices').hidden=false;$('waiting').hidden=true;
 const rows=[
  ['openai','Продолжить с ChatGPT','Вход на сайте OpenAI','C',true],
  ['google','Войти через Google',status.google?'Gemini API · проект Google Cloud':'Gemini · нужна настройка Google Cloud','G',status.google],
  ['qwen','Войти через Qwen',status.qwen?'Qwen Code · Plus или Pro':'Нужен Qwen Code · Plus или Pro','Q',status.qwen]
 ];
 for(const [provider,title,hint,icon,ready] of rows){
   const existing=status.profiles.find(p=>p.provider===provider);
   const b=node('button',null,'provider '+provider+(ready?'':' inactive'));b.dataset.login=provider;
   const label=node('span');label.append(node('strong',existing?existing.name+' подключён':title),node('small',existing?'Настройки аккаунта':hint));
   b.append(node('span',icon,'avatar'),label,node('span',existing?'✓':ready?'↗':'ⓘ','to'));
   b.onclick=()=>{
    if(existing){close('connect');settings(existing);return}
    if(!ready){$('setup').open=true;$('linkerror').textContent=provider==='google'?'Файл google-client.json не найден или имеет неверный тип.':'Qwen Code не найден. Установи его и заново запусти Permit!';return}
    login(provider,false)
   };
   $('buttons').append(b);
   if(provider==='openai'&&status.registered&&!existing){
    const another=node('button','Другой аккаунт или рабочая область ChatGPT','mini');
    another.onclick=()=>login(provider,true);$('buttons').append(another)
   }
 }
 if(!$('connect').open)$('connect').showModal()
}
$('join').onclick=$('add').onclick=async()=>{
 try{await refresh($('provider').value);if(!job)showLogin()}catch(e){notify(e.message)}
};
function waiting(j){
 $('choices').hidden=true;$('waiting').hidden=false;
 $('step').textContent=j.phase==='confirm'?'Проверяем права и получаем модели…':
   j.url?'Заверши вход на сайте '+names[j.provider]+'. Permit! подключит аккаунт автоматически.':'Готовим страницу авторизации…';
 $('openagain').hidden=!j.url;
 if(!j.url)$('openagain').removeAttribute('href');
 if(j.url){
  $('openagain').href=j.url;
  if(tab&&!tab.closed&&!tab.sent){
   try{tab.sent=true;tab.location.replace(j.url)}catch{notify('Открой страницу входа по ссылке в окне подключения.')}
   tab=null
  }
 }
}
function clearLogin(){
 clearTimeout(timer);
 if(tab&&!tab.closed)tab.close();
 tab=null;job=null;$('openagain').removeAttribute('href');
}
async function poll(id){
 try{
   const next=await request('login?id='+encodeURIComponent(id));
   if(job?.id!==id)return;
   if(next.phase==='done'){
    clearLogin();close('connect');await refresh(next.provider);
    notify(names[next.provider]+' подключён. Модель можно сменить в меню «•••».');return
   }
   if(next.phase==='error'){clearLogin();showLogin();$('linkerror').textContent=next.message;return}
   waiting(next);timer=setTimeout(()=>poll(id),650)
 }catch(e){if(job?.id===id){clearLogin();showLogin();$('linkerror').textContent=e.message}else notify(e.message)}
}
async function login(provider,fresh){
 if(provider==='google'&&!confirm('Google запросит доступ к Google Cloud (cloud-platform). Permit! использует его для списка моделей и запросов Gemini API. Войти с выбранным проектом?'))return;
 if(opening||job)return;
 opening=true;$('linkerror').textContent='';$('dismiss').disabled=true;
 try{tab=window.open('about:blank','_blank');if(tab)tab.opener=null}catch{tab=null}
 try{
  job=await request('login',{provider,fresh});
  waiting(job);poll(job.id)
 }catch(e){clearLogin();$('linkerror').textContent=e.message}
 finally{opening=false;$('dismiss').disabled=false}
}
async function cancel(){
 if(opening)return;
 const id=job?.id;
 clearLogin();close('connect');
 if(id)try{await request('login/cancel',{id});await refresh()}catch(e){notify(e.message)}
}
$('dismiss').onclick=$('cancel').onclick=cancel;
$('connect').oncancel=e=>{e.preventDefault();cancel()};
function busy(on){
 $('submit').hidden=on;$('stop').hidden=!on;
 for(const item of document.querySelectorAll('aside button, #provider,#attachment,#auto,#topcheck,.actions button'))item.disabled=on;
 if(!on){$('refreshAll').disabled=!status.profiles.length;$('auto').disabled=status.profiles.length<2}
}
const scroll=()=>{$('chat').scrollTop=$('chat').scrollHeight};
async function send(message,provider=$('provider').value){
 if(controller||!message.trim())return;
 if(/^\/(check|read|stats|files)(\s|$)/.test(message))provider='local';
 if(provider==='local'&&!message.startsWith('/')){showLogin();return}
 const file=provider==='local'?'':$('attachment').value;
 if(file&&!confirm('Передать содержимое '+file+' в '+names[provider]+'?'))return;
 controller=new AbortController();busy(true);$('toast').hidden=true;$('welcome').hidden=true;
 $('prompt').value='';$('attachment').value='';
 const box=node('div',null,'bubble'),who=node('div',names[provider],'who'),out=node('div','Ожидаю ответ…','msg pending');
 box.append(who,out);$('feed').append(node('div',message+(file?'\n📎 '+file:''),'bubble mine'),box);scroll();
 let text='',complete=false;
 try{
   const response=await request('chat',{message,provider,attachment:file},controller.signal);
   if(provider==='local'){out.className='msg';out.textContent=response.text;return}
   const reader=response.body.getReader(),decoder=new TextDecoder();let buf='';
   for(;;){
     const chunk=await reader.read();if(chunk.done)break;
     buf+=decoder.decode(chunk.value,{stream:true});
     let pos;
     while((pos=buf.indexOf('\n\n'))>=0){
       const e=JSON.parse(buf.slice(5,pos));buf=buf.slice(pos+2);
       if(e.kind==='provider')who.textContent=names[e.provider]+(e.provider!==provider?' · автопереход':'');
       if(e.kind==='token'){text+=e.text;out.className='msg';out.textContent=text}
       if(e.kind==='error'){
         if(e.alternate){
           const b=node('button','Передать в '+names[e.alternate],'mini');
           b.onclick=()=>{if(!controller){b.disabled=true;use(e.alternate);send(message,e.alternate)}};box.append(b)
         }
         throw new Error(e.message)
       }
       if(e.kind==='done'){complete=true;out.className='msg';out.textContent=e.text;if(e.provider!==provider)use(e.provider)}
       scroll()
     }
   }
   if(!complete)throw new Error('Поток прерван.')
 }catch(e){out.className='msg fail';out.textContent=(text?text+'\n\n':'')+(e.name==='AbortError'?'Остановлено.':e.message)}
 finally{
   controller=null;busy(false);scroll();
   request('accounts').then(next=>{
     for(const p of status.profiles){
       const item=next.profiles.find(row=>row.provider===p.provider);
       if(item)p.allowance=item.allowance
     }
   }).catch(()=>{})
 }
}
$('send').onsubmit=e=>{e.preventDefault();send($('prompt').value.trim())};
$('prompt').onkeydown=e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing){e.preventDefault();$('send').requestSubmit()}};
$('stop').onclick=()=>controller?.abort();
$('new').onclick=async()=>{try{await request('clear',{});$('feed').replaceChildren();$('welcome').hidden=false;$('prompt').value='';$('toast').hidden=true;hide()}catch(e){notify(e.message)}};
$('topcheck').onclick=()=>send('/check');
for(const el of document.querySelectorAll('[data-cmd]'))el.onclick=()=>send(el.dataset.cmd);
refresh().catch(e=>notify(e.message));
