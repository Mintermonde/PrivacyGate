// Both portable versions use the same isolated synthetic Windows profile.
import {copyFileSync,mkdirSync,mkdtempSync,rmSync} from 'node:fs'
import {spawn,spawnSync} from 'node:child_process'
import {randomUUID} from 'node:crypto'
import {join,resolve} from 'node:path'
import {createSyntheticDb} from './composite.mjs'

const scratch=join(process.env.TEMP,'opencode','.private')
mkdirSync(scratch,{recursive:true})
const dir=mkdtempSync(join(scratch,'migration-'))
const profile=join(dir,'PrivacyGate','.private','databases')
mkdirSync(profile,{recursive:true})
createSyntheticDb(join(profile,'a.sqlite'))
createSyntheticDb(join(profile,'b.sqlite'))
let saved,stage='startup'
function check(v){if(!v)throw Error('migration: '+stage)}
async function run(version){
  for(const name of ['PrivacyGate.exe','WebView2Loader.dll'])
    copyFileSync(resolve(`dist/v1.0.0-rc.${version}/desktop`,name),join(dir,name))
  const token=randomUUID()
  const env={...process.env}
  for(const key of Object.keys(env))if(/^(CLOUD_|PRIVACYGATE_|POLZA_|WEBVIEW2_)/i.test(key))delete env[key]
  Object.assign(env,{LOCALAPPDATA:dir,PATH:join(process.env.SystemRoot,'System32'),PRIVACYGATE_PORT:'18899',PRIVACYGATE_TOKEN:token,REFERENCE_DATE:'2026-12-01'})
  const child=spawn(join(dir,'PrivacyGate.exe'),[],{cwd:dir,env,stdio:'ignore'})
  const headers={Authorization:`Bearer ${token}`,'Content-Type':'application/json'}
  async function api(path,body,method=body?'POST':'GET'){
    const r=await fetch('http://127.0.0.1:18899/api/'+path,{method,headers,body:JSON.stringify(body),redirect:'error'})
    check(r.ok)
    return r.json()
  }
  const ask=question=>api('chat/query',{question})
  const bind=async(id,source)=>{
    await api('chats/'+id,{source},'PATCH')
    headers['X-Chat-Id']=id
    headers['X-Database-Id']=source
  }
  try{
    let health
    for(let i=0;i<60&&!health;i++){try{health=await api('health')}catch{await new Promise(r=>setTimeout(r,150))}}
    check(health?.provider==='mock')
    const [a,b]=Object.keys(health.sources)
    check(a&&b&&a!==b)
    if(version===5){
      stage='save settings'
      await api('providers/select',{provider_id:'mock',model:'mock-v1',timeout_secs:17,retries:0})
      stage='save history'
      const {id}=await api('chats',{})
      await bind(id,a)
      const result=await ask('Покажи топ-2 должников')
      check(result.structured_data.rows.length===2)
      saved={id,source:a,request:result.request_id}
    }else{
      stage='restore settings'
      const state=await api('providers')
      check(!state.restore_failed&&state.active.timeout_secs===17&&state.active.retries===0)
      stage='restore history'
      headers['X-Chat-Id']=saved.id
      headers['X-Database-Id']=saved.source
      const [old]=await api('chat/history')
      check(old.request_id===saved.request&&(await api(`queries/${saved.request}/trace`)).structured_data.rows.length===2)
      stage='no implicit access to historic rows'
      check((await ask('Посчитай их общий долг')).trace.coverage==='NEEDS_CLARIFICATION')
      stage='current session'
      check((await ask('Покажи топ-2 должников')).trace.coverage==='COMPLETE')
      check((await ask('А теперь только первых 1')).structured_data.rows.length===1)
      stage='binding reset'
      await bind(saved.id,saved.source===a?b:a)
      await bind(saved.id,saved.source)
      check((await ask('Посчитай их общий долг')).trace.coverage==='NEEDS_CLARIFICATION')
      stage='other chat'
      await bind((await api('chats',{})).id,a)
      check(!(await api('chat/history')).length)
      check((await ask('А теперь только первых 1')).trace.coverage==='NEEDS_CLARIFICATION')
      check(!(await api('audit')).length)
    }
  }finally{
    if(child.pid&&child.exitCode===null){
      spawnSync('powershell.exe',['-NoProfile','-Command',`(Get-Process -Id ${child.pid}).CloseMainWindow()`],{stdio:'ignore'})
      for(let i=0;i<60&&child.exitCode===null;i++)await new Promise(r=>setTimeout(r,150))
      if(child.exitCode===null)child.kill()
    }
  }
  check(child.exitCode===0)
}
try{
  await run(5)
  await run(6)
  console.log('PASS RC5 -> RC6: DPAPI settings, history, session references, chat and source isolation, zero HTTP')
}finally{
  rmSync(dir,{recursive:true,force:true,maxRetries:5})
}
