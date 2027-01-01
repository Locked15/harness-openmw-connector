-- Save format: {1, lastEvent, {instance, record, id, verb, sense, ...}, ...}.
-- Rows are ordered by last write. Never retain actor handles, names or event text.
local Log = {}
Log.__index = Log
local MAX_ID, MAX_ROWS, MAX_ACTORS, MAX_EVENTS = 2147483647, 33, 64, 4
local senses = {
    hit={victim=true, hurt=true, seen=true, glimpse=true, heard=true},
    take={seen=true},
}

local function integer(x,low,high)
    return type(x)=='number' and x>=low and x<=high and x%1==0
end

-- Avoid the undefined length of sparse arrays, including on malformed loads.
local function length(t,limit)
    if type(t)~='table' then return end
    local n,highest=0,0
    for key in next,t do
        if not integer(key,1,limit) then return end
        highest=math.max(highest,key)
        n=n+1
    end
    if n==highest then return n end
end

-- LuaJIT-compatible strict UTF-8 excluding C0, DEL and C1.
local function valid(s)
    if type(s)~='string' or #s>128 or not s:find('%S') then return false end
    local i=1
    while i<=#s do
        local b=s:byte(i)
        if b<32 or (b>=127 and b<194) or b>244 then return false end
        local extra=b<128 and 0 or b<224 and 1 or b<240 and 2 or 3
        if i+extra>#s then return false end
        for j=i+1,i+extra do
            local c=s:byte(j)
            if c<128 or c>191 then return false end
        end
        if extra>0 then
            local c=s:byte(i+1)
            if ((b==194 or b==224) and c<160) or (b==237 and c>159)
                or (b==240 and c<144) or (b==244 and c>143) then return false end
        end
        i=i+extra+1
    end
    return true
end

local function identity(actor)
    if actor.isValid and not actor:isValid() then return end
    local id,record=actor.id,actor.recordId
    if valid(id) and valid(record) then return id,record end
end

local function read(actor)
    local ok,id,record=pcall(identity,actor)
    if ok then return id,record end
end

local function key(instance,record)
    return instance..'\0'..record
end

function Log:save()
    local data={1,self.last}
    for _,row in ipairs(self.rows) do
        local copy={}
        for i=1,#row do copy[i]=row[i] end
        data[#data+1]=copy
    end
    return data
end

-- Fail closed for the whole branch. Mixing a partial snapshot with observations
-- from the previous character would grant knowledge across saves.
function Log:load(data)
    self.rows,self.last={},0
    local count=length(data,MAX_ACTORS+2)
    if not count or count<2 or rawget(data,1)~=1 then return false end
    local last=rawget(data,2)
    if not integer(last,0,MAX_ID) then return false end
    local rows,actors,events={},{},{}
    local latest=0
    for i=3,count do
        local source=rawget(data,i)
        local size=length(source,2+3*MAX_EVENTS)
        if not size or size<5 or (size-2)%3~=0 then return false end
        local instance,record=rawget(source,1),rawget(source,2)
        if not valid(instance) or not valid(record) then return false end
        local actor=key(instance,record)
        if actors[actor] then return false end
        actors[actor]=true
        local row,previous={instance,record},0
        for j=3,size,3 do
            local id,verb,sense=rawget(source,j),rawget(source,j+1),rawget(source,j+2)
            if not integer(id,previous+1,last) or not senses[verb] or not senses[verb][sense] then
                return false
            end
            local event=events[id] or {verb=verb,n=0}
            if event.verb~=verb or event.n>=MAX_ROWS then return false end
            event.n=event.n+1
            events[id]=event
            row[j],row[j+1],row[j+2]=id,verb,sense
            previous=id
        end
        if previous<latest then return false end
        latest=previous
        rows[#rows+1]=row
    end
    if latest~=last then return false end
    self.rows,self.last=rows,last
    return true
end

function Log:record(verb,rows)
    local n=length(rows,MAX_ROWS)
    if not senses[verb] or not n or n==0 or self.last>=MAX_ID then return 0 end
    local touched,order={},{}
    for i=1,n do
        local observation=rawget(rows,i)
        if type(observation)~='table' then return 0 end
        local instance,record=read(rawget(observation,'actor'))
        local sense=rawget(observation,'sense')
        if not instance or not senses[verb][sense] then return 0 end
        local k=key(instance,record)
        if touched[k] then
            -- Do not resolve conflicting reports by upgrading perception.
            if touched[k].sense~=sense then return 0 end
        else
            local update={row={instance,record},sense=sense}
            touched[k]=update
            order[#order+1]=update
        end
    end

    -- Find all returning actors before evicting anyone in the same event.
    local kept={}
    for _,row in ipairs(self.rows) do
        local update=touched[key(row[1],row[2])]
        if update then update.row=row else kept[#kept+1]=row end
    end
    self.last=self.last+1
    for _,update in ipairs(order) do
        local row=update.row
        if #row==2+3*MAX_EVENTS then
            for _=1,3 do table.remove(row,3) end
        end
        local j=#row
        row[j+1],row[j+2],row[j+3]=self.last,verb,update.sense
        kept[#kept+1]=row
    end
    while #kept>MAX_ACTORS do table.remove(kept,1) end
    self.rows=kept
    return #order
end

local function hex(c)
    return string.format('%02x',c:byte())
end

function Log:export(actor,serial)
    if not integer(serial,1,9007199254740991) then return nil end
    local instance,record=read(actor)
    if not instance then return nil end
    local prefix=string.format('w1:%.0f:',serial)..instance:gsub('.',hex)..':'
    local entries={}
    for _,row in ipairs(self.rows) do
        if row[1]==instance and row[2]==record then
            for j=3,#row,3 do
                entries[#entries+1]=string.format('%d,%s,%s',row[j],row[j+1],row[j+2])
            end
            break
        end
    end
    return prefix..table.concat(entries,';')
end

return {new=function() return setmetatable({rows={},last=0},Log) end}
