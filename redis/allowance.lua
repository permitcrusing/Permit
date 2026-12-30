-- KEYS: receipt, cooldown, then one counter per metric + duration + epoch.
-- ARGV: verb, receipt retention seconds, then (limit, amount, reset_epoch, 'r'|'t') per counter.
-- settle takes actual tokens or '?' as ARGV[3]. cancel is allowed before dispatch.
-- All keys share one {user:provider:group} hash tag. Use a fresh receipt ID per HTTP attempt.
local op,ttl=ARGV[1],tonumber(ARGV[2])
local now=tonumber(redis.call('TIME')[1])
local function uint(n) return n and n>=0 and n<=1000000000000 and n==math.floor(n) end
if not uint(ttl) or ttl<60 or ttl>34560000 or #KEYS<3 or #KEYS>18 then return redis.error_reply('bad contract') end
local seen={}
for _,key in ipairs(KEYS) do
 if seen[key] then return redis.error_reply('duplicate key') end
 seen[key]=true
end
local old=redis.call('GET',KEYS[1])
local r=old and cjson.decode(old) or { state='held', rows={} }
local function save()
 redis.call('SET',KEYS[1],cjson.encode(r),'EX',ttl)
 return {r.state,0}
end
if op=='reserve' then
 if #ARGV~=2+4*(#KEYS-2) then return redis.error_reply('bad arity') end
 local identity=cjson.encode({KEYS,ARGV})
 if old then
  if r.identity~=identity then return redis.error_reply('receipt mismatch') end
  return {r.state,0}
 end
 local cooldown=tonumber(redis.call('GET',KEYS[2]) or '0')
 if cooldown>now then return {'denied',cooldown} end
 r.identity=identity
 for i=3,#KEYS do
  local j=3+4*(i-3)
  local cap,n,t,metric=tonumber(ARGV[j]),tonumber(ARGV[j+1]),tonumber(ARGV[j+2]),ARGV[j+3]
  if not uint(cap) or not uint(n) or not uint(t) or n<1 or n>cap or t<=now or t-now>ttl or (metric~='t' and metric~='r') then return redis.error_reply('bad window') end
  local raw=redis.call('GET',KEYS[i]) or '0'
  local used=tonumber(raw)
  if not uint(used) then return redis.error_reply('bad counter') end
  if used+n>cap then return {'denied',t} end
  table.insert(r.rows,{KEYS[i],n,t,metric,used+n})
 end
 for i,row in ipairs(r.rows) do redis.call('SET',KEYS[i+2],row[5],'EXAT',row[3]) end
 return save()
end
if not old then return {'unknown',0} end
if #r.rows~=#KEYS-2 then return redis.error_reply('key count') end
for i,row in ipairs(r.rows) do if row[1]~=KEYS[i+2] then return redis.error_reply('receipt keys') end end
if op=='dispatch' then
 if r.state~='held' then return {'duplicate',0} end
 if tonumber(redis.call('GET',KEYS[2]) or '0')>now then return {'blocked',0} end
 for i,row in ipairs(r.rows) do
  if row[3]<=now or redis.call('EXISTS',KEYS[i+2])==0 then return {'expired',0} end
 end
 r.state='sent'
 return save()
end
if r.state=='final' or r.state=='cancelled' then return {r.state,0} end
if op=='cancel' and r.state~='held' then return {'uncertain',0} end
if op~='cancel' and (op~='settle' or r.state~='sent' or (ARGV[3]~='?' and not uint(tonumber(ARGV[3])))) then return redis.error_reply('bad transition') end
local changes={}
for i,row in ipairs(r.rows) do
 if row[3]>now then
  local used=tonumber(redis.call('GET',KEYS[i+2]))
  if not uint(used) or used<row[2] then return redis.error_reply('counter missing') end
  local keep=row[2]
  if op=='cancel' then keep=0 elseif row[4]=='t' then keep=tonumber(ARGV[3]) or keep end
  changes[i]=used-row[2]+keep
 end
end
for i,n in pairs(changes) do redis.call('SET',KEYS[i+2],n,'EXAT',r.rows[i][3]) end
r.state=op=='cancel' and 'cancelled' or 'final'
return save()
