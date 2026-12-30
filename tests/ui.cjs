/* Run against a private process and a loopback provider, never a real credential. */
const {chromium}=require('playwright'),cp=require('node:child_process'),http=require('node:http'),path=require('node:path'),fs=require('node:fs'),os=require('node:os'),assert=require('node:assert/strict');
const binary=path.resolve(process.argv[2]||'target/debug/relay-core.exe');
const mockMode=process.argv.includes('--mock');
const temp=fs.mkdtempSync(path.join(os.tmpdir(),'relay-qa-'));
let tracePage;let browser,server,child,requests=[],base='',token='';
const calls=[],send=(r,status,data,headers={})=>{r.writeHead(status,{'Content-Type':'application/json',...headers});r.end(JSON.stringify(data))};
function mock(req,r){
 let data='';req.on('data',d=>data+=d);
 req.on('end',()=>{
 const body=JSON.parse(data),model=body.model;requests.push(body);
 if(model==='anthropic-test'){
 assert.equal(req.headers['x-api-key'],'fixture-anthropic');assert.equal(req.headers['anthropic-version'],'2023-06-01');
 return send(r,200,{content:[{type:'text',text:'Anthropic test answer'}],stop_reason:'end_turn'});
 }
 if(!['Bearer fixture-groq','Bearer fixture-deepseek','Bearer fixture-gemini','Bearer fixture-qwen','Bearer fixture-zai'].includes(req.headers.authorization))return send(r,401,{error:'invalid'});
 if(!body.stream)return send(r,200,{choices:[{finish_reason:'stop',message:{role:'assistant',content:'ok'}}]});
 const text=body.messages.filter(m=>m.role==='user').at(-1).content;
 calls.push([model,text]);
 if(model==='groq-test'&&text==='switch')return send(r,429,{}, {'retry-after':'180'});
 r.writeHead(200,{'Content-Type':'text/event-stream','x-ratelimit-limit-requests':'10','x-ratelimit-remaining-requests':'8'});
 const chunk=(delta,finish_reason=null)=>'data: '+JSON.stringify({choices:[{delta,finish_reason}]})+'\r\n\r\n';
 if(text==='truncated'){r.end(chunk({content:'partial'}));return;}
 if(text==='cancel'){r.write(chunk({content:'Поток…'}));return;}
 if(text==='edit'&&body.messages.at(-1).role!=='tool'){
 r.end(chunk({tool_calls:[{index:0,id:'edit_1',type:'function',function:{name:'patch',arguments:JSON.stringify({path:'README.md',before:'seed',after:'verified'})}}]},'tool_calls')+'data: [DONE]\n\n');return;
 }
 if(text==='edit')assert(body.messages.at(-1).content.includes('staged'));
 const buffer=Buffer.from(chunk({content:'Привет, '})+chunk({content:'мир'},'stop')+'data: [DONE]\n\n');
 const cut=buffer.indexOf(Buffer.from('Привет'))+1;r.write(buffer.subarray(0,cut));setTimeout(()=>r.end(buffer.subarray(cut)),55)
 })
}
function launch(env){
 child=cp.spawn(binary,['serve'],{env,stdio:['ignore','pipe','pipe'],windowsHide:true});
 return new Promise((ok,fail)=>{
 const timer=setTimeout(()=>fail(new Error('startup timeout')),10000);let log='',err='';
 child.stderr.on('data',d=>err+=d);
 child.once('exit',code=>{clearTimeout(timer);fail(new Error('exit '+code+' '+err))});
 child.stdout.on('data',d=>{log+=d;const found=log.match(/(http:\/\/127\.0\.0\.1:\d+)\/#([A-Za-z0-9_-]{43})/);if(found){[,base,token]=found;clearTimeout(timer);ok()}})
 })
}
async function run(){
 const env={...process.env,RELAY_PORT:'0',RELAY_DATA_DIR:path.join(temp,'db')};
 for(const k of ['GITHUB_CLIENT_ID','GITHUB_CLIENT_SECRET','RELAY_MASTER_KEY','RELAY_EPHEMERAL','RELAY_TEST_PORT','RELAY_WORKSPACE'])delete env[k];
 if(mockMode){
 env.RELAY_CODEX_BIN=path.join(temp,process.platform==='win32'?'fixture.exe':'fixture');
 cp.execFileSync('rustc',['--edition','2021',path.join(__dirname,'fixtures','codex.rs'),'-o',env.RELAY_CODEX_BIN],{windowsHide:true});
 server=http.createServer(mock);
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok));env.RELAY_TEST_PORT=String(server.address().port);env.RELAY_EPHEMERAL='1';
 const dir=path.join(temp,'project');fs.mkdirSync(path.join(dir,'src'),{recursive:true});
 fs.writeFileSync(path.join(dir,'Cargo.toml'),'[package]\nname = "relay-core"\n');fs.writeFileSync(path.join(dir,'src','agent.rs'),'// test\n');fs.writeFileSync(path.join(dir,'README.md'),'seed\n');env.RELAY_WORKSPACE=dir
 }
 await launch(env);
 assert.equal((await fetch(base+'/api/providers')).status,401);
 const headers={Authorization:'Bearer '+token};
 assert.equal((await fetch(base+'/api/status',{headers:{...headers,Origin:'https://invalid.example'}})).status,403);
 assert.equal((await fetch(base+'/healthz')).status,200);
 const docs=await (await fetch(base+'/openapi.json')).json();assert.equal(docs.info.version,'0.2.0');
 assert.equal(Object.values(docs.paths).flatMap(p=>Object.keys(p)).length,19);
 assert.equal((await fetch(base+'/api/providers',{method:'POST',headers,body:JSON.stringify({user_id:2})})).status,400);
 assert.equal((await fetch(base+'/api/legal/terms')).status,501);
 assert.equal((await fetch(base+'/metrics',{headers})).status,200);
 const stat=await (await fetch(base+'/api/status',{headers})).json();assert.equal(stat.test_mode,mockMode,'Wrong build for requested test');
 browser=await chromium.launch({executablePath:process.env.RELAY_CHROME||undefined,headless:true});
 const page=await browser.newPage({viewport:{width:1366,height:800}});
 tracePage=page;page.setDefaultTimeout(5500);
 const errors=[];page.on('pageerror',e=>errors.push(e.message));
 page.on('dialog',d=>d.accept());
 await page.goto(base+'/#'+token);await page.getByText('Сервер работает').waitFor();
 assert.equal(page.url(),base+'/');
 const click=id=>page.locator('#'+id).click();
 const snap=async file=>{if(process.env.QA_DIR)await page.screenshot({path:path.join(process.env.QA_DIR,file+'.png')})};
 await snap('desktop');
 await page.locator('[data-cmd="/check"]').click();await page.getByText(/ровно 5/).waitFor();
 await click('new');await page.locator('[data-cmd="/files"]').click();await page.locator('.msg').filter({hasText:'src/agent.rs'}).waitFor();
 await click('new');await page.locator('[data-cmd="/read README.md"]').click();await page.locator('.msg').filter({hasText:mockMode?'seed':'Relay'}).waitFor();
 await click('new');await page.setViewportSize({width:390,height:844});await page.waitForTimeout(330);await snap('phone');
 assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
 await click('show');await click('add');await snap('modal');await page.locator('[data-dismiss=connect]').click();await click('hide');await page.setViewportSize({width:1366,height:800});
 console.log('PASS page, access controls, local project, diagnostics, 390px mobile');
 if(mockMode){
 const connect=async(p,key)=>{
 if(!await page.locator('#connect').isVisible())await click('add');
 await page.selectOption('#kind',p);await page.fill('#model',p+'-test');if(p!=='codex')await page.fill('#key',key);await click('save');
 };
 await connect('gemini','invalid-key');await page.locator('#linkerror').filter({hasText:'отклонил'}).waitFor();
 for(const p of ['deepseek','groq']){await connect(p,'fixture-'+p);await page.locator('#connect').waitFor({state:'hidden'});await page.waitForFunction(p=>document.getElementById('provider').value===p,p)}
 const profiles=await (await fetch(base+'/api/providers',{headers})).text();assert(!profiles.includes('fixture-'));assert.equal(JSON.parse(profiles).length,2);
 const chat=async m=>{await page.fill('#prompt',m);await click('submit');};
 const wait=async s=>{await page.locator('.msg').last().filter({hasText:s}).waitFor();await page.locator('#stop').waitFor({state:'hidden'})};
 await chat('hello');await wait('Привет, мир');
 await chat('history');await wait('Привет, мир');assert(requests.at(-1).messages.some(m=>m.content==='hello'));
 await chat('switch');await wait('Передать запрос');assert.equal(calls.filter(c=>c[0]==='deepseek-test').length,0);
 await page.locator('.mini').last().click();await wait('Привет, мир');assert.equal(calls.at(-1)[0],'deepseek-test');
 await page.check('#files');await page.check('#edit');await chat('edit');await page.getByText('Применить к файлу').waitFor();
 const read=()=>fs.readFileSync(path.join(env.RELAY_WORKSPACE,'README.md'),'utf8');assert.equal(read(),'seed\n');
 await page.getByText('Применить к файлу').click();await page.getByText(/Сохранено/).waitFor();assert.equal(read(),'verified\n');
 assert(fs.readdirSync(env.RELAY_WORKSPACE).some(s=>s.endsWith('.bak')&&fs.readFileSync(path.join(env.RELAY_WORKSPACE,s),'utf8')==='seed\n'));await snap('chat');
 await chat('cancel');await page.locator('.msg').last().filter({hasText:'Поток'}).waitFor();await click('stop');await wait('Остановлено');
 await page.waitForTimeout(600);assert.equal((await fetch(base+'/api/providers',{headers})).status,200);
 await page.locator('#profiles .ico').first().click();await page.fill('#priority','4');await click('update');await page.waitForTimeout(200);
 const newprofiles=await (await fetch(base+'/api/providers',{headers})).json();assert.equal(newprofiles[0].priority,4);
 await page.locator('#profiles .ico').first().click();await click('remove');await page.waitForTimeout(150);assert.equal((await (await fetch(base+'/api/providers',{headers})).json()).length,1);
 for(const p of ['zai','gemini','qwen','anthropic','codex']){
 await connect(p,'fixture-'+p);await page.locator('#connect').waitFor({state:'hidden'});await page.waitForFunction(p=>document.getElementById('provider').value===p,p);
 await chat(p==='codex'?'stdio-test':'testing '+p);
 await wait(p==='codex'?'Fixture reply confirmed':p==='anthropic'?'Anthropic test answer':'Привет, мир');
 }
 const quota=await (await fetch(base+'/api/quota/refresh',{method:'POST',headers})).json();
 assert(quota.some(w=>w.provider==='codex'&&w.source==='app_server'&&w.percent_used===35));
 await page.selectOption('#provider','qwen');await chat('truncated');await wait('полный ответ');
 await page.selectOption('#provider','groq');await page.check('#auto');await chat('auto-route');await wait('Привет, мир');
 assert.equal(calls.at(-1)[0],'zai-test');
 assert.equal(calls.filter(v=>v[0]==='groq-test'&&v[1]==='auto-route').length,0);
 console.log('PASS active API, truncated SSE and automatic rerouting after consent');
 await page.reload();await page.getByText('Сервер работает').waitFor();await page.locator('.models').first().waitFor();
 const signout=await fetch(base+'/auth/logout',{method:'POST',headers});assert.equal(signout.status,204);assert.equal((await fetch(base+'/api/status',{headers})).status,401);
 console.log('PASS ZAI, Gemini, Qwen, Anthropic, Codex subprocess, 5h quota, session revocation');
 console.log('PASS rejected key, two providers, split UTF-8 SSE, context, 429 consent, staged patch, backup, cancel, edit and delete');
 }
 assert.deepEqual(errors,[]);
 console.log('PASS zero browser exceptions')
}
run().catch(async e=>{if(tracePage)console.log('test context',calls,await tracePage.locator('#provider').inputValue(),(await tracePage.locator('.msg').allTextContents()).at(-1)?.slice(-320));console.error(String(e).split('http://127.0.0.1')[0].slice(0,1200));process.exitCode=1}).finally(async()=>{if(child)child.kill();if(server){server.closeAllConnections();server.close()}if(browser)await browser.close()});
