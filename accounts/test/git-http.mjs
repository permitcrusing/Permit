// Temporary test remote. Accept only the Git endpoints of an empty, local test repository.
import http from 'node:http';
import {execFileSync} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {join} from 'node:path';
import {existsSync} from 'node:fs';

const base='/'+randomUUID();
const repo=join(process.cwd(),'remote.git');
if(!process.send||!existsSync(join(repo,'permit-test-only')))throw Error('Use process.test.mjs');
const server=http.createServer(async(req,res)=>{
  try{
    const url=new URL(req.url,'http://127.0.0.1');
    const endpoint=url.pathname.slice(base.length);
    if(!url.pathname.startsWith(base)||!['/info/refs','/git-receive-pack','/git-upload-pack'].includes(endpoint)){
      res.writeHead(404);res.end();return;
    }
    const chunks=[];let size=0;
    for await(const b of req){
      if((size+=b.length)>1048576)throw Error('oversize');
      chunks.push(b);
    }
    const env={...process.env,GIT_PROJECT_ROOT:repo.replaceAll('\\','/'),GIT_HTTP_EXPORT_ALL:'1',
      REQUEST_METHOD:req.method,PATH_INFO:endpoint,QUERY_STRING:url.search.slice(1),
      CONTENT_TYPE:req.headers['content-type']||'',CONTENT_LENGTH:String(size),
      REMOTE_USER:'local-test',REMOTE_ADDR:'127.0.0.1'};
    const result=execFileSync('git',['http-backend'],{input:Buffer.concat(chunks),env,windowsHide:true,timeout:8000});
    const split=result.indexOf('\r\n\r\n');
    if(split<0)throw Error('Invalid CGI response');
    for(const header of result.subarray(0,split).toString('ascii').split('\r\n')){
      const index=header.indexOf(':'),k=header.slice(0,index),v=header.slice(index+1).trim();
      if(k==='Status')res.statusCode=Number(v.split(' ')[0]);else res.setHeader(k,v);
    }
    res.end(result.subarray(split+4));
  }catch{res.writeHead(500);res.end()}
});
server.listen(0,'127.0.0.1',()=>process.send('http://127.0.0.1:'+server.address().port+base));
process.on('disconnect',()=>process.exit(0));
setTimeout(()=>process.exit(1),45000).unref();
