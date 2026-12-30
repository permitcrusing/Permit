import test from 'node:test';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {tmpdir} from 'node:os';
import {mkdtempSync,rmSync,existsSync} from 'node:fs';
import assert from 'node:assert/strict';
const target=fileURLToPath(new URL('../start.mjs',import.meta.url));
test('real entry point: clean profile, private loopback, duplicate process, restart',async t=>{
  const dir=mkdtempSync(join(tmpdir(),'permit qa-'));
  const env={...process.env,XDG_STATE_HOME:dir,LOCALAPPDATA:dir};
  delete env.GITHUB_CLIENT_ID;delete env.GITHUB_CLIENT_SECRET;
  const running=new Set();
  const launch=()=>{const p=spawn(process.execPath,[target,'--no-open'],{cwd:dir,env,stdio:['ignore','pipe','pipe']});
    running.add(p);p.once('exit',()=>running.delete(p));return p};
  t.after(()=>{for(const p of running)p.kill();rmSync(dir,{recursive:true,force:true,maxRetries:3})});
  const read=p=>new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error('startup timed out')),24000);
    let output='';
    function finish(){clearTimeout(timer)}
    p.once('exit',()=>{finish();reject(Error('entry point exited early'))});
    p.stdout.on('data',d=>{
      output+=d.toString();
      const m=output.match(/(http:\/\/127\.0\.0\.1:\d+)\/#([-\w]{43})/);
      if(m){finish();resolve({origin:m[1],session:m[2]})}
    });
  });
  const a=launch(),app=await read(a);
  const api=async(conn,session)=>fetch(conn.origin+'/api/accounts',{headers:{authorization:'Bearer '+session}});
  assert.equal((await api(app,app.session)).status,200);
  assert.equal((await api(app,'invalid')).status,401);
  assert.ok(existsSync(join(dir,'Permit','accounts-v3','accounts.bin')));
  const b=launch();
  assert.equal((await once(b,'exit'))[0],1);
  assert.equal((await api(app,app.session)).status,200);
  const end=once(a,'exit');a.kill();await end;
  const c=launch(),again=await read(c);
  assert.notEqual(app.session,again.session);
  assert.equal((await api(again,app.session)).status,401);
  assert.equal((await api(again,again.session)).status,200);
  const exit=once(c,'exit');c.kill();await exit;
});
