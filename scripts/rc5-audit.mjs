import {readFileSync,mkdtempSync,rmSync} from 'node:fs'
import {resolve} from 'node:path'
import {spawn} from 'node:child_process'
import {randomUUID} from 'node:crypto'
const dir=mkdtempSync(resolve('.private/audit6-')),token=randomUUID(),mode=process.argv[2]==='ollama'?'ollama':'mock'
const env={...process.env,PRIVACYGATE_DB:resolve('.private/uchebnye-dannye/company.sqlite'),PRIVACYGATE_PORT:'18894',PRIVACYGATE_TOKEN:token,PRIVACYGATE_DESKTOP:'0',REFERENCE_DATE:'2026-12-01',CLOUD_PROVIDER:mode,CLOUD_MODEL:mode==='mock'?'mock-v1':'qwen3:8b',CLOUD_BASE_URL:mode==='mock'?'':'http://127.0.0.1:11434/v1',CLOUD_MAX_RETRIES:'0',CLOUD_TIMEOUT_SECONDS:'120'}
delete env.CLOUD_API_KEY
if(mode==='mock') delete env.CLOUD_TIMEOUT_SECONDS
env.PRIVACYGATE_PORT=mode==='mock'?'18892':'18894'
const p=spawn(resolve('target/debug/privacygate.exe'),[],{cwd:dir,env,stdio:'ignore'})
const headers={Authorization:`Bearer ${token}`,'Content-Type':'application/json'}
async function api(path,body,method=body?'POST':'GET'){
 const r=await fetch(`http://127.0.0.1:${env.PRIVACYGATE_PORT}/api/`+path,{method,headers,body:JSON.stringify(body),redirect:'error'})
 if(!r.ok)throw Error('HTTP '+r.status)
 return r.json()
}
try{
 let h
 for(let i=0;i<50&&!h;i++){try{h=await api('health')}catch{await new Promise(r=>setTimeout(r,150))}}
 if(h?.provider!==mode)throw Error('provider')
 const {id}=await api('chats',{}),source=Object.keys(h.sources)[0]
 await api('chats/'+id,{source},'PATCH')
 headers['X-Chat-Id']=id
 headers['X-Database-Id']=source
 for(const line of readFileSync('scripts/rc6-cases.txt','utf8').trim().split(/\r?\n/)){
  const [tag,question]=line.split('|')
  const {trace:t,llm:m,structured_data:d}=await api('chat/query',{question})
  console.log(mode,tag,t.coverage,t.plan.join('+'),d.rows.length,d.columns.length,m.source,m.network_calls,m.latency_ms,m.total_tokens,t.claims.map(x=>x.predicate).join('+'))
 }
}finally{
 p.kill()
 if(p.exitCode===null&&!p.signalCode)await new Promise(r=>p.once('exit',r))
 rmSync(dir,{recursive:true,force:true,maxRetries:4})
}
