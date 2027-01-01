-- Only opaque, actor-bound exchange data crosses the MENU/PLAYER boundary.
-- Service offers and action results must be rechecked by the receiving script.
local channel={}
local function hex(s)
    return (s:gsub('.',function(c) return string.format('%02x',c:byte()) end))
end
local function decode(s,n)
    if #s>2*n or #s%2~=0 or s:find('[^0-9a-f]') then return end
    local text=s:gsub('..',function(pair) return string.char(tonumber(pair,16)) end)
    if not text:find('[%c#]') then return text end
end
function channel.name(serial,request,options)
    if type(request)~='table' or type(serial)~='number' or serial<1 or serial>2147483647 or serial%1~=0
        or type(request.actor)~='string' or not request.actor:find('%S') or #request.actor>512
        or request.actor:find('%c') or type(request.query)~='string' or #request.query>1024
        or not request.query:find('%S') or request.query:find('[%c#]') then return end
    return string.format('OMWSE_Field_v1_%d_',serial)..hex(request.actor)..'_'..hex(request.query)..'_'..options
end
function channel.reply(frame,serial,instance)
    if type(frame)~='table' or frame.serial~=serial or frame.instance~=instance or type(frame.wire)~='string'
        or #frame.wire>4450 then return end
    local id,a,control=frame.wire:match('^([1-9]%d*) ([a-f0-9]+) ([a-f0-9]*)$')
    if not id or #id>20 then return end
    local text,payload=decode(a,2048),decode(control,160)
    if not text or not text:find('%S') or not payload then return end
    if payload~='' and payload:sub(1,#id+1)~=id..' ' then return end
    local offer=payload:match('^%d+ offer ([a-z]+)$')
    if offer and offer~='barter' and offer~='travel' then return end
    return {id=id,text=text,payload=payload,offer=offer,encoded=a}
end
function channel.journal(q,response)
    return response.id..' '..hex(q)..' '..response.encoded
end
return channel
