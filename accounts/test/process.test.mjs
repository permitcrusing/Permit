import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,existsSync,rmSync,readFileSync,writeFileSync,mkdirSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {execFileSync,fork} from 'node:child_process';
import {once} from 'node:events';
import {createHash} from 'node:crypto';
import {random} from '../oauth.mjs';
import {qwenCommand,qwenLogin,qwenChat,unlinkQwen} from '../qwen.mjs';
import {branch,pushBranches,release,verifyPrivate} from '../../tools/publish.mjs';

test('isolated Qwen child, authenticated local server, browser address and chat on stdin', async t=>{
  const dir=mkdtempSync(join(tmpdir(),'permit qwen-')),id=random();
  t.after(()=>rmSync(dir,{recursive:true,force:true,maxRetries:3}));
  const vars=['PERMIT_QWEN_BIN','OPENAI_API_KEY','GITHUB_TOKEN'];
  const old=vars.map(k=>process.env[k]);
  t.after(()=>vars.forEach((k,i)=>{if(old[i]===undefined)delete process.env[k];else process.env[k]=old[i]}));
  process.env.PERMIT_QWEN_BIN=fileURLToPath(new URL('./qwen-fixture.mjs',import.meta.url));
  process.env.OPENAI_API_KEY='mock';process.env.GITHUB_TOKEN='mock';
  assert.equal(qwenCommand()[0],process.execPath);
  const urls=[],signal=AbortSignal.timeout(12000);
  await qwenLogin(dir,id,url=>urls.push(url),signal);
  assert.deepEqual(urls,['https://chat.qwen.ai/fixture']);
  const message='Содержимое запроса с кавычками " и &';
  assert.equal(await qwenChat(dir,id,[{role:'user',content:message}],signal),'Принято '+message);
  assert.throws(()=>unlinkQwen(dir,'../../'));
  unlinkQwen(dir,id);
  assert.equal(existsSync(join(dir,'qwen-'+id)),false);
});

test('publisher rejects a public, unrelated or nonempty repo before any push',()=>{
  const repo='example/Permit';
  const info={visibility:'PRIVATE',nameWithOwner:repo,isEmpty:true};
  verifyPrivate(repo,info);
  for(const delta of [{visibility:'PUBLIC'},{isEmpty:false},{nameWithOwner:'example/browser'},{isEmpty:undefined}])
    assert.throws(()=>verifyPrivate(repo,{...info,...delta}));
});

// Windows filesystem transports depend on MSYS. Use a disposable HTTP remote
// backed by Git itself to test the same transport as the GitHub publisher.
async function localTransport(cwd,target,check){
  if(process.platform!=='win32')return check(target);
  writeFileSync(join(target,'permit-test-only'),'');
  const child=fork(new URL('./git-http.mjs',import.meta.url),[],{cwd,windowsHide:true});
  try{
    const [remote]=await once(child,'message',{signal:AbortSignal.timeout(12000)});
    assert.match(remote,/^http:\/\/127\.0\.0\.1:\d+\/[0-9a-f-]+$/);
    return check(remote);
  }finally{
    if(child.exitCode===null&&child.connected){
      const done=once(child,'exit');child.disconnect();await done;
    }
  }
}

test('verified bundle publishes both branches atomically to a local bare remote and stops on a second run',async t=>{
  const cwd=mkdtempSync(join(tmpdir(),'permit git-'));
  t.after(()=>rmSync(cwd,{recursive:true,force:true,maxRetries:5}));
  const git=(...args)=>execFileSync('git',args,{cwd,encoding:'utf8'}).trim();
  const target=join(cwd,'remote.git'),bundle=join(cwd,'source','Permit.bundle');
  mkdirSync(join(cwd,'source'));
  git('init','--bare','--quiet','-b','main',target);
  git('init','--quiet','-b','main');
  git('config','user.name','Local Test');git('config','user.email','test@example.invalid');
  const commit=()=>git('-c','commit.gpgSign=false','commit','--allow-empty','-q','-m','test');
  commit();
  git('checkout','-q','-b',branch);
  commit();
  git('bundle','create',bundle,'main',branch);
  const sum=createHash('sha256').update(readFileSync(bundle)).digest('hex');
  writeFileSync(join(cwd,'SHA256SUMS.txt'),sum+'  source/Permit.bundle\n');
  writeFileSync(join(cwd,'REVISION.txt'),git('rev-parse','HEAD')+'\n');
  await localTransport(cwd,target,remote=>{
    release(cwd,clone=>pushBranches(clone,remote));
    assert.equal(git('--git-dir',target,'rev-parse',branch),git('rev-parse','HEAD'));
    assert.throws(()=>release(cwd,clone=>pushBranches(clone,remote)),/репозитории уже есть/);
  });
  writeFileSync(bundle,'invalid');
  assert.throws(()=>release(cwd,()=>assert.fail()),/повреждён/);
});
