-- No engine, filesystem fixtures or external services.
package.path='openmw/project-harness/?.lua;'..package.path
local journal=require('scripts.project_harness.journal')

local function hex(s)
    return (s:gsub('.',function(c) return string.format('%02x',c:byte()) end))
end
local function message(id,q,a)
    return id..' '..hex(q)..' '..hex(a)
end
local function actor(id,record)
    return {id=id,recordId=record or 'guard'}
end
local a=actor('0x1')
local b=actor('@0x2')
local c=actor('0x1','another')
local book=journal.new()
local empty='v1:7:307831:'
assert(book:export(a,7)==empty)
assert(book:export(b,1)=='v1:1:40307832:')
assert(book:export(a,2147483647)=='v1:2147483647:307831:')
for _,serial in ipairs({0,-1,'1',1.25,math.huge,0/0}) do assert(not book:export(a,serial)) end
for _,bad in ipairs({false,'',{},actor(''),actor('  '),actor('x',''),actor('x','\0'),
    actor(('a'):rep(129)),actor('\255'),actor('a',('x'):rep(129)),
    setmetatable({},{__index=function() error('unloaded') end})}) do
    assert(not book:export(bad,7))
    assert(not book:append(bad,'1 61 62'))
end

local q,reply='Привет, эльф!','Да; я здесь. 🌙'
local first=message('18446744073709551615',q,reply)
assert(book:append(a,first))
assert(not book:append(a,first))
assert(not book:append(b,first))
assert(not book:append(a,'18446744073709551615 61 62'))
assert(book:export(b,1)=='v1:1:40307832:')
assert(book:export(c,7)==empty)
assert(book:append(c,'2 61 62'))
assert(book:export(c,7)==empty..'61,62')
local original=empty..hex(q)..','..hex(reply)
assert(book:export(a,7)==original)
local old=book:save()
assert(old[2][4]==q and old[2][5]==reply)
assert(book:append(a,'3 6f 6b'))
assert(book:export(a,7)==original..';6f,6b')
local later=book:save()
assert(book:load(old))
old[2][4]='modified'
assert(book:export(a,7)==original)
local snapshot=book:save()
snapshot[2][4]='alias'
assert(book:export(a,7)==original)
assert(book:load(later) and book:export(a,7)==original..';6f,6b')
assert(not book:append(a,'3 6f 6b'))
assert(journal.new():export(a,7)==empty)

for _,bad in ipairs({false,{},'',0,'0 61 62','00 61 62','01 61 62','-1 61 62','1  62',
    '1 61 ','1 61 62 ','1 61 62 63','1 6G 62','1 6A 62','1 61 A0','1 6 62','1 61 6',
    ('1'):rep(21)..' 61 62','1 '..('61'):rep(4097)..' 62','1 61 '..('62'):rep(2049)}) do
    assert(not book:append(a,bad))
end
for _,bad in ipairs({'00','0102','09','0a','0d','1f','7f','c280','c29f','80','bf',
    'c080','c1bf','c2','e09f80','eda080','edbfbf','f0808080','f4908080','f5808080',
    'f09f','f0908041','ff','61ff62'}) do
    assert(not book:append(a,'4 '..bad..' 61'))
    assert(not book:append(a,'4 61 '..bad))
end
assert(book:export(a,7)==original..';6f,6b')
assert(book:append(a,'4 c2a0e0a080ed9fbf f0908080f48fbfbf'))

local function row(id)
    return {'instance'..id,'guard',tostring(id),'q','a'}
end
local cyclic={1}
cyclic[2]=cyclic
local oversized={1}
for i=1,65 do oversized[i+1]=row(i) end
local malformed={{}, {2}, {1,{}}, {1,row(1),row(1)}, {1,row(1),{'y','guard','1','b','c'}},
    {1,row(1),{'instance1','guard','2','b','c'}}, {1,row(1),true}, {1,row(1), extra=true},
    {1,[3]=row(1)}, {1,[1000000]=row(1)}, cyclic,oversized,
    {1,{'x','guard','1','q'}},{1,{'x','guard','1','q',{}}},
    {1,{'x','guard','0','q','a'}},{1,{'x','g','1','\192\128','a'}},
    {1,{'x','g','1','q','\0'}},{1,{'x','g','1',('x'):rep(4097),'a'}},
    {1,{'x','g','1','q',('x'):rep(2049)}},
    {1,{'x','g','1',('x'):rep(4096),('a'):rep(2048),'2','q','a'}}}
local many={'x','g'}
for i=1,7 do
    local n=#many
    many[n+1],many[n+2],many[n+3]=tostring(i),'q','a'
end
malformed[#malformed+1]={1,many}
for _,bad in ipairs(malformed) do
    assert(book:load(later))
    assert(not book:load(bad))
    assert(book:export(a,7)==empty and #book:save()==1)
end
assert(book:load(later))
assert(not book:load(nil) and book:export(a,7)==empty)

for i=1,7 do assert(book:append(a,message(i,tostring(i),'r'))) end
assert(book:export(a,7)==empty..'32,72;33,72;34,72;35,72;36,72;37,72')
local fullQ,fullA=('я'):rep(2048),('🌙'):rep(512)
assert(book:append(a,message(8,fullQ,fullA)))
assert(book:export(a,7)==empty..hex(fullQ)..','..hex(fullA))
assert(book:append(a,'9 61 62') and book:export(a,7)==empty..'61,62')
for i=1,63 do assert(book:append(actor('x'..i),message(100+i,fullQ,fullA))) end
-- Refresh the oldest entry, evict the next least recently written actor.
assert(book:append(a,'10 63 64'))
assert(book:append(actor('x64'),'164 65 66'))
local maximum=book:save()
assert(#maximum==65 and book:load(maximum))
assert(book:export(a,7)==empty..'61,62;63,64')
assert(book:export(actor('x1'),1)=='v1:1:7831:')
assert(book:export(actor('x2'),1)=='v1:1:7832:'..hex(fullQ)..','..hex(fullA))
print('Save journal validation, isolation and eviction OK')
