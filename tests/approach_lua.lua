-- No engine, external services or devices.
package.path='openmw/project-harness/?.lua;'..package.path
local now,mode,cb,current=1,nil
local async={callback=function(_,f) return f end}
local function pos(n)
    return setmetatable({x=n},{__sub=function(a,b)
        return {length=function() return math.abs(a.x-b.x) end}
    end})
end
local cell={}
local function object(n,id)
    return {cell=cell,enabled=true,recordId=id,position=pos(n),isValid=function() return true end}
end
local player,npc=object(100,'player'),object(0,'fargoth')
local disposition,fight=60,{base=90,modified=90}
local record={class='commoner',servicesOffered=setmetatable({},{__index=function() return false end})}
local function stat() return {modified=40} end
local types={
    Actor={isDead=function() return false end,canMove=function() return true end,
        STANCE={Nothing=0},getStance=function() return 0 end,
        stats={attributes={intelligence=stat,personality=stat},ai={fight=function() return fight end}}},
    Player={objectIsInstance=function(a) return a==player end,
        quests=function() return {ms_fargothring={stage=100,started=true}} end},
    NPC={objectIsInstance=function(a) return a==npc end,record=function() return record end,
        getDisposition=function() return disposition end,getBaseDisposition=function() return disposition end,
        modifyBaseDisposition=function(_,_,d) disposition=disposition+d end,
        stats={skills={speechcraft=stat,sneak=stat}}}
}
local storage={LIFE_TIME={GameSession=1}}
local sections={}
function storage.playerSection(id)
    sections[id]=sections[id] or {enabled=true,setLifeTime=function() end,
        get=function(t,k) return t[k] end,getCopy=function(t,k) return t[k] end,
        set=function(t,k,v) t[k]=v end}
    return sections[id]
end
local ai={
    isFleeing=function() return false end,
    forEachPackage=function(f) if current then f(current) end end,
    filterPackages=function(f) if not f(current) then current=nil end end,
    getActivePackage=function() return current end,
    getActiveTarget=function() return current and current.target end,
    startPackage=function(p) assert(p.type=='Follow' and not p.cancelOther); current=p end,
}
package.loaded['openmw.interfaces']={AI=ai,UI={getMode=function() return mode end}}
package.loaded['openmw.core']={getRealTime=function() return now end,isWorldPaused=function() return mode~=nil end}
package.loaded['openmw.async']=async
package.loaded['openmw.storage']=storage
package.loaded['openmw.types']=types
package.loaded['openmw.ui']={TYPE={TextEdit=1},create=function(w)
    assert(w.name=='OMWSE_Dialogue_Result_v1' and w.props.ignorePointerEvents)
    cb=w.events.textChanged
    return {destroy=function() end}
end}
local dir='openmw/project-harness/scripts/project_harness/'
package.loaded['openmw.self']=setmetatable({object=npc,isActive=function() return true end},{__index=npc})
local react=dofile(dir..'reaction.lua')
package.loaded['openmw.self']={object=player,cell=cell}
local sp=dofile(dir..'speaker.lua')
local events={}
function player:sendEvent(k,d)
    if k=='ProjectHarnessCheck' then events[#events+1]=d else sp.eventHandlers[k](d) end
end
function npc:sendEvent(k,d) react.eventHandlers[k](d) end
local function change(m)
    local old=mode
    mode=m
    sp.eventHandlers.UiModeChanged{oldMode=old,newMode=m,arg=m and npc}
end
local function tick()
    now=now+.25
    react.engineHandlers.onUpdate()
end
local function run(text)
    change('Dialogue'); cb(text); change(nil); tick();tick()
end
change('Dialogue')
assert(sections.ProjectHarnessSpeaker.current.facts.favor)
for _,bad in ipairs({'1 combat 0 100 1','2 taunt 6 50 3','3 taunt 1 101 3','4 theft 2 50 2 ../bad'}) do cb(bad) end
cb('10000000000000000001 taunt 5 100 1')
cb('10000000000000000001 taunt 5 100 1')
cb('10000000000000000002 admire -2 0 1')
assert(disposition==60)
change(nil);tick();tick();tick();tick()
assert(disposition==48 and fight.base==94 and #events==2)
run('5 theft 1 50 2 item_1')
assert(events[3].recordId=='item_1')
run('6 follow 1 80 50')
assert(current and current.target==player)
npc.position=pos(12);tick()
run('7 stop 1 100 1');tick()
assert(not current)
record.class='guard'
run('8 follow 3 100 1')
assert(not current)
current={type='Follow',target=player}
run('9 stop 1 100 1')
assert(current)
change('Dialogue')
local stale=cb
cb('10 admire 5 100 1')
npc.cell={}
change(nil)
npc.cell=cell
change('Dialogue')
stale('11 taunt 5 100 1')
change(nil)
tick();tick()
assert(disposition==48 and #events==7)
print('Approach checks passed')
