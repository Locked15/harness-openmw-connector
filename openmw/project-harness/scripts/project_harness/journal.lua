-- Save format: {1, {instance, record, id, question, answer, ...}, ...}.
-- Oldest first. Only plain strings are saved: no objects, wire hex or serials.
local Journal = {}
Journal.__index = Journal
local MAX_ACTORS, MAX_PAIRS, MAX_BYTES = 64, 6, 6144
local HEX, BYTE = {}, {}
for n=0,255 do
    local b,h=string.char(n),string.format('%02x',n)
    HEX[b],BYTE[h]=h,b
end

-- Strict UTF-8 on LuaJIT too. Reject C0/C1, DEL, non-shortest forms,
-- surrogates, stray continuation bytes and code points beyond U+10FFFF.
local function plain(s, limit)
    if type(s)~='string' or #s==0 or #s>limit then return false end
    local i=1
    while i<=#s do
        local b=s:byte(i)
        local extra=0
        if b<32 or b==127 then return false end
        if b>=128 then
            if b<194 or b>244 then return false end
            extra=b<224 and 1 or b<240 and 2 or 3
            if i+extra>#s then return false end
            for j=i+1,i+extra do
                local c=s:byte(j)
                if c<128 or c>191 then return false end
            end
            local c=s:byte(i+1)
            if (b==194 and c<160) or (b==224 and c<160) or (b==237 and c>159)
                or (b==240 and c<144) or (b==244 and c>143) then return false end
        end
        i=i+extra+1
    end
    return true
end

local function identity(instance,record)
    return plain(instance,128) and plain(record,128)
        and instance:find('%S') and record:find('%S')
end

local function readActor(actor)
    return actor.id,actor.recordId
end

local function actorKey(actor)
    local ok,instance,record=pcall(readActor,actor)
    if ok and identity(instance,record) then return instance,record end
end

local function ticket(id)
    return type(id)=='string' and #id<=20 and id:match('^[1-9][0-9]*$')
end

local function decode(hex,limit)
    if #hex>limit*2 or #hex%2~=0 or hex:find('[^0-9a-f]') then return end
    local text=hex:gsub('..',BYTE)
    if plain(text,limit) then return text end
end

-- Never traverse a caller's sparse or cyclic structures recursively.
local function length(t,limit)
    if type(t)~='table' then return end
    local n,highest=0,0
    for key in next,t do
        if type(key)~='number' or key<1 or key>limit or key%1~=0 then return end
        highest=math.max(highest,key)
        n=n+1
    end
    if n==highest then return n end
end

function Journal:save()
    local snapshot={1}
    for _,row in ipairs(self.rows) do
        local copy={}
        for i=1,#row do copy[i]=row[i] end
        snapshot[#snapshot+1]=copy
    end
    return snapshot
end

-- Replace the whole branch, including on an absent, corrupt or future save.
function Journal:load(data)
    self.rows={}
    local count=length(data,MAX_ACTORS+1)
    if not count or rawget(data,1)~=1 then return false end
    local rows,ids,actors={},{},{}
    for i=2,count do
        local src=rawget(data,i)
        local size=length(src,2+MAX_PAIRS*3)
        if not size or size<5 or (size-2)%3~=0 then return false end
        local instance,record=rawget(src,1),rawget(src,2)
        if not identity(instance,record) then return false end
        local key=instance..'\0'..record
        if actors[key] then return false end
        actors[key]=true
        local row,bytes={instance,record},0
        for j=3,size,3 do
            local id,q,a=rawget(src,j),rawget(src,j+1),rawget(src,j+2)
            if not ticket(id) or ids[id] or not plain(q,4096) or not plain(a,2048) then return false end
            bytes=bytes+#q+#a
            if bytes>MAX_BYTES then return false end
            row[j],row[j+1],row[j+2]=id,q,a
            ids[id]=true
        end
        rows[#rows+1]=row
    end
    self.rows=rows
    return true
end

function Journal:append(actor,text)
    local instance,record=actorKey(actor)
    if not instance or type(text)~='string' or #text>20+2+MAX_BYTES*2 then return false end
    local id,qHex,aHex=text:match('^([0-9]+) ([0-9a-f]+) ([0-9a-f]+)$')
    if not ticket(id) then return false end
    local q,a=decode(qHex,4096),decode(aHex,2048)
    if not q or not a then return false end
    local slot
    for i,row in ipairs(self.rows) do
        for j=3,#row,3 do
            if row[j]==id then return false end
        end
        if row[1]==instance and row[2]==record then slot=i end
    end
    local row=slot and table.remove(self.rows,slot) or {instance,record}
    local bytes=#q+#a
    for i=3,#row,3 do bytes=bytes+#row[i+1]+#row[i+2] end
    while #row>=2+3*MAX_PAIRS or bytes>MAX_BYTES do
        bytes=bytes-#row[4]-#row[5]
        for _=1,3 do table.remove(row,3) end
    end
    local n=#row
    row[n+1],row[n+2],row[n+3]=id,q,a
    if #self.rows==MAX_ACTORS then table.remove(self.rows,1) end
    self.rows[#self.rows+1]=row
    return true
end

function Journal:export(actor,serial)
    local instance,record=actorKey(actor)
    if not instance or type(serial)~='number' or serial<1 or serial>9007199254740991
        or serial%1~=0 then return end
    local prefix=string.format('v1:%.0f:',serial)..instance:gsub('.',HEX)..':'
    local pairs={}
    for _,row in ipairs(self.rows) do
        if row[1]==instance and row[2]==record then
            for i=3,#row,3 do
                pairs[#pairs+1]=row[i+1]:gsub('.',HEX)..','..row[i+2]:gsub('.',HEX)
            end
            break
        end
    end
    return prefix..table.concat(pairs,';')
end

-- Tickets are decimal strings, often wider than a Lua number's mantissa.
local function newer(id,prior)
    return not prior or #id>#prior or (#id==#prior and id>prior)
end

local function line(wire,question,latest)
    if type(wire)~='string' or #wire>8240 then return end
    local role,id,origin,hex=wire:match('^([qar]) (%d+) (%d+) ([0-9a-f]+)$')
    if not ticket(id) or not ticket(origin) then return end
    if role=='q' then
        if id~=origin or not newer(id,latest) then return end
    else
        if not question or origin~=question.id or origin~=latest then return end
        if (role=='a' and id~=origin) or (role=='r' and not newer(id,origin)) then return end
    end
    local text=decode(hex,role=='q' and 4096 or 2048)
    if not text or not text:find('%S') then return end
    return {role=role,id=id,text=text,hex=hex,action=text:match('^%s*%[')~=nil}
end

return {line=line,new=function() return setmetatable({rows={}},Journal) end}
