import {serve} from '../server.mjs';
import {newDouble} from './double.mjs';
import {writeFileSync} from 'node:fs';
import {join} from 'node:path';
const dir=process.env.XDG_STATE_HOME;
if(!dir||!process.argv.includes('--offline-test'))throw new Error('Run using browser.py --fixture');
const d=newDouble();
const net=async(url,o)=>{
 if(url.endsWith('/token')&&o.body.has('code')){
   const x=o.body.get('code').split('~');
   d.conf.nonce=x[0];d.conf.challenge=x[1];
 }
 return d.net(url,o);
};
writeFileSync(join(dir,'google-client.json'),JSON.stringify({installed:{
 client_id:'local-test.apps.googleusercontent.com',project_id:'local-test',client_secret:'fixture-config'}}),{flag:'wx'});
const instance=await serve({dir,root:dir,...d,net});
console.log(instance.url);
