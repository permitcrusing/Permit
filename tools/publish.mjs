// Manual release helper. The desktop client never imports or runs this module.
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';

const root=fileURLToPath(new URL('../',import.meta.url));
export const branch='feature/permit-account-login';
const refs=['refs/heads/main','refs/heads/'+branch];
const env={...process.env,GH_HOST:'github.com',GIT_TERMINAL_PROMPT:'0',GH_PROMPT_DISABLED:'1'};
function run(bin,args,cwd=root){
  const r=spawnSync(bin,args,{cwd,env,encoding:'utf8',stdio:['ignore','pipe','inherit'],windowsHide:true,timeout:120000});
  if(r.error?.code==='ENOENT')throw Error('Не найден '+bin+'. Установи Git и GitHub CLI.');
  if(r.status!==0)throw Error('Ошибка '+bin+'. Проверь доступ к GitHub и сообщения выше.');
  return r.stdout.trim()
}
const gh=(...args)=>run('gh',args);
export function release(directory,action){
  const bundle=join(directory,'source','Permit.bundle');
  if(!fs.existsSync(bundle))throw Error('Для публикации нужен архив с файлом source/Permit.bundle.');
  const digest=createHash('sha256').update(fs.readFileSync(bundle)).digest('hex');
  if(!fs.readFileSync(join(directory,'SHA256SUMS.txt'),'utf8').split(/\r?\n/).includes(digest+'  source/Permit.bundle'))
    throw Error('Архив повреждён. Публикация остановлена.');
  const folder=fs.mkdtempSync(join(tmpdir(),'permit-publish-'));
  try{
    run('git',['clone','--quiet','--bare','--branch',branch,bundle,folder],folder);
    const git=(...args)=>run('git',args,folder);
    const head=git('rev-parse',branch);
    if(head!==fs.readFileSync(join(directory,'REVISION.txt'),'utf8').trim())
      throw Error('Версия исходников не совпадает с релизом.');
    git('merge-base','--is-ancestor','main',branch);
    return action(git);
  }finally{fs.rmSync(folder,{recursive:true,force:true,maxRetries:4})}
}

export function pushBranches(git,remote){
  const call=(...args)=>git('-c','credential.helper=','-c','credential.helper=!gh auth git-credential',...args);
  const existing=call('ls-remote','--refs',remote);
  if(existing)throw Error('В репозитории уже есть ветки или теги. Содержимое не менялось.');
  call('push','--atomic',remote,...refs.map(r=>r+':'+r));
  const remoteRefs=new Map(call('ls-remote','--heads',remote).split('\n').map(l=>l.trim().split(/\s+/).reverse()));
  for(const name of refs)if(remoteRefs.get(name)!==git('rev-parse',name))throw Error('Не удалось подтвердить публикацию '+name);
}

export function verifyPrivate(repo,info){
  if(info.nameWithOwner?.toLowerCase()!==repo.toLowerCase()||info.visibility!=='PRIVATE'||info.isEmpty!==true)
    throw Error('Публикация разрешена только в пустой приватный репозиторий '+repo+'.');
}

function main(){
  if(process.argv.length!==3||process.argv[2]!=='--private')
    throw Error('Запусти вручную для публикации в личный закрытый репозиторий командой node tools/publish.mjs --private');
  release(root,git=>{
    const account=gh('api','user','--jq','.login');
    if(!/^[a-z0-9][a-z0-9-]{0,38}$/i.test(account))throw Error('Проверь вход в GitHub.');
    const repo=account+'/Permit';
    const view=()=>JSON.parse(gh('repo','view',repo,'--json','nameWithOwner,isEmpty,visibility'));
    let info;
    try{info=view()}catch{
      gh('repo','create',repo,'--private','--description','Permit! — локальный клиент для аккаунтов ИИ');
      info=view();
    }
    verifyPrivate(repo,info);
    pushBranches(git,'https://github.com/'+repo+'.git');
    console.log('Ветка проверена. Открыть https://github.com/'+repo+'/tree/'+branch);
  });
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  try{main()}catch(e){console.error(e.message);process.exitCode=1}
}
