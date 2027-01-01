-- Simulate only the engine boundary. No game, player input, data files or network.
package.path='openmw/project-harness/?.lua;'..package.path
local source='openmw/project-harness/scripts/project_harness/strike.lua'
local function vec(x,y,z)
    return setmetatable({x=x,y=y,z=z,length=function() return math.sqrt(x*x+y*y+z*z) end},{
        __add=function(a,b) return vec(a.x+b.x,a.y+b.y,a.z+b.z) end,
        __sub=function(a,b) return vec(a.x-b.x,a.y-b.y,a.z-b.z) end,
        __mul=function(a,n) return vec(a.x*n,a.y*n,a.z*n) end,
    })
end

local function setup()
    local cell={isExterior=false}
    local function object(x)
        return {enabled=true,cell=cell,position=vec(x,0,0),isValid=function() return true end}
    end
    local player,target,axe=object(0),object(94),object(65)
    local s={player=player,target=target,axe=axe,focus=target,visible=true,uses=0,activations=0,
        now=0,stance=0,hp=50,bounty=0,inventory=0,swings=0,releases=0,results={}}
    local record={type=1,reach=1}
    s.record=record
    axe.count,axe.recordId,axe.owner=1,'iron war axe',{}
    function axe:getBoundingBox() return {center=vec(60,0,-10),halfSize=vec(3,3,3)} end
    local bag={
        countOf=function(_,id) assert(id==axe.recordId); return s.inventory end,
        find=function(_,id) assert(id==axe.recordId); return s.held end,
    }
    function axe:activateBy(who)
        assert(who.object==player)
        s.activations=s.activations+1
        if s.veto then return end
        s.inventory=1
        s.held=object(0)
        s.held.recordId,s.held.count,s.held.cell,s.held.parentContainer=axe.recordId,1,nil,player
        if not s.duplicate then self.cell,self.count=nil,0 end
    end

    local controls={movement=0,sideMovement=0,jump=false}
    setmetatable(controls,{
        __index=function(_,k) assert(k=='use'); return s.use or 0 end,
        __newindex=function(_,k,v)
            assert(k=='use')
            if v==1 and s.use~=1 then s.swings=s.swings+1 end
            if v==0 then s.releases=s.releases+1 end
            s.use=v
        end,
    })
    local self=setmetatable({object=player,controls=controls,isActive=function() return true end,
        ATTACK_TYPE={NoAttack=0,Chop=1}},{__index=player})
    local npc=setmetatable({object=target},{__index=target})
    local actor={
        EQUIPMENT_SLOT={CarriedRight=1,CarriedLeft=2}, STANCE={Nothing=0,Weapon=1,Spell=2},
        canMove=function() return true end,isOnGround=function() return true end,
        isSwimming=function() return false end,isDead=function(o) return o.dead end,
        getStance=function() return s.stance end,
        setStance=function(who,v) assert(who==self); s.stance=v end,
        getCurrentSpeed=function() return 0 end,getRunSpeed=function() return 200 end,
        getPathfindingAgentBounds=function() return {halfExtents=vec(30,30,60)} end,
        getEquipment=function(o,slot)
            if o==target then return {{armor=true},{armor=true},{}} end
            if slot==1 then return s.equipped end
        end,
        inventory=function(o) assert(o==player); return bag end,
        stats={dynamic={health=function(o) assert(o==target); return {current=s.hp} end}},
    }
    local core={
        getRealTime=function() return s.now end,isWorldPaused=function() return s.paused end,
        getGMST=function(k) assert(k=='fCombatDistance'); return 128 end,
        sendGlobalEvent=function(k,d)
            assert(k=='UseItem' and d.actor==player and d.object==s.held and not d.force)
            s.uses=s.uses+1
            if not s.vetoUse then s.equipped=d.object end
        end,
    }
    local types={
        Actor=actor,
        Player={objectIsInstance=function(o) return o==player end,CONTROL_SWITCH={Controls=1,Fighting=2},
            getControlSwitch=function() return not s.locked end,getCrimeLevel=function() return s.bounty end},
        NPC={objectIsInstance=function(o) return o==target end,isWerewolf=function() return false end},
        Weapon={TYPE={AxeOneHand=1,AxeTwoHand=2},objectIsInstance=function() return true end,
            record=function() return record end},
        Item={itemData=function() return {condition=90} end,isRestocking=function() return false end},
        Armor={objectIsInstance=function(p) return p.armor end},
    }
    local nearby={
        actors={player,target},items={axe},
        castRenderingRay=function() return {hit=s.visible,hitObject=s.visible and axe} end,
    }
    -- Physics sees clear space to the axe, the actor on the longer center ray.
    nearby.castRay=function(_,to)
        if to.x<120 then return {hit=false} end
        return {hit=true,hitObject=s.focus}
    end
    local camera={
        getFocusRay=function()return {hitObject=s.focus}end,
        getMode=function() return 1 end, MODE={FirstPerson=1},
        getPosition=function() return vec(0,0,0) end,
        viewportToWorldVector=function(p) return p.x==1 and vec(1,1,-1) or vec(1,0,0) end,
        getViewTransform=function() return {apply=function(_,v)
            if v.x==1 then return v end
            return vec(0,0,-1)
        end} end,
    }
    local attempts={}
    s.attempts=attempts
    local storage={LIFE_TIME={GameSession=1},playerSection=function(k)
        if k=='ProjectHarnessStrikeIds' then
            return {setLifeTime=function() end,get=function(_,key) return attempts[key] end,
                set=function(_,key,v) attempts[key]=v end}
        end
        return {get=function(_,key)
            if key=='field_enabled' then return not s.fieldDisabled end
            return not s.disabled
        end}
    end}
    for k,v in pairs({core=core,types=types,nearby=nearby,camera=camera,storage=storage,
        interfaces={UI={getMode=function() return s.menu end}},
        util={vector2=vec,vector3=vec},input={getBooleanActionValue=function() return s.manual end}}) do
        package.loaded['openmw.'..k]=v
    end
    package.loaded['openmw.ui']={getCursorVisible=function()return s.cursor end}
    package.loaded['openmw.self']=npc
    local victim=dofile(source)
    package.loaded['openmw.self']=self
    package.loaded['scripts.project_harness.checks']=nil
    local listener=dofile(source)
    function target:sendEvent(k,d)
        assert(k=='ProjectHarnessStrikeObserve')
        if not s.noMonitor then victim.eventHandlers[k](d) end
    end
    function player:sendEvent(k,d)
        if k=='ProjectHarnessContact' then
            assert(d.target==target and d.at==s.now)
            s.contacts=(s.contacts or 0)+1
        elseif k=='ProjectHarnessStrikeResult' then
            s.results[#s.results+1]=d
        else
            listener.eventHandlers[k](d)
        end
    end
    s.event={id='12345678901234567890',verb='strike',actor=target,recordId='axe',
        success=true,chance=65,roll=65,grade=2}
    s.nearby,s.object,s.listener=nearby,object,listener
    function s:check()
        listener.eventHandlers.UiModeChanged({newMode='Dialogue',arg=target})
        listener.eventHandlers.UiModeChanged({oldMode='Dialogue'})
        listener.eventHandlers.ProjectHarnessCheck(self.event)
    end
    function s:bind(serial)
        self.event.fieldSerial=serial or 17
        listener.eventHandlers.ProjectHarnessFieldBind({serial=self.event.fieldSerial,issued=self.now,actor=target})
    end
    function s:result()
        listener.eventHandlers.ProjectHarnessCheck(self.event)
    end
    function s:tick(n)
        for _=1,n do
            self.now=self.now+0.1
            listener.engineHandlers.onFrame(0.1)
        end
    end
    function s:hit(success,weapon)
        victim.eventHandlers.Hit({attacker=player,sourceType='melee',weapon=weapon or self.held,successful=success})
    end
    return s
end

for _,status in ipairs({'hit','miss','contact','unverified'}) do
    local s=setup()
    s.nearby.actors[3]=s.object(2000)
    s:check()
    s:tick(22)
    assert(s.activations==1 and s.uses==1 and s.swings==1 and s.releases==1)
    assert(s.inventory==1 and s.stance==1 and #s.results==0)
    s:hit(true,{})
    if status~='unverified' then s:hit(status~='miss') end
    if status=='hit' or status=='unverified' then s.hp,s.bounty=42,40 end
    s:tick(31)
    local r=s.results[1]
    assert(r.status==status and r.attempted and r.picked and r.armorPieces==2)
    if status=='hit' then assert(r.hpAfter==42 and r.hpBefore==50 and r.crimeAfter==40) end
    s:check()
    s:tick(50)
    assert(#s.results==1 and s.swings==1 and s.activations==1)
end

for _,change in ipairs({
    function(s) s.nearby.actors[3]=s.object(250) end,
    function(s) s.nearby.items={} end,
    function(s) s.nearby.items[2]=s.object(75) end,
    function(s) s.event.actor=s.object(95) end,
    function(s) s.axe.owner.recordId='meldor' end,
    function(s) s.axe.owner.factionId='faction' end,
    function(s) s.record.mwscript='quest' end,
    function(s) s.record.enchant='enchantment' end,
    function(s) s.event.recordId='sword' end,
    function(s) s.event.roll=66 end,
    function(s) s.event.success=false end,
    function(s) s.target.dead=true end,
    function(s) s.target.cell={} end,
    function(s) s.target.cell.isExterior=true end,
    function(s) s.target.position=s.object(200).position end,
    function(s) s.focus=nil end,
    function(s) s.manual=true end,
    function(s) s.disabled=true end,
    function(s) s.locked=true end,
    function(s) s.visible=false end,
    function(s) s.inventory=1 end,
    function(s) s.equipped={} end,
}) do
    local s=setup()
    change(s)
    s:check()
    s:tick(50)
    assert(s.activations==0 and s.uses==0 and s.swings==0 and #s.results==1)
    assert(s.results[1].status~='unavailable')
end

for _,mode in ipairs({'duplicate','veto','vetoUse','noMonitor'}) do
    local s=setup()
    s[mode]=true
    s:check()
    s:tick(50)
    assert(s.activations==1 and s.swings==0 and s.hp==50 and s.bounty==0)
    assert(s.results[1].status=='timeout')
end

local s=setup()
s:check()
s:tick(1)
s.focus=nil
s:tick(1)
assert(s.results[1].picked and not s.results[1].attempted and s.uses==0)
s=setup()
s.paused=true
s:check()
s:tick(2)
assert(s.activations==0)
s.paused=false
s:tick(2)
assert(s.activations==1)
s=setup()
s:check()
s:tick(14)
assert(s.swings==1 and s.releases==0)
s.nearby.actors[3]=s.object(150)
s:tick(8)
assert(s.results[1].status=='unsafe_reach' and s.stance==0 and not s.results[1].attempted)
s=setup()
s:check()
s.listener.engineHandlers.onLoad()
s:tick(50)
assert(s.activations==0 and s.swings==0)
print('Strike checks passed')

local h=setup()
h:bind();h.now=2;h:result();h:tick(22);h:hit(true);h.hp=43;h:tick(4)
assert(h.results[1].status=='hit' and h.swings==1 and h.activations==1)
h.event.id='2';h:bind();h:result();h:tick(1)
assert(h.results[2].status=='refused' and h.activations==1)

for _,change in ipairs({
    function(t)t.focus=nil end,
    function(t)t.focus=nil;t:tick(1);t.focus=t.target end,
    function(t)t.fieldDisabled=true end,
    function(t)t.disabled=true end,
    function(t)t.now=8 end,
    function(t)t.now=-1 end,
    function(t)t.paused=true end,
    function(t)t.menu='Interface' end,
    function(t)t.cursor=true end,
    function(t)t.target.position=t.object(230).position end,
    function(t)t.target.enabled=false end,
    function(t)t.event.fieldSerial=nil end,
    function(t)t.event.fieldSerial=18 end,
    function(t)t.event.actor=t.object(95) end,
    function(t)t.listener.eventHandlers.UiModeChanged({newMode='Inventory'})end,
    function(t)t.listener.engineHandlers.onLoad() end,
    function(t)t.nearby.items[1]=setmetatable({},{__index=t.axe}) end,
    function(t)t.axe.recordId='altered axe' end,
    function(t)t:bind(18);t.event.fieldSerial=17 end,
}) do
    local t=setup()
    t:bind();change(t);t:result();t:tick(30)
    assert(t.activations==0 and t.uses==0 and t.swings==0 and #t.results==1)
end
local t=setup()
t.nearby.items={};t:bind();t.nearby.items={t.axe};t:result();t:tick(2)
assert(t.activations==0)
t=setup();t:bind();t:result();t.listener.eventHandlers.UiModeChanged({oldMode='Journal'});t:tick(2)
assert(t.activations==0)
t=setup();t:bind();t:result();t:tick(14);t.fieldDisabled=true;t:tick(2)
assert(t.results[1].status=='interrupted' and not t.results[1].attempted and t.stance==0)
t=setup();t:bind();t.event.fieldSerial=19;t:result()
t.event.id='3';t.event.fieldSerial=17;t:result();t:tick(2)
assert(t.activations==1)
t=setup();t.fieldDisabled=true;t:check();t:tick(2)
assert(t.activations==1)
print('Field strike bindings passed')
