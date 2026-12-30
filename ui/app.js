'use strict';
const $=id=>document.getElementById(id);
const names={local:'Локальные команды',deepseek:'DeepSeek',groq:'Groq',gemini:'Gemini',qwen:'Qwen',zai:'Z.AI',anthropic:'Anthropic',codex:'Codex'};
const models={deepseek:'deepseek-flash',groq:'openai/gpt-oss-20b',gemini:'',qwen:'qwen-plus',zai:'',anthropic:'',codex:'default'};
const labels={minute:'Минута',daily:'Сутки',five_hour:'5 часов',weekly:'Неделя',monthly:'Месяц',unknown:'Окно провайдера'};
const token=location.hash.slice(1)||sessionStorage.getItem('relay_session');
if(token)sessionStorage.setItem('relay_session',token);
history.replaceState(null,'',location.pathname);
let status={},profiles=[],windows=[],selected=null,controller=null;
function node(tag,text,cls){const n=document.createElement(tag);if(cls)n.className=cls;if(text!=null)n.textContent=text;return n}
function notify(text){
 $('toast').hidden=false;$('toast').textContent=text;
 const close=node('button','×','ico');close.onclick=()=>$('toast').hidden=true;$('toast').append(close)
}
function busy(value){
 $('submit').hidden=value;$('stop').hidden=!value;
 for(const id of ['new','add','provider','save','auto','files','edit','refreshAll','topcheck'])$(id).disabled=value;
 for(const b of document.querySelectorAll('#profiles button'))b.disabled=value;
}
async function request(path,method='GET',body,signal){
 let res;
 try{res=await fetch(path,{method,signal,headers:{Authorization:'Bearer '+token,'Content-Type':'application/json'},body:body===undefined?undefined:JSON.stringify(body)})}
 catch(e){if(e.name==='AbortError')throw e;throw new Error('Сервер недоступен. Проверь, открыто ли окно Relay.')}
 if(!res.ok){
 const f=await res.json().catch(()=>({}));if(res.status===401&&path!='/api/providers')locked(status.github);
 throw new Error(f.message||('Ошибка HTTP '+res.status))
 }
 if(path.endsWith('/stream'))return res;
 return res.status===204?null:res.json()
}
function locked(github){
 $('reason').textContent=github?'Используй свой аккаунт GitHub.':'Открой личную ссылку из окна Relay. Если окно закрыто, запусти Relay.exe ещё раз.';
 $('signin').hidden=!github;
 if(!$('lockscreen').open)$('lockscreen').showModal()
}
$('lockscreen').oncancel=e=>e.preventDefault();
const closeMenu=()=>document.body.classList.remove('open');
$('show').onclick=()=>document.body.classList.add('open');$('hide').onclick=$('shade').onclick=closeMenu;
for(const el of document.querySelectorAll('[data-dismiss]'))el.onclick=()=>$(el.dataset.dismiss).close();
function use(provider){
 $('provider').value=provider;
 const local=provider==='local',isCLI=provider==='codex';
 $('fileopt').hidden=local||!status.project||isCLI;
 if($('fileopt').hidden)$('files').checked=false;
 allowEdits();
 $('prompt').placeholder=local?(status.project?'Введи /check, /files или /read README.md':'Введи /check для диагностики'):'Напиши сообщение для '+names[provider];
 $('subtitle').textContent=local?(status.project?'Подключи модель для диалога или проверь проект локально.':'Подключи модель для диалога или запусти диагностику.'):'Активная модель — '+profiles.find(x=>x.provider===provider)?.model+'.';
 document.querySelectorAll('.models').forEach(el=>el.classList.toggle('active',el.dataset.kind===provider))
}
function allowEdits(){
 $('editopt').hidden=!$('files').checked;
 if(!$('files').checked)$('edit').checked=false;
 $('caption').textContent=$('provider').value==='local'?'Локальные команды работают без ключа и не обращаются к модели.':$('files').checked?'Модель сможет читать исходники Relay. Каждая запись требует подтверждения.':'Сообщения отправляются выбранной модели. Enter — отправить, Shift + Enter — новая строка.'
}
$('files').onchange=allowEdits;$('provider').onchange=()=>use($('provider').value);
function gauge(value){const p=node('progress');p.max=100;p.value=Math.min(100,Math.max(0,value||0));return p}
function date(t){return new Date(t*1000).toLocaleString('ru-RU',{day:'numeric',month:'short',hour:'2-digit',minute:'2-digit'})}
function manage(p){
 selected=p;$('mtitle').textContent=names[p.provider];$('mnote').textContent=p.model+' · '+(p.provider==='codex'?'ChatGPT':'API '+p.mask);
 $('enabled').checked=p.enabled;$('priority').value=p.priority;$('limits').replaceChildren();$('remove').textContent=p.provider==='codex'?'Отключить Codex':'Отключить и удалить ключ';
 for(const w of windows.filter(x=>x.provider===p.provider)){
 const metric=node('div',null,'metric');
 const time=labels[w.window]||((w.window?.minutes||'?')+' мин');
 const used=w.source==='local'?w.used+' из '+w.limit+' · локально':(w.bucket||w.metric)+' · провайдер';
 metric.append(node('span',time+' · '+Math.round(w.percent_used)+'%'),gauge(w.percent_used),node('small',used+(w.reset_at?' · сброс '+date(w.reset_at):'')));
 $('limits').append(metric)
 }
 $('manage').showModal()
}
function render(preferred){
 $('profiles').replaceChildren();$('provider').replaceChildren(new Option(names.local,'local'));
 for(const p of profiles){
 if(p.enabled)$('provider').add(new Option(names[p.provider]+' · '+p.model,p.provider));
 const row=node('div',null,'models');row.dataset.kind=p.provider;
 const b=node('button');const available=windows.filter(w=>w.provider===p.provider);
 const pct=Math.max(0,...available.map(w=>w.percent_used));
 b.append(node('b',names[p.provider]),node('small',!p.enabled?'Приостановлено':p.status==='exhausted'?'Пауза до '+date(p.reset_at):p.model),gauge(pct));
 b.onclick=()=>{if(p.enabled){use(p.provider);closeMenu()}else manage(p)};
 const c=node('button','•••','ico');c.title='Настройки и лимиты';c.setAttribute('aria-label','Настройки '+names[p.provider]);c.onclick=()=>manage(p);
 row.append(b,c);$('profiles').append(row)
 }
 const target=preferred||profiles.find(p=>p.enabled)?.provider||'local';
 use([...$('provider').options].some(o=>o.value===target)?target:'local')
}
let revision=0;
async function refresh(preferred,live=false){
 const id=++revision;
 const list=await request('/api/providers');
 const quotas=await request('/api/quota'+(live?'/refresh':''),live?'POST':'GET');
 if(id!==revision)return;
 profiles=list;windows=quotas;render(preferred??$('provider').value)
}
$('refreshAll').onclick=()=>refresh($('provider').value,true).catch(e=>notify(e.message));
$('update').onclick=async()=>{
 if(!$('priority').reportValidity())return;
 try{await request('/api/providers/'+selected.id,'PATCH',{enabled:$('enabled').checked,priority:Number($('priority').value)});
 $('manage').close();await refresh($('provider').value)}catch(e){$('manage').close();notify(e.message)}
};
$('remove').onclick=async()=>{
 if(!confirm('Отключить '+names[selected.provider]+' от Relay?'))return;
 try{await request('/api/providers/'+selected.id,'DELETE');$('manage').close();await refresh();$('feed').replaceChildren();$('welcome').hidden=false}catch(e){$('manage').close();notify(e.message)}
};
$('auto').onchange=async()=>{
 try{await request('/api/settings','POST',{auto:$('auto').checked})}catch(e){$('auto').checked=!$('auto').checked;notify(e.message)}
};
$('add').onclick=()=>{changeKind();$('connect').showModal()};
function changeKind(){
 const kind=$('kind').value,cli=kind==='codex';
 $('model').value=models[kind];$('model').placeholder='Точный ID модели из кабинета';
 $('key').value='';$('keyrow').hidden=cli;$('key').required=!cli;
 $('linkerror').textContent='';
 $('hint').textContent=cli?(status.codex?'Будет использован вход через ChatGPT в установленном Codex CLI. Модель default берётся из CLI.':'Нужен официальный Codex CLI и вход через codex login. Relay не запрашивает токены ChatGPT.'):'Relay проверит модель коротким запросом. При необходимости замени пример на доступный тебе ID. '+(status.persistent?'Ключ хранится в зашифрованном виде.':'Ключ сохранится до закрытия сервера.')
}
$('kind').onchange=changeKind;$('connect').onclose=()=>$('key').value='';
$('link').onsubmit=async e=>{
 e.preventDefault();const provider=$('kind').value;
 $('save').disabled=true;$('save').textContent='Проверяю…';$('linkerror').textContent='';
 try{const p=await request('/api/providers','POST',{provider,model:$('model').value.trim(),api_key:$('key').value.trim()});
 $('connect').close();closeMenu();await refresh(provider);notify(p.status==='exhausted'?'Провайдер сообщил о лимите. Проверь время сброса.':names[provider]+' подключён.')}
 catch(err){$('linkerror').textContent=err.message}finally{$('save').disabled=false;$('save').textContent='Проверить и подключить'}
};
function scroll(){const c=$('chat');c.scrollTop=c.scrollHeight}
function review(parent,draft){
 const box=node('div',null,'comparison');box.append(node('strong',draft.path));
 for(const [name,text] of [['Исходный файл',draft.before],['Предлагаемая версия',draft.after]]){
 const d=node('details');d.append(node('summary',name),node('pre',text));box.append(d)
 }
 for(const accept of [true,false]){
 const b=node('button',accept?'Применить к файлу':'Отклонить','mini');
 b.onclick=async()=>{
 if(accept&&!confirm('Записать изменения в '+draft.path+'? Рядом останется резервная копия.'))return;
 try{const r=await request('/api/project/review','POST',{id:draft.id,accept});box.textContent=r.applied?'Сохранено. Резервная копия — '+r.backup:'Отклонено.'}catch(e){notify(e.message)}
 };box.append(b)
 }
 parent.append(box)
}
async function send(message,override){
 if(controller||!message.trim())return;
 const provider=message.trim().startsWith('/')?'local':override||$('provider').value;
 const files=provider!=='local'&&provider!=='codex'&&$('files').checked;
 if(provider==='local'&&!message.startsWith('/')&&profiles.length===0){$('add').click();return}
 revision++;controller=new AbortController();busy(true);$('toast').hidden=true;
 $('welcome').hidden=true;$('prompt').value='';$('prompt').rows=2;
 const bubble=node('div',null,'bubble'),who=node('div','Relay','who'),out=node('div','Выполняю…','msg pending');
 bubble.append(who,out);$('feed').append(node('div',message,'bubble mine'),bubble);scroll();
 let text='',complete=false,alt='',reset=0;
 try{
 const res=await request('/api/chat/stream','POST',{provider,message,files,edit:files&&$('edit').checked,auto_fallback:$('auto').checked},controller.signal);
 const reader=res.body.getReader(),decoder=new TextDecoder();let buf='';
 for(;;){
 const chunk=await reader.read();if(chunk.done)break;
 buf+=decoder.decode(chunk.value,{stream:true});
 let pos;
 while((pos=buf.indexOf('\n\n'))>=0){
 const data=buf.slice(0,pos).split('\n').find(x=>x.startsWith('data: '));buf=buf.slice(pos+2);if(!data)continue;
 const evt=JSON.parse(data.slice(6));
 if(evt.event==='token'){text+=evt.text;out.className='msg';out.textContent=text}
 if(evt.event==='provider'){who.textContent='Relay  /  '+names[evt.provider]}
 if(evt.event==='tool_call_start'){out.textContent='Вызов инструмента · '+evt.name}
 if(evt.event==='suggestion')alt=evt.alternate;
 if(evt.reset_at)reset=evt.reset_at;
 if(evt.event==='error')throw new Error(evt.message);
 if(evt.event==='done'){
 complete=true;out.className='msg';out.textContent=evt.text;
 const sw=evt.switches?.length?' · переход с '+names[evt.switches[0][1]]:'';
 who.textContent='Relay  /  '+names[evt.provider]+sw+(evt.tools?.length?' · '+evt.tools.join(', '):'');
 for(const d of evt.changes||[])review(bubble,d)
 }
 scroll()
 }
 }
 if(!complete)throw new Error('Соединение прервано до конца ответа.')
 }catch(err){
 out.className='msg fail';out.textContent=(text?text+'\n\n':'')+(err.name==='AbortError'?'Остановлено.':err.message)+(reset?' Следующая попытка после '+date(reset)+'.':'');
 if(alt){const b=node('button','Передать в '+names[alt],'mini');b.onclick=()=>{if(controller)return;b.disabled=true;use(alt);send(message,alt)};bubble.append(b)}
 }finally{
 controller=null;busy(false);scroll();setTimeout(()=>{if(!controller)refresh().catch(()=>{})},260)
 }
}
$('send').onsubmit=e=>{e.preventDefault();send($('prompt').value.trim())};
$('prompt').onkeydown=e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing){e.preventDefault();$('send').requestSubmit()}};
$('prompt').oninput=e=>{e.target.rows=Math.min(6,Math.max(2,e.target.value.split('\n').length))};
$('stop').onclick=()=>controller?.abort();
$('topcheck').onclick=()=>send('/check');
for(const el of document.querySelectorAll('[data-cmd]'))el.onclick=()=>send(el.dataset.cmd);
$('new').onclick=async()=>{try{await request('/api/chat/clear','POST');$('feed').replaceChildren();$('welcome').hidden=false;$('toast').hidden=true;$('prompt').value='';closeMenu()}catch(e){notify(e.message)}};
$('logout').onclick=async()=>{await request('/auth/logout','POST');sessionStorage.removeItem('relay_session');location.reload()};
(async()=>{
 try{
 const health=await request('/healthz');if(!token)return locked(health.github);
 status.github=health.github;status=await request('/api/status');
 $('host').textContent='Сервер работает';$('storage').textContent=status.persistent?'Ключи зашифрованы · SQLite':'Временное хранилище';
 $('logout').hidden=!status.github;$('kind').querySelector('[value=codex]').disabled=status.github;
 if(!status.project){
 for(const el of document.querySelectorAll('[data-cmd="/files"],[data-cmd="/read README.md"]'))el.hidden=true
 }
 $('auto').checked=status.auto;await refresh()
 }catch(err){notify(err.message)}
})();
