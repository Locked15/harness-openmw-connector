-- Isolated PLAYER script. No activation, combat, storage, UI, or engine calls.
package.path = 'openmw/project-harness/?.lua;' .. package.path
local Vector = {}
Vector.__index = Vector
local function vec(x,y,z) return setmetatable({x=x,y=y,z=z}, Vector) end
function Vector.__add(a,b) return vec(a.x+b.x,a.y+b.y,a.z+b.z) end
function Vector.__sub(a,b) return vec(a.x-b.x,a.y-b.y,a.z-b.z) end
function Vector:dot(v) return self.x*v.x+self.y*v.y+self.z*v.z end
function Vector:length() return math.sqrt(self:dot(self)) end

local cell = {}
local function object(id,kind,x,y,forward)
    local obj = {
        id=id, recordId='common guard', kind=kind, cell=cell, enabled=true,
        position=vec(x,y,0), effects={}, facing=forward or 1,
        isValid=function(o) return not o.invalid end,
    }
    obj.rotation = {apply=function(_,axis)
        assert(axis.x==0 and axis.y==1 and axis.z==0)
        return vec(0,obj.facing,0)
    end}
    return obj
end
local player = object('player','player',0,0)
local target = object('victim','npc',70,55,-1)
local item = object('prop','item',70,55)
item.count=1
local self = {object=player,controls={sneak=false},isActive=function(s) return not s.inactive end}
local function is(kind) return function(obj) return obj.kind==kind end end
local types = {
    Player={objectIsInstance=is('player')},
    NPC={objectIsInstance=is('npc'), isWerewolf=function(o) return o.wolf end},
    Item={objectIsInstance=is('item')},
    Actor={
        isInActorsProcessingRange=function(o) return not o.dormant end,
        getKnockedDown=function(o) return o.down==true end,
        canMove=function(o) return not o.paralyzed end,
        isDead=function(o) return o.dead==true end,
        getPathfindingAgentBounds=function() return {halfExtents=vec(20,20,50)} end,
        activeEffects=function(o)
            return {getEffect=function(_,name)
                assert(name=='blind' or name=='chameleon' or name=='invisibility')
                return {magnitude=o.effects[name] or 0}
            end}
        end,
    },
}
local nearby = {}
local rays = 0
function nearby.castRay(origin,to,opts)
    rays=rays+1
    local actor=opts.ignore
    assert(actor~=player and actor.kind=='npc' and origin.x==actor.position.x
        and origin.y==actor.position.y and origin.z==85)
    if actor.fault then error('unavailable physics') end
    local subject
    if to.z==70 then subject=player
    elseif to.z==3 then subject=item
    else subject=target end
    assert(to.x==subject.position.x and to.y==subject.position.y)
    if actor.wall==subject then return {hit=true} end
    if actor.blocked==subject then return {hit=true,hitObject=object('other','npc',0,0)} end
    if subject==item then return {hit=false} end
    return {hit=true,hitObject=subject}
end
package.loaded['openmw.types']=types
package.loaded['openmw.util']={vector3=vec}
package.loaded['openmw.nearby']=nearby
package.loaded['openmw.self']=self
local perception=require('scripts.project_harness.perception')
local function expect(focus,verb,expected)
    rays=0
    local list=perception.snapshot(player,focus,verb)
    assert(#list==#expected,verb..': expected '..#expected..' got '..#list)
    for i,entry in ipairs(list) do
        assert(entry.actor==expected[i][1] and entry.sense==expected[i][2],verb..' witness '..i)
        for k in pairs(entry) do assert(k=='actor' or k=='sense') end
    end
end

local seen = object('a','npc',0,-210)
local glimpse = object('b','npc',70,-210)
glimpse.blocked=player
local away = object('c','npc',70,-90,-1)
local wall = object('d','npc',70,-210)
wall.wall=target
local blind = object('e','npc',70,-80)
blind.effects.blind=30
local far = object('f','npc',70,-900)
nearby.actors={player,target,seen,glimpse,away,wall,blind,far,seen}
expect(target,'hit',{{seen,'seen'},{glimpse,'glimpse'},{away,'heard'},{blind,'heard'}})
assert(rays==5)
-- One ray to the item and an independent ray to the player. A partial
-- view never identifies a person taking an item or creates a noise report.
nearby.actors={seen,glimpse,away,wall,blind,far}
wall.wall=item
expect(item,'take',{{seen,'seen'}})
assert(rays==5)
assert(perception.identifies(target,player))
assert(not perception.identifies(glimpse,player))
assert(not perception.identifies(away,player))
assert(not perception.identifies(blind,player))
assert(not perception.identifies(far,player))

nearby.actors={seen}
for _,effect in ipairs({'chameleon','invisibility'}) do
    player.effects[effect]=1
    expect(target,'hit',{{seen,'glimpse'}})
    expect(item,'take',{})
    assert(not perception.identifies(target,player))
    player.effects[effect]=nil
end
self.controls.sneak=true
expect(item,'take',{})
expect(target,'hit',{{seen,'glimpse'}})
assert(not perception.identifies(target,player))
self.controls.sneak=false
target.effects.invisibility=1
expect(target,'hit',{})
target.effects.invisibility=nil
player.wolf=true
expect(item,'take',{})
player.wolf=false
for _,field in ipairs({'down','dead','dormant','invalid','paralyzed'}) do
    seen[field]=true
    expect(target,'hit',{})
    assert(not perception.identifies(seen,player))
    seen[field]=nil
end
seen.enabled=false
expect(item,'take',{})
seen.enabled=true
seen.cell={}
expect(item,'take',{})
seen.cell=cell
seen.kind='creature'
expect(target,'hit',{})
seen.kind='npc'
item.parentContainer=player
expect(item,'take',{})
item.parentContainer=nil
item.count=0
expect(item,'take',{})
item.count=1
expect(item,'hit',{})
expect(target,'take',{})
expect(target,'other',{})
target.dead=true
expect(target,'hit',{})
target.dead=false
self.inactive=true
expect(target,'hit',{})
assert(not perception.identifies(target,player))
self.inactive=false
assert(not perception.identifies(target,seen))
assert(not perception.identifies(player,player))

-- A failed ray cannot create a sound report or expose a partial list.
nearby.actors={seen,glimpse}
glimpse.fault=true
expect(target,'hit',{})
assert(not perception.identifies(glimpse,player))
glimpse.fault=false
local crowd,expected={},{}
for i=1,200 do
    crowd[i]=object(tostring(i),'npc',0,-210)
    if i<=32 then expected[i]={crowd[i],'seen'} end
end
nearby.actors=crowd
expect(target,'hit',expected)
assert(rays==64)
for _,npc in ipairs(crowd) do npc.wall=target end
expect(target,'hit',{})
assert(rays==48)
for _,npc in ipairs(crowd) do npc.wall=nil; npc.position=vec(0,-500,0) end
expect(item,'take',{})
assert(rays==0)
print('Perception checks passed')
