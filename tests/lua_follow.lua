-- Simulate only engine bindings. The real IPC, GLOBAL and NPC scripts run here.
package.path = 'openmw/zdorpgai/?.lua;' .. package.path
local json = require('scripts.zdorpgai.json')
local cell = {name='Tavern'}
local function vec(x,y,z) return {x=x, y=y or 0, z=z or 0} end
local function yes() return true end
local function no() return false end
local function actor(name, id, x)
    return {recordId=name, id=id, enabled=true, cell=cell, position=vec(x), isValid=yes, hasScript=yes}
end
local player = actor('player','player#1',0)
local npc = actor('merchant','merchant#1',350)
local disposition,speech,personality,intelligence,reputation,resistance=80,30.9,30,30,0,50
local services = {Barter=false,Travel=false,Spells=false,Spellmaking=false,Enchanting=false,Training=false,Repair=false}
local record = {name='Local',class='commoner',servicesOffered=services}
local ring = {stage=0,started=false}
local world = {activeActors={npc,player}}
local wander = {type='Wander'}
local packages, starts = {wander}, 0
local ai = {
    startPackage=function(p)
        assert(p.type=='Follow' and p.target==player and p.cancelOther==false and p.duration==1)
        starts = starts+1
        table.insert(packages,1,p)
    end,
    forEachPackage=function(f)
        for _,p in ipairs(packages) do f(p) end
    end,
    filterPackages=function(f)
        for i=#packages,1,-1 do
            if not f(packages[i]) then table.remove(packages,i) end
        end
    end,
    getActivePackage=function() return packages[1] end,
    getActiveTarget=function(kind)
        if packages[1] and packages[1].type==kind then return packages[1].target end
    end,
    isFleeing=no,
}
local global, localScript
function player:sendEvent() end
function npc:sendEvent(kind,data) localScript.eventHandlers[kind](data) end
local clock, content = 0, ''
package.loaded['openmw.core'] = {
    getRealTime=function() return clock end, isWorldPaused=no,
    sendGlobalEvent=function(kind,data) global.eventHandlers[kind](data) end,
}
package.loaded['openmw.types'] = {
    NPC={
        objectIsInstance=function(obj) return obj~=player end,
        record=function() return record end,
        getDisposition=function(obj,who)
            assert(obj==npc and who==player)
            return disposition
        end,
        stats={
            skills={speechcraft=function(obj)
                return {modified=obj==player and speech or resistance}
            end},
            reputation=function() return {current=reputation} end,
        },
    },
    Player={
        objectIsInstance=function(obj) return obj==player end,
        quests=function(who) assert(who==player) return {ms_fargothring=ring} end,
    },
    Actor={
        stats={attributes={
            personality=function() return {modified=personality} end,
            intelligence=function() return {modified=intelligence} end,
        }},
        isDead=function(obj) return obj.dead end, canMove=yes,
        getStance=function(obj) return obj.stance or 0 end, STANCE={Nothing=0},
    },
}
package.loaded['openmw.world'] = world
package.loaded['openmw.util'] = {vector3=vec}
package.loaded['openmw.interfaces'] = {AI=ai}
package.loaded['openmw.self'] = setmetatable({object=npc,isActive=yes},{__index=npc})
package.loaded['openmw.vfs'] = {open=function()
    return {read=function() return content end,close=function() end}
end}
local log, results, views = print, {}, {}
print = function(line)
    local body = line:match('^%[ZDORPG_MSG%](.+)')
    if not body then return end
    local msg=json.decode(body)
    if msg.type=='HarnessSnapshot' or msg.type=='GetCharactersWhoHear' then
        views[msg.responseTo] = msg.data.characters
    end
    if msg.type=='HarnessActionResult' then
        assert(not results[msg.responseTo], 'duplicate result')
        assert(msg.data.npcId==npc.recordId)
        results[msg.responseTo]=msg.data
    end
end
global = require('scripts.zdorpgai.global')
localScript = require('scripts.zdorpgai.follow')
global.engineHandlers.onPlayerAdded(player)

local session, index
local function poll()
    for _=1,5 do global.engineHandlers.onUpdate(0.01) end
end
local function reset(name)
    session, index, results = name, 0, {}
    content = 'session:' .. name .. '\n'
    poll()
end
local function tick(dt)
    clock = clock+dt
    localScript.engineHandlers.onUpdate(dt)
    poll()
end
local function command(kind,data)
    index=index+1
    content=content..json.encode({type=kind,id=index,data=data})..'\n'
    poll()
    return index
end
local function snapshot(plain)
    return command(plain and 'GetCharactersWhoHear' or 'HarnessSnapshot',
        {characterId='player',maxDistanceMeters=15,followNpcId=npc.recordId})
end
local function request(kind, view, sid, reason)
    local id = view or snapshot(kind=='Stop')
    local data = {npcId=npc.recordId,sessionId=sid or session,snapshotId=id}
    if kind=='Follow' then
        data.agreement={npcId=npc.recordId,sessionId=sid or session,snapshotId=id,reason=reason or 'brief_help'}
    end
    return command('Harness'..kind,data)
end
local function refused(id, err)
    assert(results[id] and results[id].error==err, 'expected '..err..' for '..id)
    assert(results[id].followsPlayer==false)
end
local function original() assert(#packages==1 and packages[1]==wander) end
local function begin()
    local id=request('Follow')
    tick(0.1)
    assert(not results[id] and #packages==2)
    npc.position=vec(npc.position.x-10)
    tick(0.2)
    assert(results[id].followsPlayer and results[id].displacementMeters>0.1)
    return id
end

reset('legacy')
assert(not results[request('Follow')] and starts==0)
reset('h1-one')
-- Raw speech, rich requests without a target and ordinary snapshots never grant authority.
local plain=snapshot(true)
assert(not views[plain][1].followFacts)
refused(request('Follow',plain),'no_agreement')
local unscoped=command('HarnessSnapshot',{characterId='player'})
assert(not views[unscoped][1].followFacts)
local fresh=snapshot()
local facts=views[fresh][1].followFacts
assert(facts.speech==30 and facts.disposition==80 and not facts.duty and not facts.busy and not facts.hasMotive)
refused(command('HarnessFollow',{npcId=npc.recordId,sessionId=session,snapshotId=fresh}),'no_agreement')
world.activeActors[3]=actor('bystander','bystander#3',400)
local targeted=views[snapshot()]
assert(#targeted==2 and targeted[1].followFacts and not targeted[2].followFacts)
world.activeActors[3]=nil
for _,bad in ipairs({{reason='unknown'},{snapshotId=0},{sessionId='other'},{npcId='other'}}) do
    local snap=snapshot()
    local agreement={reason='brief_help',npcId=npc.recordId,sessionId=session,snapshotId=snap}
    for k,v in pairs(bad) do agreement[k]=v end
    refused(command('HarnessFollow',{npcId=npc.recordId,sessionId=session,snapshotId=snap,
        agreement=agreement}),'no_agreement')
end
local stale=snapshot()
disposition=79
refused(request('Follow',stale),'facts_changed')
refused(request('Follow'),'unwilling')
disposition=80
speech=29
refused(request('Follow'),'unwilling')
speech=30
reputation=nil
local missing=snapshot()
assert(not views[missing][1].followFacts)
refused(request('Follow',missing),'no_agreement')
reputation=0
for _,class in ipairs({'guard','trader','ordinator guard','enchanter service'}) do
    record.class=class
    assert(views[snapshot()][1].followFacts.duty)
    refused(request('Follow'),'unwilling')
end
record.class='commoner'
services.Travel=true
refused(request('Follow'),'unwilling')
services.Travel=false
refused(request('Follow',nil,nil,'favor'),'unwilling')
npc.recordId='fargoth'
ring.started,ring.stage=true,10
refused(request('Follow',nil,nil,'favor'),'unwilling')
ring.stage=100
local helped=snapshot()
assert(views[helped][1].followFacts.hasMotive)
ring.stage=10
refused(request('Follow',helped,nil,'favor'),'facts_changed')
npc.recordId='merchant'
npc.hasScript=no
refused(request('Follow'),'disabled')
npc.hasScript=yes
refused(request('Follow',nil,'h1-wrong'),'wrong_session')
local view=snapshot()
tick(2.1)
refused(request('Follow',view),'stale_snapshot')
view=snapshot()
local other=actor('merchant','merchant#2',100)
world.activeActors[1]=other
refused(request('Follow',view),'unavailable')
world.activeActors[1]=npc
world.activeActors[3]=other
refused(request('Follow'),'unavailable')
world.activeActors[3]=nil
view=snapshot()
npc.cell={}
refused(request('Follow',view),'unavailable')
npc.cell=cell
npc.position=vec(1050)
refused(request('Follow'),'unavailable')
npc.position=vec(350)
player.dead=true
refused(request('Follow'),'unavailable')
player.dead=false
player.stance=1
refused(request('Follow'),'unavailable')
player.stance=0
local foreign = {type='Follow',target=player,destPosition=vec(0)}
local initial=snapshot()
packages[2]={type='Combat'}
refused(request('Follow',initial),'unsafe')
packages[2]=nil
for _,p in ipairs({foreign,{type='Combat'},{type='Escort'},{type='Travel'}}) do
    packages[2]=p
    assert(views[snapshot()][1].followFacts.busy)
    refused(request('Follow'),'unwilling')
    refused(request('Stop'),'not_owned')
    assert(packages[2]==p)
end
packages[2]=nil
assert(starts==0)
view=snapshot()
local waiting=request('Follow',view)
refused(request('Follow',view),'stale_snapshot')
player.position=vec(210)
tick(0.1)
assert(not results[waiting] and starts==1)
tick(4)
refused(waiting,'timeout')
original()
player.position=vec(0)
local wrongDirection=request('Follow')
npc.position=vec(390)
tick(0.1)
assert(not results[wrongDirection])
npc.cell={}
tick(0.1)
refused(wrongDirection,'unavailable')
npc.cell=cell
original()
begin()
refused(request('Follow'),'busy')
local stop=request('Stop')
original()
npc.position=vec(320)
tick(0.3)
assert(not results[stop])
tick(0.41)
assert(not results[stop].error and results[stop].followsPlayer==false)
assert(math.abs(results[stop].displacementMeters-60/70)<0.0001)
local proof = results[stop].stopEvidence
assert(proof.previousPackage=='Follow' and proof.resumePackage=='Wander')
assert(proof.activePackage=='Wander' and proof.followAbsent and proof.observedSeconds>=0.4)
refused(request('Stop'),'not_owned')
-- A hidden Follow package invalidates the transition even under Wander.
begin()
local hidden=request('Stop')
packages[2]=foreign
tick(0.1)
refused(hidden,'unsafe')
assert(packages[2]==foreign)
packages[2]=nil
-- An empty queue cannot stand in for the actor's original Wander.
begin()
local mismatch=request('Stop')
packages={}
tick(0.1)
refused(mismatch,'package_changed')
-- Idle requires an actual interval of rest.
local expectedStarts=starts
local idleStart=request('Follow')
npc.position=vec(npc.position.x-10)
tick(0.2)
assert(results[idleStart].followsPlayer and starts==expectedStarts+1)
local idleStop=request('Stop')
npc.position=vec(npc.position.x+20)
tick(0.41)
assert(not results[idleStop])
npc.position=vec(npc.position.x+1)
tick(0.41)
assert(results[idleStop].stopEvidence.activePackage=='Idle')
assert(results[idleStop].displacementMeters>0 and results[idleStop].displacementMeters<=0.02)
packages={wander}
begin()
packages[1]=foreign
tick(0.1)
refused(request('Stop'),'not_owned')
assert(packages[1]==foreign)
table.remove(packages,1)
begin()
table.insert(packages,1,{type='Combat'})
tick(0.1)
assert(#packages==2 and packages[1].type=='Combat')
table.remove(packages,1)
begin()
reset('h1-two')
original()
begin()
tick(30.1)
original()
-- Fresh wrappers instead of stable Lua package identity.
ai.forEachPackage=function(f)
    for _,p in ipairs(packages) do f({type=p.type,target=p.target}) end
end
packages={}
local drift=request('Follow')
npc.position=vec(npc.position.x-10)
tick(0.2)
assert(results[drift].followsPlayer)
local delayed=request('Stop')
for i=1,4 do
    npc.position=vec(npc.position.x+5)
    tick(0.5)
    assert(not results[delayed])
end
tick(2.1)
refused(delayed,'timeout')
packages={wander}
original()
begin()
local saved=packages[1]
localScript.engineHandlers.onLoad()
reset('h1-after-load')
tick(0.1)
refused(request('Stop'),'not_owned')
assert(packages[1]==saved)
table.remove(packages,1) -- Simulate engine expiration.
-- Returning a real favour still requires the threshold, including when
-- persuasion uses negative modifiers truncated toward zero.
npc.recordId='fargoth'
ring.started,ring.stage=true,100
disposition,speech,personality,intelligence,reputation,resistance=40,40,40,40,-4,51
local favor=request('Follow',nil,nil,'favor')
npc.position=vec(npc.position.x-10)
tick(0.2)
assert(results[favor].followsPlayer)
disposition=0
local release=request('Stop')
tick(0.41)
assert(results[release].stopEvidence.activePackage=='Wander')
disposition=39
refused(request('Follow',nil,nil,'favor'),'unwilling')
npc.recordId='merchant'
disposition=90
begin()
table.insert(packages,1,foreign)
tick(0.1)
assert(#packages==3 and packages[1]==foreign)
refused(request('Stop'),'not_owned')
log('Lua verified Follow/Stop OK')
