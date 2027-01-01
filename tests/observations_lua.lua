-- Synthetic observers only. No engine, save files, or native plugin.
package.path='openmw/project-harness/?.lua;'..package.path
local observations=require('scripts.project_harness.observations')
local function npc(id,record)
    return {id=id,recordId=record or 'guard',name='Same display name'}
end
local function saw(actor,sense)
    return {actor=actor,sense=sense}
end
local function prefix(actor,serial)
    return 'w1:'..serial..':'..actor.id:gsub('.',function(c)
        return string.format('%02x',c:byte())
    end)..':'
end
local function expect(log,actor,tail)
    assert(log:export(actor,7)==prefix(actor,7)..(tail or ''))
end

local log=observations.new()
local a,b,c,d,e=npc('@0x1'),npc('@0x2'),npc('@0x3'),npc('@0x4'),npc('@0x5')
assert(log:export(a,1)=='w1:1:40307831:')
assert(log:export(npc('ёж'),3)=='w1:3:d191d0b6:')
assert(log:export(a,2147483647)=='w1:2147483647:40307831:')
for _,serial in ipairs({0,'1',false,{},-1,1.2,0/0,math.huge}) do assert(not log:export(a,serial)) end
for _,actor in ipairs({true,'bad',{},npc(''),npc('x',' '),npc('\0'),npc('x','\127'),
    npc(('x'):rep(129)),npc('x',('a'):rep(129)),npc('\194\135'),npc('\237\160\128'),
    npc('\240\143\128\128'),npc('\244\144\128\128'),npc('\255'),npc('\226\130'),
    {id='a',recordId='guard',isValid=function()return false end},
    setmetatable({},{__index=function()error('unloaded')end})}) do
    assert(not log:export(actor,1))
    assert(log:record('hit',{saw(a,'heard'),saw(actor,'seen')})==0)
end

-- One event id, different personal knowledge. Neither actor handles nor
-- display names nor another observer's classification enter the export.
local observation=saw(a,'heard')
assert(log:record('hit',{observation,saw(b,'glimpse'),saw(c,'seen'),saw(d,'victim')})==4)
observation.sense='victim'
expect(log,a,'1,hit,heard')
expect(log,b,'1,hit,glimpse')
expect(log,c,'1,hit,seen')
expect(log,d,'1,hit,victim')
expect(log,e)
assert(log:record('hit',{saw(e,'hurt')})==1)
expect(log,e,'2,hit,hurt')
assert(log:record('take',{saw(a,'seen'),saw(npc(a.id),'seen')})==1)
expect(log,a,'1,hit,heard;3,take,seen')
local different=npc(a.id,'Guard')
local case=npc('@0X1')
expect(log,different)
expect(log,case)
assert(log:record('hit',{saw(different,'seen'),saw(case,'glimpse')})==2)
expect(log,different,'4,hit,seen')
expect(log,case,'4,hit,glimpse')
expect(log,a,'1,hit,heard;3,take,seen')

-- Batches are atomic. Illegal classifications never consume an id.
for _,sense in ipairs({'victim','hurt','glimpse','heard','Seen','seen;5,hit,seen',false}) do
    assert(log:record('take',{saw(a,'seen'),saw(b,sense)})==0)
end
assert(log:record('hit',{saw(a,'heard'),saw(npc(a.id),'victim')})==0)
assert(log:record('hit',{[1]=saw(a,'heard'),[3]=saw(c,'seen')})==0)
assert(log:record('hit',{})==0)
assert(log:record('hit',false)==0)
assert(log:record('miss',{saw(a,'heard')})==0)
assert(log:record('hit',{saw(a,'invalid')})==0)
local old=log:save()
assert(old[2]==4)
assert(log:record('hit',{saw(a,'heard')})==1)
local newer=log:save()
assert(newer[2]==5)
assert(log:load(old))
old[3][5]='seen'
expect(log,b,'1,hit,glimpse')
expect(log,a,'1,hit,heard;3,take,seen')
local detached=log:save()
detached[3][1]='changed'
expect(log,b,'1,hit,glimpse')
assert(log:load(newer))
expect(log,a,'1,hit,heard;3,take,seen;5,hit,heard')
assert(log:load({1,0}))
expect(log,a)
assert(log:record('take',{saw(b,'seen')})==1)
expect(log,b,'1,take,seen')
expect(observations.new(),b)

-- Reject damaged shapes, conflicting reports and non-monotone histories.
local function row(id)
    return {id,'guard',1,'hit','heard'}
end
local loop={1,1}
loop[3]=loop
local corrupt={
    false, 1, '1', {}, {2,0}, {1,1}, {1,-1}, {1,1.5}, {1,0,extra=true},
    {1,1,[4]=row('a')}, {1,1,[1000000]=row('a')}, loop, {1,1,row('a'),{}},
    {1,1,row('a'),row('a')}, {1,1,row('a'),{'b','g',1,'take','seen'}},
    {1,1,{'a','g',1,'hit','seen',1,'hit','heard'}},
    {1,2,{'a','g',2,'hit','seen',1,'hit','seen'}},
    {1,2,{'a','g',2,'hit','heard'},row('b')}, {1,2,row('a')},
    {1,1,{'a','g',0,'hit','heard'}}, {1,1,{'a','g',1,'take','hurt'}},
    {1,1,{'a','g',1,'hit','heard;2,take,seen'}}, {1,1,{'a','g',1,'hit','seen','extra'}},
    {1,1,{'a','g',1,'miss','seen'}}, {1,1,{'x','\255',1,'hit','seen'}},
    {1,1,{'a','g','1','hit','seen'}}, {1,1,{'a','g',1,'hit',{}}},
    {1,2147483648,{'a','g',2147483648,'hit','seen'}},
}
local tooMany={'a','guard'}
for i=1,5 do
    local j=#tooMany
    tooMany[j+1],tooMany[j+2],tooMany[j+3]=i,'hit','heard'
end
corrupt[#corrupt+1]={1,5,tooMany}
local oversized={1,65}
local crowd={1,1}
for i=1,65 do
    oversized[i+2]={tostring(i),'g',i,'hit','seen'}
    if i<=34 then crowd[i+2]=row(tostring(i)) end
end
corrupt[#corrupt+1]=oversized
corrupt[#corrupt+1]=crowd
for _,bad in ipairs(corrupt) do
    assert(log:load(newer))
    assert(not log:load(bad))
    assert(#log:save()==2 and log:save()[2]==0)
    expect(log,a)
end
assert(log:load(newer))
assert(not log:load(nil))
expect(log,a)
assert(log:load({1,2147483646,{a.id,a.recordId,2147483646,'hit','hurt'}}))
assert(log:record('hit',{saw(a,'seen')})==1)
assert(log:record('hit',{saw(a,'heard')})==0)
expect(log,a,'2147483646,hit,hurt;2147483647,hit,seen')

-- The first refreshed observer must not be evicted to make room for a
-- different observer of that same event. Keep at most four ordered facts.
log=observations.new()
local group={}
for i=1,34 do group[i]=saw(npc(tostring(i)),'seen') end
assert(log:record('hit',group)==0)
group[34]=nil
assert(log:record('hit',group)==33)
for i=34,64 do assert(log:record('take',{saw(npc(tostring(i)),'seen')})==1) end
assert(log:record('hit',{saw(npc('65'),'heard'),saw(npc('1'),'glimpse')})==2)
expect(log,npc('1'),'1,hit,seen;33,hit,glimpse')
expect(log,npc('2'))
expect(log,npc('65'),'33,hit,heard')
for _=1,3 do assert(log:record('take',{saw(npc('1'),'seen')})==1) end
local maximum=log:save()
assert(#maximum==66 and log:load(maximum))
expect(log,npc('1'),'33,hit,glimpse;34,take,seen;35,take,seen;36,take,seen')
print('Observer identity, perception isolation, save validation and retention OK')
