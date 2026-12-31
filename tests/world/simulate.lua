-- Standalone fake engine for offline tests. Not registered in the test manifest.
local mode, case = assert(arg[1]), arg[2] or 'hit'
local base = arg[0]:match('^(.*[/\\])') or './'
local function vec(x,y,z)
    return setmetatable({x=x,y=y,z=z,length=function(v) return math.sqrt(v.x^2+v.y^2+v.z^2) end},
        {__add=function(a,b) return vec(a.x+b.x,a.y+b.y,a.z+b.z) end,
         __sub=function(a,b) return vec(a.x-b.x,a.y-b.y,a.z-b.z) end})
end
local cell = {name='Balmora, Meldor: Armorer',isExterior=false}
local clock, ui, quits, setupCalls = 0, nil, 0, 0
local smith = {id='0x0000a2f8',recordId='meldor',cell=cell,position=vec(227,159,8),enabled=true}
local player = {cell=cell}
local record = mode=='throw' and 'misc_com_wood_cup_01' or 'iron war axe'
local item = {id='@0x5', recordId=record,count=1,owner={}}
local nearby, observe, bag = {items={}}, nil, {}
function cell:getAll() return nearby.items end
function smith:isValid() return true end
function player:isValid() return true end
function item:isValid() return true end
function item:teleport(where,pos,options)
    assert(clock==1 and where==cell and options.onGround)
    self.position, self.cell, self.enabled=pos, where, true
    nearby.items={self}
    setupCalls=setupCalls+1
end
function player:teleport(where,pos,options)
    assert(clock==1 and where==cell and options.onGround and options.rotation==math.pi)
    self.position=pos
    setupCalls=setupCalls+1
end
function player:sendEvent(event,data) observe.eventHandlers[event](data) end
function bag:countOf(id)
    assert(id==record)
    return clock>=6 and mode~='throw' and 1 or 0
end
package.loaded['scripts.harness_world.mode']=mode
package.loaded['openmw.nearby']=nearby
package.loaded['openmw.util']={vector3=vec,transform={rotateZ=function(r) return r end}}
package.loaded['openmw.self']=setmetatable({object=player},{__index=player})
package.loaded['openmw.core']={
    getRealTime=function() return clock end,
    isWorldPaused=function() return ui~=nil end,
    quit=function() quits=quits+1 end,
}
package.loaded['openmw.interfaces']={UI={
    getMode=function() return ui end,
    setMode=function(name,data)
        assert(name=='Dialogue' and not ui and data.target==smith)
        ui=name
    end,
}}
package.loaded['openmw.world']={players={player},activeActors={player,smith},
    createObject=function(id,count)
        assert(clock==1 and id==record and count==1)
        setupCalls=setupCalls+1
        return item
    end,
}
package.loaded['openmw.types']={Actor={
    isDead=function() return false end,
    inventory=function(p) assert(p==player) return bag end,
    stats={dynamic={health=function(npc)
        assert(npc==smith)
        return {current=clock>=6 and mode~='take' and case=='hit' and 35 or 40}
    end}},
}}

local setup=dofile(base..'scripts/harness_world/setup.lua').engineHandlers
observe=dofile(base..'scripts/harness_world/observe.lua')
local function frame(t)
    clock=t
    if not ui then setup.onUpdate(0.01) end
    observe.engineHandlers.onFrame(0.01)
end
setup.onLoad({})
observe.engineHandlers.onLoad({})
frame(0)
assert(not ui and quits==0 and setupCalls==0)
if case=='wrong_cell' then cell.name='Other' end
setup.onNewGame()
frame(1)
if case=='wrong_cell' then
    assert(quits==1 and setupCalls==0)
    return
end
frame(4.5)
frame(5)
assert(ui=='Dialogue' and setupCalls==3 and quits==0)
if case=='timeout' then
    frame(91)
    assert(quits==1)
    return
end
-- Simulated C++ markers and read-only snapshots, never native game bindings.
print('[WORLD_INPUT] insult=sent')
print('[WORLD_INPUT] disposition=50,40')
print('[WORLD_INPUT] action=sent')
print('[WORLD_INPUT] confirmed=yes')
ui=nil
if mode=='throw' then
    nearby.items={{isValid=item.isValid,enabled=true,id=case=='swapped' and '@0x6' or item.id,
        owner={},cell=cell,recordId=record,count=1,position=vec(227,199,8)}}
else
    nearby.items={}
end
frame(6)
frame(8.1)
assert(quits==1 and setupCalls==3)
