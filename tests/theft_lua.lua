-- Test the shipped PLAYER script with synthetic observations. Only the fake
-- engine below may change inventory, ownership, or the actor's crime level.
package.path='openmw/project-harness/?.lua;'..package.path
local mt={}
local function v(x,y,z) return setmetatable({x=x,y=y,z=z},mt) end
mt.__add=function(a,b)return v(a.x+b.x,a.y+b.y,a.z+b.z)end
mt.__sub=function(a,b)return v(a.x-b.x,a.y-b.y,a.z-b.z)end
mt.__mul=function(a,n)return v(a.x*n,a.y*n,a.z*n)end
mt.__index={length=function(a)return math.sqrt(a.x^2+a.y^2+a.z^2) end}
local function yes()return true end
local function no()return false end
local self,owner,item,items,result,calls,clock,mode,paused,blocked,occluded,enabled,history
local inventory,bounty,record,check,frame,changed,load,run,ready
local bind,focus,fieldEnabled,cursor
local serial=0
local function object(id)
    serial=serial+1
    return {cell='room',recordId=id,id='id'..serial,position=v(0,0,-40),count=1,
        owner={recordId='owner'},enabled=true,isValid=yes,
        activateBy=function(obj,who)
            assert(obj==item and who==self and not mode and not paused)
            calls=calls+1
        end}
end

local function setup()
    calls,clock,mode,paused,blocked,occluded,enabled=0,0,nil,false,false,false,true
    inventory,bounty,result,ready=2,6,nil,true
    record='ingred_bread_01'
    owner,item=object('owner'),object(record)
    focus,fieldEnabled,cursor=owner,true,false
    items={item}
    self={object=object('player'),position=v(0,0,0),isActive=yes,cell='room'}
    function self.object:sendEvent(kind,data)
        assert(kind=='ProjectHarnessTheftResult')
        assert(not result,'repeated result')
        result=data
    end
    history={}
    local p=package.loaded
    p['openmw.core']={getRealTime=function()return clock end,isWorldPaused=function()return paused end}
    p['openmw.ui']={getCursorVisible=function()return cursor end}
    p['openmw.self']=self
    p['openmw.util']={vector3=v,vector2=v}
    p['openmw.camera']={getFocusRay=function()return {hitObject=focus}end,
        getPosition=function()return self.position end,
        getViewTransform=function()return {apply=function(_,x)return x end} end,
        viewportToWorldVector=function()return v(1,-1,-1)end}
    p['openmw.types']={
        Actor={isDead=function(obj)return obj.dead end,canMove=function()return ready end,
            getKnockedDown=no,getStance=function()return 0 end,STANCE={Nothing=0},
            inventory=function(who)
                assert(who==self.object)
                return {countOf=function(_,id)assert(id==record);return inventory end}
            end},
        NPC={objectIsInstance=function(obj)return obj==owner end,isWerewolf=no},
        Ingredient={objectIsInstance=yes,record=function(o)return o end},
        Player={objectIsInstance=function(obj)return obj==self.object end,
            getControlSwitch=yes,CONTROL_SWITCH={Controls=1},getCrimeLevel=function()return bounty end},
    }
    p['openmw.interfaces']={UI={getMode=function()return mode end}}
    p['openmw.nearby']={items=items,castRay=function()return {hit=blocked}end,
        castRenderingRay=function()return {hit=true,hitObject=occluded and owner or item} end}
    local processed={}
    p['openmw.storage']={LIFE_TIME={GameSession=1},playerSection=function(name)
        if name=='ProjectHarnessTheftIds' then
            return {get=function(_,id)return processed[id]end,set=function(_,id,value)processed[id]=value end,
                setLifeTime=function(_,lifetime)assert(lifetime==1)end}
        end
        if name=='ProjectHarnessResultIds' then return {get=function(_,id)return history[id]end} end
        assert(name=='SettingsProjectHarnessDialogue')
        return {get=function(_,key)
            if key=='witnesses' then return true end
            if key=='field_enabled' then return fieldEnabled end
            assert(key=='enabled');return enabled
        end}
    end}
    p['scripts.project_harness.perception']={snapshot=function(player,focus,verb)
        assert(calls==0 and player==self.object and focus==item and verb=='take')
        return {{actor=owner,sense='seen'}}
    end}
    p['scripts.project_harness.checks']=nil
    local mod=dofile('openmw/project-harness/scripts/project_harness/theft.lua')
    check=mod.eventHandlers.ProjectHarnessCheck
    bind=mod.eventHandlers.ProjectHarnessFieldBind
    frame=mod.engineHandlers.onFrame
    changed=mod.eventHandlers.UiModeChanged
    load=mod.engineHandlers.onLoad
    run=require('scripts.project_harness.checks').parse('11 theft 1 65 35 '..record)
    run.actor=owner
    history[run.id]=true
end

local function open()
    mode='Dialogue'
    changed({newMode=mode,arg=owner})
end
local function close()
    mode=nil
    changed({oldMode='Dialogue'})
end
local function request()
    open()
    close()
    check(run)
    frame()
end
local function denied(status)
    assert(result and result.status==(status or 'refused') and not result.executed)
    assert(calls==0 and inventory==2 and bounty==6)
end

-- Ordinary dialogue, mere hover and submenu transitions must not arm a take.
setup(); open(); close(); frame(); assert(calls==0 and not result)
setup(); check(run); frame(); denied()
setup(); open(); check(run); frame(); denied()
setup(); open(); changed({oldMode='Dialogue',newMode='Travel'}); close(); check(run); denied()
setup(); open(); close(); load(); check(run); denied()
setup(); open(); close(); check(run); self.cell='other'; frame(); denied()
setup(); open(); close(); check(run); clock=1; frame(); denied()
setup(); open(); close(); check(run); load(); frame(); assert(calls==0 and not result)
setup(); open(); close(); check(run); paused=true; frame(); assert(calls==0)
clock=1; paused=false; frame(); denied()
setup(); open(); close(); check(run); paused=true; frame(); assert(calls==0)
clock=0.1; paused=false; frame(); check(run); frame(); assert(calls==1 and not result)
item.count=0; inventory=inventory+1; frame(); assert(result.executed)
setup(); item.activateBy=function()calls=calls+1; error('engine unavailable')end
request();frame();assert(result.status=='unverified' and not result.executed and calls==1)
setup(); open(); close(); check(run); mode='Inventory'; frame(); denied()

for _,alter in ipairs({
    function()run.roll=99 end, function()run.success=false end, function()run.grade=6 end,
    function()run.roll=0 end, function()run.chance=101 end, function()run.grade=1.5 end,
    function()run.actor=object('owner')end,function()run.recordId='gold_001'end,
    function()history[run.id]=nil end,function()enabled=false end,function()ready=false end,
    function()item.owner.recordId='other'end,function()item.owner.factionId='f'end,
    function()item.globalVariable='permission'end,function()item.mwscript='quest'end,
    function()item.count=2 end,function()owner.dead=true end,
    function()owner.position.z=-280 end,
}) do setup();alter();request();denied() end
for _,alter in ipairs({
    function()blocked=true end,function()occluded=true end,function()item.position.z=30 end,
    function()item.position.x=100 end,function()item.position.z=-190 end,
    function()item.cell='different'end,function()item.parentContainer=owner end,
    function()item.enabled=false end,
})do setup();alter();request();denied('missing')end
setup();items[2]=object(record);request();denied('ambiguous')
setup();open();items[1]=object(record);close();check(run);frame();denied()
setup();open();items[2]=object(record);close();check(run);frame();denied('ambiguous')

-- A delayed transition is observed exactly once, with and without a bounty.
for _,fine in ipairs({0,5})do
    setup();request()
    assert(calls==1 and not result)
    inventory=inventory+1
    frame();assert(not result)
    item.count=0
    bounty=bounty+fine
    frame();frame()
    assert(result.executed and result.status=='taken' and result.inventoryDelta==1)
    assert(result.observers[1].actor==owner and result.observers[1].sense=='seen')
    assert(result.removed and result.itemId==item.id and result.recordId==record)
    assert(result.crimeBefore==6 and result.crimeAfter==6+fine)
    result=nil;check(run);frame()
    assert(calls==1 and not result)
    load(); item.count=1; request()
    assert(calls==1 and not result)
end
-- Veto, partial effects and inconsistent evidence must never cause a retry.
for _,effect in ipairs({
    function()end, function()item.count=0 end,function()inventory=3 end,
    function()item.count=0;inventory=4 end, function()item.enabled=false;inventory=3 end,
    function()self.cell='different' end,
}) do
    setup();request();effect();clock=3;frame();frame()
    assert(calls==1 and result.status=='unverified' and not result.executed and not result.observers)
end
print('Player activation and independent transfer checks OK')

local function arm(serial)
    run.fieldSerial=serial or 17
    bind({actor=owner,serial=run.fieldSerial,issued=clock})
end
setup();arm();clock=7;check(run);frame()
assert(calls==1 and not result)
item.count=0;inventory=3;frame()
assert(result.executed and result.removed and result.inventoryDelta==1)
result=nil;run.id='12';history['12']=true;arm();check(run);frame()
assert(calls==1 and result.status=='refused')
for _,change in ipairs({
    function()run.actor=object('owner')end,
    function()run.fieldSerial=nil end,
    function()run.fieldSerial=18 end,
    function()run.success=false end,
    function()clock=8 end,
    function()clock=-1 end,
    function()paused=true end,
    function()mode='Journal'end,
    function()cursor=true end,
    function()self.cell='other'end,
    function()owner.dead=true end,
    function()focus=object('owner')end,
    function()focus=nil;frame();focus=owner end,
    function()enabled=false end,
    function()fieldEnabled=false end,
    function()history[run.id]=nil end,
    function()items[1]=object(record)end,
    function()arm(18);run.fieldSerial=17 end,
    function()changed({newMode='Inventory'})end,
    function()load()end,
}) do
    setup();arm();change();check(run);frame();denied()
end
setup();arm();check(run);focus=nil;frame();denied()
setup();arm();check(run);changed({oldMode='Journal'});frame();denied()
setup();arm();check(run);clock=8;frame();denied()
setup();items[1]=nil;arm();items[1]=item;check(run);frame();denied('missing')
setup();items[2]=object(record);arm();items[2]=nil;check(run);frame();denied('ambiguous')
setup();item.owner.recordId='other';arm();item.owner.recordId='owner';check(run);frame();denied('missing')
setup();arm();run.fieldSerial=19;check(run);denied()
result=nil;run.id='12';history[run.id]=true;run.fieldSerial=17;check(run);frame()
assert(calls==1)
setup();fieldEnabled=false;request();assert(calls==1)
print('Field theft bindings passed')
