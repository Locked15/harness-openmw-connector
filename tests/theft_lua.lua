-- Synthetic PLAYER observation. No activation or inventory writes are expected.
local result, calls, blocked, clock = nil,0,false,0
local mt={}
local function v(x,y,z) return setmetatable({x=x,y=y,z=z},mt) end
mt.__add=function(a,b)return v(a.x+b.x,a.y+b.y,a.z+b.z)end
mt.__sub=function(a,b)return v(a.x-b.x,a.y-b.y,a.z-b.z)end
mt.__index={length=function(a)return math.sqrt(a.x^2+a.y^2+a.z^2) end}
local function yes()return true end
local function no()return false end
local function object(id)
    return {cell='room',position=v(0,0,-40),count=1,enabled=true,recordId=id,isValid=yes,
        owner={recordId='owner'},activateBy=function()calls=calls+1 end}
end
local actor=object('owner')
local item=object('ingred_bread_01')
local self={object=object('player'),position=v(0,0,0),isActive=yes,cell='room'}
function self.object:sendEvent(kind,data)
    assert(kind=='ProjectHarnessTheftResult' and data.executed==false)
    result=data.status
end
local p=package.loaded
p['openmw.core']={getRealTime=function()return clock end,isWorldPaused=no}
p['openmw.self']=self
p['openmw.util']={vector3=v,vector2=v}
p['openmw.camera']={getPosition=function()return self.position end,
    getViewTransform=function()return {apply=function(_,x)return x end} end,
    viewportToWorldVector=function()return v(1,-1,-1)end}
p['openmw.types']={Actor={isDead=no,canMove=yes},NPC={objectIsInstance=yes,isWerewolf=no},
    Ingredient={objectIsInstance=yes,record=function(o)return o end}}
p['openmw.interfaces']={UI={getMode=function()return nil end}}
local items={item}
p['openmw.nearby']={items=items,castRay=function()return {hit=blocked}end,
    castRenderingRay=function(_,to)return {hit=true,hitObject=items[to.x==0 and 1 or 2]} end}
local mod=dofile('openmw/project-harness/scripts/project_harness/theft.lua')
local e={id='11',actor=actor,verb='theft',grade=1,chance=65,roll=35,success=true,recordId=item.recordId}
local function test(expect,delay)
    result=nil
    mod.eventHandlers.ProjectHarnessCheck(e)
    clock=clock+(delay or 0)
    mod.engineHandlers.onFrame()
    assert(result==expect and calls==0)
end
test('visible_only')
test('refused',1)
items[2]=object(e.recordId)
items[2].position.x=5
test('ambiguous')
items[2]=nil
blocked=true
test('missing')
blocked=false
item.position.z=30
test('missing')
item.position.z=-40
item.mwscript='quest'
test('refused')
item.mwscript=nil
item.owner.recordId='other'
test('refused')
e.roll=99
test('refused')
print('Read-only item observation OK')
