-- Pass the scope's cooldown key and an absolute Unix deadline.
local proposed=tonumber(ARGV[1])
local now=tonumber(redis.call('TIME')[1])
if not proposed or proposed<=now or proposed~=math.floor(proposed) or proposed>now+34560000 then return redis.error_reply('bad deadline') end
local deadline=math.max(proposed,tonumber(redis.call('GET',KEYS[1]) or '0'))
redis.call('SET',KEYS[1],deadline,'EXAT',deadline)
return deadline
