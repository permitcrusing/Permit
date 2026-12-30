import fs from 'node:fs';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {spawn} from 'node:child_process';
import {serve} from './server.mjs';
import {core} from './core.mjs';
import {Message} from './oauth.mjs';
const root=fileURLToPath(new URL('../',import.meta.url));
const dir=join(process.env.LOCALAPPDATA||process.env.XDG_STATE_HOME||join(homedir(),'.local','state'),'Permit','accounts-v3');
const lock=join(dir,'running.pid');
let engine,app,owned=false;
function stop(){
  app?.close();engine?.close();
  if(owned)try{if(fs.readFileSync(lock,'utf8')===String(process.pid))fs.unlinkSync(lock)}catch{}
  owned=false;
}
process.once('exit',stop);
for(const sig of ['SIGINT','SIGTERM','SIGHUP'])process.once(sig,()=>process.exit(0));
try{
  // Legacy GitHub login is a separate application. Do not pass its environment to any child.
  delete process.env.GITHUB_CLIENT_ID;delete process.env.GITHUB_CLIENT_SECRET;
  fs.mkdirSync(dir,{recursive:true,mode:0o700});
  if(fs.existsSync(lock)){
    const pid=Number(fs.readFileSync(lock,'utf8'));
    let exists=Number.isSafeInteger(pid)&&pid>0;
    if(exists)try{process.kill(pid,0)}catch(e){if(e.code==='ESRCH')exists=false}
    if(exists)throw new Message('Permit! уже запущен. Открой ссылку из первого окна или закрой его перед новым запуском.');
    fs.unlinkSync(lock);
  }
  fs.writeFileSync(lock,String(process.pid),{flag:'wx',mode:0o600});owned=true;
  try{
    engine=await core(root);
  }catch{
    console.warn('Не удалось запустить ядро Rust. Чат и вход доступны, функции файлов отключены.');
  }
  app=await serve({dir,root,engine});
  console.log('Permit! 0.3   |   Оставь это окно открытым. Для выхода нажми Ctrl+C.');
  console.log('Личная ссылка на этот запуск. Не пересылай её другим людям.\n'+app.url);
  if(!process.argv.includes('--no-open')){
    const exe=process.platform==='win32'?join(process.env.SystemRoot,'explorer.exe'):process.platform==='darwin'?'open':'xdg-open';
    const browser=spawn(exe,[app.url],{windowsHide:true,stdio:'ignore',detached:true});
    browser.on('error',()=>console.log('Открой ссылку выше в браузере.'));browser.unref();
  }
}catch(e){
  console.error(e instanceof Message?e.message:'Запуск не удался. Проверь доступ к папке данных и профиль пользователя. Старые данные не удалены.');
  process.exit(1);
}
