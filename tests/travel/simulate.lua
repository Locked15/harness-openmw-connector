-- Simulate engine bindings. No client, data files, or input devices required.
local phase = arg[1] or 'success'
local scenario = (phase=='cancel' or phase=='poor') and phase or 'travel'
package.loaded['scripts.harness_travel.mode'] = scenario
local base = arg[0]:match('^(.*[/\\])') or './'
local function vec(x, y, z)
    local function add(a,b) return vec(a.x+b.x,a.y+b.y,a.z+b.z) end
    local function sub(a,b) return vec(a.x-b.x,a.y-b.y,a.z-b.z) end
    return setmetatable({x=x,y=y,z=z,length=function(v) return math.sqrt(v.x^2+v.y^2+v.z^2) end},
        {__add=add,__sub=sub})
end
local origin = {isExterior=true, name='Seyda Neen', gridX=-2, gridY=-9}
local destination = {isExterior=true, name='Balmora', gridX=-3, gridY=-3}
local actor = {recordId='darvame hleran', position=vec(-10000,-70000,900), cell=origin, enabled=true}
local player = {cell=origin, position=vec(-12000,-71000,850)}
local inv = {gold=scenario=='travel' and 17 or 0}
local clock, mode, quits, moves, grants = 0, nil, 0, 0, 0
local observe
function inv:countOf(id) assert(id=='gold_001') return self.gold end
function actor:isValid() return true end
function player:isValid() return true end
function player:teleport(cell, pos, options)
    assert(cell==origin and options.onGround)
    moves=moves+1
    self.position=pos
end
function player:sendEvent(kind,data) observe.eventHandlers[kind](data) end
package.loaded['openmw.core'] = {
    getRealTime=function() return clock end,
    isWorldPaused=function() return mode~=nil end,
    quit=function() quits=quits+1 end,
}
package.loaded['openmw.util'] = {vector3=vec}
package.loaded['openmw.self'] = setmetatable({object=player},{__index=player})
package.loaded['openmw.world'] = {
    players={player}, activeActors={actor, player},
    getCellById=function(id) assert(id=='end') return destination end,
    createObject=function(id, amount)
        assert(id=='gold_001' and amount==1000)
        return {moveInto=function(_,bag) grants=grants+1 bag.gold=bag.gold+amount end}
    end,
}
package.loaded['openmw.types'] = {
    Actor={isDead=function() return false end,inventory=function(obj) assert(obj==player) return inv end},
    NPC={record=function(obj)
        assert(obj==actor)
        return {servicesOffered={Travel=true},
                travelDestinations={{cellId='end',position=vec(-19000,-19000,500)}}}
    end},
}
package.loaded['openmw.interfaces'] = {UI={
    getMode=function() return mode end,
    setMode=function(name, opts)
        assert(clock>=4 and name=='Dialogue' and not mode and opts.target==actor)
        mode=name
    end,
}}
local setup = dofile(base..'scripts/harness_travel/setup.lua').engineHandlers
observe = dofile(base..'scripts/harness_travel/observe.lua')
local function transition(nextMode, target)
    local old=mode
    mode=nextMode
    local ui=package.loaded['openmw.interfaces'].UI
    ui.modes=mode=='Travel' and {'Dialogue','Travel'} or {mode}
    observe.eventHandlers.UiModeChanged({oldMode=old,newMode=mode,arg=target})
end
function actor:activateBy(who)
    assert(who.object==player and not mode)
    transition('Dialogue',actor)
end
local function frame(t)
    clock=t
    if not mode then setup.onUpdate(0.01) end
    observe.engineHandlers.onFrame(mode and 0 or 0.01)
end

-- Loading a save must never arm the fixture.
setup.onLoad({})
observe.engineHandlers.onLoad({})
frame(0)
assert(not mode and moves==0 and grants==0 and quits==0)
setup.onNewGame()
if phase=='wrong' then
    player.cell=destination
    frame(0.1)
    assert(quits==1 and moves==0 and grants==0)
    return
end
frame(0.1)
frame(3.9)
assert(not mode and moves==1 and grants==(scenario=='poor' and 0 or 1))
frame(4.1)
frame(4.2)
assert(mode=='Dialogue')
if phase=='timeout' then
    frame(91)
    assert(quits==1)
    return
end
-- Replace the native client click and the engine's travel action.
print('[DRAFT_INPUT] preview_inserted')
print('[DRAFT_INPUT] edit_preserved')
print('[DRAFT_INPUT] changed_intent')
print('[DRAFT_INPUT] click_inserted')
print('[HARNESS_TRAVEL] question=sent')
if scenario~='travel' then
    transition('Travel',actor)
    frame(4.3)
    print('[HARNESS_TRAVEL] offer destination=Balmora price=24 enabled='..(scenario=='poor' and '0' or '1'))
    transition('Dialogue',nil)
    frame(4.4)
    if scenario=='poor' then
        frame(5)
        assert(quits==1 and moves==1 and grants==0 and inv.gold==0 and mode=='Dialogue')
        return
    end
    frame(5.3)
    print('[HARNESS_TRAVEL] retry=sent')
    transition('Travel',actor)
    frame(5.4)
end
print('[HARNESS_TRAVEL] destination=Balmora')
print('[HARNESS_TRAVEL] price=24')
mode=nil
player.position=vec(-18999,-19000,475)
player.cell=destination
inv.gold=inv.gold-24
frame(6)
frame(6.5)
assert(quits==1 and moves==1 and grants==1)
