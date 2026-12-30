// Stand-in launched by process.test.mjs. Only listens on a private transient port.
import {createServer} from 'node:http';
import fs from 'node:fs';
import {join,dirname,resolve} from 'node:path';
import {strict as assert} from 'node:assert';
const args=process.argv.slice(2);
const home=dirname(process.cwd());
assert.match(home,/qwen-[a-zA-Z0-9_-]{43}$/);
assert.equal(resolve(process.env.HOME),home);
assert.equal(process.env.OPENAI_API_KEY,undefined);
assert.equal(process.env.GITHUB_TOKEN,undefined);
const state=join(home,'fixture-state');
if(args[0]==='serve'){
  assert.deepEqual(args,['serve','--hostname','127.0.0.1','--port','0','--require-auth','--no-web']);
  const token=process.env.QWEN_SERVER_TOKEN;
  assert.equal(token.length,43);
  const srv=createServer(async(req,res)=>{
    assert.equal(req.headers.authorization,'Bearer '+token);
    let data='';
    for await(const part of req)data+=part;
    if(req.url==='/auth/subscription/flows?paywallScene=cli'&&req.method==='POST')
      return res.end(JSON.stringify({id:'login-id',status:'pending',authorizationUrl:'https://chat.qwen.ai/fixture'}));
    if(req.url==='/auth/subscription/flows/login-id'&&req.method==='GET')
      return res.end(JSON.stringify({id:'login-id',status:'ready'}));
    if(req.url==='/workspaces'&&req.method==='GET')
      return res.end(JSON.stringify({workspaces:[{cwd:process.cwd(),id:'test'}]}));
    if(req.url==='/workspaces/test/auth/subscription'&&req.method==='POST'){
      assert.deepEqual(JSON.parse(data),{flowId:'login-id'});
      fs.writeFileSync(state,'ready');
      return res.end(JSON.stringify({success:true}));
    }
    res.writeHead(404);res.end();
  });
  srv.listen(0,'127.0.0.1',()=>console.log('qwen serve listening on http://127.0.0.1:'+srv.address().port+' (fixture)'));
  setTimeout(()=>process.exit(1),10000).unref();
}else{
  assert.equal(process.env.QWEN_SERVER_TOKEN,undefined);
  assert.equal(fs.readFileSync(state,'utf8'),'ready');
  assert.equal(args[0],'--safe-mode');
  assert.equal(args[args.indexOf('--max-tool-calls')+1],'0');
  let payload='';
  process.stdin.setEncoding('utf8');
  for await(const chunk of process.stdin)payload+=chunk;
  const message=JSON.parse(payload).at(-1).content;
  assert.ok(!args.join(' ').includes(message));
  console.log('Принято '+message);
}
