-- Isolate the route coordinator from OpenMW. Actual locomotion, combat and
-- MyGUI input must be verified by the separate, single-session fixture.
package.path='tests/tavern/?.lua;'..package.path
package.loaded['scripts.harness_tavern.mode']='route'
local actors,pending,now,fine,quit={},nil,0,40,false
local pos=setmetatable({z=0},{__sub=function() return {length=function() return 1 end} end})
local function cell(name)
    return {name=name,id=name,doors={},people={},getAll=function(c,t)
        return t==package.loaded['openmw.types'].Door and c.doors or c.people
    end}
end
local city=cell('Balmora')
city.isExterior=true
local function character(c,name)
    local p={id=name,cell=c,position=pos,isValid=function() return true end,enabled=true}
    actors[#actors+1],c.people[#c.people+1]=p,p
    return p
end
local player
local function link(a,b)
    a.doors[#a.doors+1]={id=a.name..b.name,position=pos,enabled=true,cell=a,to=b,
        isValid=function() return true end,activateBy=function(self,p)
            assert(self.cell==p.cell and p==player)
            p.cell=self.to
        end}
end
local function inside(name)
    local c=cell('Balmora, '..name)
    link(c,city)
    link(city,c)
    return c
end
local inn=inside('Eight Plates')
local scene={bounty=40}
player=character(inn,'player')
for _,name in ipairs({'target','front','back','blocked'}) do scene[name]=character(inn,name) end
scene.absent=character(inside('Guild of Fighters'),'absent')
for _,name in ipairs({'Guild of Mages',"A's House","B's House"}) do character(inside(name),name) end
function player:sendEvent(key,d)
    assert(not pending and key=='TavernWalk' and self.cell==d.goal.cell)
    pending=d
end
package.loaded['openmw.world']={players={player},activeActors=actors}
package.loaded['openmw.core']={getRealTime=function() return now end,quit=function() quit=true end,
    isWorldPaused=function() return false end}
package.loaded['openmw.types']={
    Door={isTeleport=function() return true end,objectIsInstance=function(d)return d.to~=nil end,
        destCell=function(o) return o.to end},
    NPC={objectIsInstance=function() return true end,record=function(o) return {name=o.id} end},
    Actor={isDead=function() return false end},
    Player={getCrimeLevel=function()return fine end,setCrimeLevel=function(_,n) fine=n end},
    Lockable={isLocked=function() return false end,getTrapSpell=function() end}}
local route=require('scripts.harness_tavern.route')
local eh,ev=route.engineHandlers,route.eventHandlers
eh.onNewGame()
ev.TavernReady(scene)
local speakers={}
for i=1,130 do
    now=i
    eh.onUpdate()
    if pending then
        local task=pending
        pending=nil
        if task.verb=='ask' then
            speakers[#speakers+1]=task.role
            if task.role=='revisit' then assert(fine==40 and task.goal==scene.front) end
        end
        if player.cell==city then assert(fine==0) end
        ev.TavernReached(task)
    end
    if quit then break end
end
assert(quit and fine==40 and player.cell==inn)
assert(table.concat(speakers,',')=='target,front,back,blocked,absent,resident,resident,resident,revisit')
print('Continuous tavern route coordinator passed')

-- Distances sampled while the test walker was stuck at a narrow passage.
local progress=require('scripts.harness_tavern.progress')()
local function sample(x)
    return setmetatable({x=x},{__sub=function(a,b)
        return {length=function() return math.abs(a.x-b.x) end}
    end})
end
assert(progress(0,sample(483))==nil)
assert(progress(2,sample(477))==-1)
assert(progress(2.4,sample(499))==-1)
assert(progress(3,sample(510))==nil)
assert(progress(5,sample(519))==1)
assert(progress(6,sample(523))==nil)
assert(progress(8,sample(312))==nil)
