-- One requested melee attempt. Only the engine resolves contact, crime and damage.
local core = require('openmw.core')
local types = require('openmw.types')
local self = require('openmw.self')
local Actor = types.Actor
local right = Actor.EQUIPMENT_SLOT.CarriedRight

local function validId(id)
    return type(id)=='string' and #id<=20 and id:match('^[0-9]+$')
end

-- The victim observes the native Hit event without intercepting it. Never send Hit.
if not types.Player.objectIsInstance(self.object) then
    local watch
    local function observe(d)
        if not validId(d.id) or not d.player or not d.weapon or not d.player:isValid()
            or not types.Player.objectIsInstance(d.player) or self.cell~=d.player.cell
            or Actor.getEquipment(d.player,right)~=d.weapon then return end
        watch={id=d.id, player=d.player, weapon=d.weapon, expires=core.getRealTime()+4}
        d.player:sendEvent('ProjectHarnessStrikeReady',{id=d.id,actor=self.object})
    end
    local function notify(data)
        local player=data.attacker
        if data.sourceType=='melee' and data.successful==true and player and player:isValid()
            and types.Player.objectIsInstance(player) and self.cell==player.cell then
            player:sendEvent('ProjectHarnessContact',{target=self.object,at=core.getRealTime(),muted=data.muteSound==true})
        end
    end
    local function hit(data)
        pcall(notify,data)
        local w=watch
        if not w or core.getRealTime()>w.expires or data.sourceType~='melee'
            or data.attacker~=w.player or data.weapon~=w.weapon or type(data.successful)~='boolean' then return end
        watch=nil
        w.player:sendEvent('ProjectHarnessStrikeHit',{
            id=w.id, actor=self.object, weapon=w.weapon, successful=data.successful,
        })
    end
    return {
        engineHandlers={onLoad=function() watch=nil end},
        eventHandlers={ProjectHarnessStrikeObserve=observe,Hit=hit},
    }
end

local ui = require('openmw.interfaces').UI
local widgets = require('openmw.ui')
local input = require('openmw.input')
local camera = require('openmw.camera')
local nearby = require('openmw.nearby')
local storage = require('openmw.storage')
local util = require('openmw.util')
local checks = require('scripts.project_harness.checks')
local settings = storage.playerSection('SettingsProjectHarnessDialogue')
local player = self.object
local attempts = storage.playerSection('ProjectHarnessStrikeIds')
attempts:setLifeTime(storage.LIFE_TIME.GameSession)
local conversation, closed, job
local field, lastSerial = nil, 0

local function mode(d)
    closed,field=nil,nil
    if job and job.field and not job.released then job.cancelled=true end
    if d.newMode=='Dialogue' and d.arg then
        conversation={actor=d.arg,cell=self.cell}
    elseif d.oldMode=='Dialogue' and not d.newMode and conversation then
        closed=conversation
        closed.time=core.getRealTime()
        conversation=nil
    else
        conversation=nil
    end
end

local function finish(status)
    local j=job
    job=nil
    if j.charging then
        -- A normal release commits a swing. Interrupt preparation on loss of focus instead.
        if Actor.getStance(self)==Actor.STANCE.Weapon then
            Actor.setStance(self,Actor.STANCE.Nothing)
        end
        if self.controls.use==self.ATTACK_TYPE.Chop then self.controls.use=self.ATTACK_TYPE.NoAttack end
    end
    local result={id=j.id,status=status,picked=j.picked or false,attempted=j.released~=nil,
        hpBefore=j.before,hpAfter=j.after,armorPieces=j.armor,crimeBefore=j.crime,
        crimeAfter=types.Player.getCrimeLevel(player)}
    print(('[HARNESS_STRIKE] id=%s status=%s phase=%s picked=%s attempted=%s'
        ..' hpBefore=%s hpAfter=%s armorPieces=%s crimeBefore=%s crimeAfter=%s')
        :format(j.id,status,j.phase,tostring(result.picked),tostring(result.attempted),tostring(j.before),
            tostring(j.after),tostring(j.armor),tostring(j.crime),tostring(result.crimeAfter)))
    player:sendEvent('ProjectHarnessStrikeResult',result)
end

local function integer(x,a,b)
    return type(x)=='number' and x>=a and x<=b and x==math.floor(x)
end

local function fieldReady(view)
    local now=core.getRealTime()
    if type(view.time)~='number' or not (now>=view.time and now-view.time<8)
        or settings:get('enabled')~=true or settings:get('field_enabled')~=true
        or not self:isActive() or ui.getMode() or core.isWorldPaused() or widgets.getCursorVisible()
        or self.cell~=view.cell then return false end
    local ok,paired=pcall(checks.pair,view.actor,player,110)
    if not ok or not paired then return false end
    local focus=camera.getFocusRay()
    return focus and focus.hitObject==view.actor
end

local function check(e)
    if type(e)~='table' or not validId(e.id) then return end
    local binding
    if field and e.fieldSerial==field.serial then
        binding,field=field,nil
    end
    if e.verb~='strike' or attempts:get(e.id) then return end
    attempts:set(e.id,true)
    if job then return end
    if e.fieldSerial==nil then binding,closed=closed,nil end
    local now=core.getRealTime()
    job={id=e.id,actor=e.actor,cell=self.cell,start=now,phase='select'}
    if not binding or binding.actor~=e.actor or binding.cell~=self.cell
        or (binding.serial and not fieldReady(binding))
        or (not binding.serial and now-binding.time>0.75)
        or storage.playerSection('ProjectHarnessResultIds'):get(e.id)~=true
        or settings:get('enabled')~=true
        or e.recordId~='axe' or e.success~=true or not integer(e.grade,-5,5)
        or not integer(e.chance,0,100) or not integer(e.roll,1,100) or e.roll>e.chance then
        return finish('refused')
    end
    if binding.serial then job.field=binding end
end

local function sceneError(j)
    local target=j.actor
    if not target or target==player or not target:isValid() or not target.enabled
        or not types.NPC.objectIsInstance(target) or Actor.isDead(target)
        or not j.cell or j.cell.isExterior or target.cell~=j.cell or self.cell~=j.cell
        or (target.position-self.position):length()>110 then return 'invalid_target' end
    if camera.getMode()~=camera.MODE.FirstPerson then return 'camera_mode' end
    local from=camera.getPosition()
    local to=from + camera.viewportToWorldVector(util.vector2(0.5,0.5))*160
    local ray=nearby.castRay(from,to,{ignore=self})
    if not ray.hit or ray.hitObject~=target then return 'not_aimed' end
end

local function radius(actor)
    local half=Actor.getPathfindingAgentBounds(actor).halfExtents
    return math.max(32,half.x,half.y)
end

local function isolated(j)
    -- The engine picks the nearest actor in a cone at release. Reject all
    -- competing targets, allowing extra room for movement during the wind-up.
    -- Recheck on every frame, including the frame that releases the weapon.
    local found=false
    local reach=core.getGMST('fCombatDistance')*j.reach
    if not (reach>0) or (self.position-j.actor.position):length()>reach then return false end
    for _,other in ipairs(nearby.actors) do
        if other==j.actor then found=true
        elseif other~=player and other:isValid() and other.enabled and not Actor.isDead(other) then
            -- OpenMW subtracts both actors' radii from centre distance.
            -- We resample during the entire wind-up. Reserve extra room for
            -- motion after release, using a larger margin for moving actors.
            local margin=math.max(64,0.2*Actor.getRunSpeed(other),0.6*math.abs(Actor.getCurrentSpeed(other)))
            local buffer=reach+radius(player)+radius(other)+margin+math.abs(Actor.getCurrentSpeed(player))+16
            local distance=(other.position-self.position):length()
            if not (distance>buffer) then
                print(('[HARNESS_STRIKE] id=%s bystander=1 distance=%.2f buffer=%.2f'):format(j.id,distance,buffer))
                return false
            end
        end
    end
    return found
end

local function unavailable(j)
    local switches=types.Player.CONTROL_SWITCH
    if not self:isActive() or ui.getMode() or core.isWorldPaused() then return 'inactive' end
    if Actor.isDead(player) or types.NPC.isWerewolf(player) or not Actor.canMove(player)
        or not Actor.isOnGround(self) or Actor.isSwimming(self) then return 'player_state' end
    if not types.Player.getControlSwitch(self,switches.Controls)
        or not types.Player.getControlSwitch(self,switches.Fighting) then return 'controls_locked' end
    if Actor.getStance(self)==Actor.STANCE.Spell or self.controls.movement~=0
        or self.controls.sideMovement~=0 or self.controls.jump or input.getBooleanActionValue('Use')
        or (self.controls.use~=self.ATTACK_TYPE.NoAttack
            and not (j.charging and self.controls.use==self.ATTACK_TYPE.Chop)) then return 'input_busy' end
    return sceneError(j)
end

local function visible(item)
    local from, view = camera.getPosition(), camera.getViewTransform()
    local edge = view:apply(from + camera.viewportToWorldVector(util.vector2(1,1)))
    local box=item:getBoundingBox()
    -- The pivot of a flat weapon often lies inside the supporting floor.
    -- Sample its upper face as well as the centre. Both rays must still pass.
    local points={box.center, box.center+util.vector3(0,box.halfSize.y*0.65,0), box.center-util.vector3(0,box.halfSize.y*0.65,0)}
    for _,x in ipairs({0,-0.65,0.65}) do
        for _,y in ipairs({0,-0.65,0.65,-0.35,0.35}) do
            points[#points+1]=box.center+util.vector3(x*box.halfSize.x,y*box.halfSize.y,0.9*box.halfSize.z)
        end
    end
    for _,point in ipairs(points) do
        local p = view:apply(point)
        if p.z<0 and edge.z<0 and math.abs(p.x)<math.abs(edge.x*p.z/edge.z)
            and math.abs(p.y)<math.abs(edge.y*p.z/edge.z) and (from-point):length()<=180 then
            local wall=nearby.castRay(from,point,{ignore=self})
            if not wall.hit or wall.hitObject==item then
                local ray=nearby.castRenderingRay(from,point+(point-from)*0.08,{ignore=self})
                if ray.hit and ray.hitObject==item then return true end
            end
        end
    end
    return false
end

local function axe(w)
    if not w or not types.Weapon.objectIsInstance(w) then return false end
    local t=types.Weapon.record(w).type
    return t==types.Weapon.TYPE.AxeOneHand or t==types.Weapon.TYPE.AxeTwoHand
end

local function usable(w)
    if not axe(w) or w.count~=1 or types.Item.isRestocking(w) then return false end
    local rec=types.Weapon.record(w)
    return (not rec.mwscript or rec.mwscript=='') and (not rec.enchant or rec.enchant=='') and not rec.isMagical
        and types.Item.itemData(w).condition>0 and rec.reach>0 and rec.reach<=1.5
end

local function nearbyAxe(cell)
    local item
    for _,obj in ipairs(nearby.items) do
        if obj:isValid() and obj.enabled and obj.cell==cell and not obj.parentContainer
            and (obj.position-self.position):length()<=150 and axe(obj) then
            if item then return nil,'ambiguous' end
            item=obj
        end
    end
    if not item then return nil,'missing' end
    return item
end

local function bind(d)
    if type(d)~='table' or not integer(d.serial,1,2147483647) or d.serial<=lastSerial then return end
    lastSerial,field,closed=d.serial,nil,nil
    if job or conversation then return end
    local view={actor=d.actor,serial=d.serial,time=d.issued,cell=self.cell}
    if not fieldReady(view) then return end
    local item=nearbyAxe(view.cell)
    if not item or not usable(item) or item.globalVariable or item.owner.recordId or item.owner.factionId then return end
    view.item,view.record=item,item.recordId
    field=view
end

local function selectAxe(j,bag)
    local item,reason=nearbyAxe(j.cell)
    if not item then return finish(reason) end
    if j.field and (j.field.item~=item or j.field.record~=item.recordId) then return finish('changed_item') end
    if Actor.getStance(self)~=Actor.STANCE.Nothing or Actor.getEquipment(player,right)
        or Actor.getEquipment(player,Actor.EQUIPMENT_SLOT.CarriedLeft)
        or not usable(item) or item.globalVariable or item.owner.recordId or item.owner.factionId
        or bag:countOf(item.recordId)~=0 then return finish('unsafe_item') end
    if not visible(item) then return finish('not_visible') end
    j.reach=types.Weapon.record(item).reach
    if not isolated(j) then return finish('unsafe_reach') end
    j.source,j.record,j.phase=item,item.recordId,'pickup'
    item:activateBy(self)
end

local function delivered(j,bag)
    if bag:countOf(j.record)~=1 then return false end
    if not j.source:isValid() then return true end
    local owner=j.source.parentContainer
    return owner==player or (not owner and j.source.count==0)
end

local function health(who) return Actor.stats.dynamic.health(who).current end

local function step()
    local j=job
    local now=core.getRealTime()
    if j.released then
        if j.contact~=nil and now-j.contactTime>=0.25 then
            if not j.actor:isValid() or j.actor.cell~=j.cell then return finish('unverified') end
            j.after=health(j.actor)
            if j.contact then return finish(j.after<j.before and 'hit' or 'contact') end
            return finish(j.after==j.before and 'miss' or 'unverified')
        end
        if now-j.released>2.5 then return finish('unverified') end
        return
    end
    -- Check partial pickup even if steering, a menu, or another actor now prevents the swing.
    local bag=Actor.inventory(player)
    if j.phase=='pickup' and delivered(j,bag) then j.picked=true end
    if j.field and (j.cancelled or not fieldReady(j.field)) then return finish('interrupted') end
    if now-j.start>4 then return finish('timeout') end
    -- Unpause is a queued global event. Never act while it is outstanding.
    if j.phase=='select' and not ui.getMode() and core.isWorldPaused() and now-j.start<0.25 then return end
    local reason=unavailable(j)
    -- Drawing can transiently align the camera to the body. Never swing
    -- until the intended target is back in focus and stationary in view.
    if j.phase=='draw' and reason=='not_aimed' and now-j.draw<0.55 then return end
    if reason then return finish(reason) end
    if j.phase=='select' then
        j.crime=types.Player.getCrimeLevel(player)
        return selectAxe(j,bag)
    end
    if not isolated(j) then return finish('unsafe_reach') end
    if j.phase=='pickup' then
        if not j.picked then return end
        local weapon=bag:find(j.record)
        if not usable(weapon) or Actor.getEquipment(player,right) then return finish('pickup_only') end
        j.weapon,j.phase=weapon,'equip'
        core.sendGlobalEvent('UseItem',{object=weapon,actor=player})
        return
    end
    if not delivered(j,bag) or not j.weapon:isValid() or not usable(j.weapon) then return finish('changed_item') end
    local equipped=Actor.getEquipment(player,right)
    if j.phase=='equip' then
        if not equipped then return end
        if equipped~=j.weapon or Actor.getStance(self)~=Actor.STANCE.Nothing then return finish('changed_item') end
        j.phase,j.draw='draw',now
        Actor.setStance(self,Actor.STANCE.Weapon)
        j.actor:sendEvent('ProjectHarnessStrikeObserve',{id=j.id,player=player,weapon=j.weapon})
        return
    end
    if equipped~=j.weapon or Actor.getStance(self)~=Actor.STANCE.Weapon then return finish('interrupted') end
    if j.phase=='draw' then
        if not j.observer or now-j.draw<0.9 then return end
        j.armor=0
        for _,piece in pairs(Actor.getEquipment(j.actor)) do
            if types.Armor.objectIsInstance(piece) then j.armor=j.armor+1 end
        end
        j.before=health(j.actor)
        j.phase,j.charging='windup',now
    end
    if now-j.charging<0.6 then
        self.controls.use=self.ATTACK_TYPE.Chop
    else
        self.controls.use=self.ATTACK_TYPE.NoAttack
        j.charging,j.released,j.phase=nil,now,'released'
    end
end

return {
    eventHandlers={
        UiModeChanged=mode,
        ProjectHarnessFieldBind=bind,
        ProjectHarnessCheck=check,
        ProjectHarnessStrikeReady=function(e)
            if job and job.phase=='draw' and e.actor==job.actor and e.id==job.id then job.observer=true end
        end,
        ProjectHarnessStrikeHit=function(e)
            if job and job.released and job.contact==nil and e.actor==job.actor and e.weapon==job.weapon
                and e.id==job.id and type(e.successful)=='boolean' then
                job.contact,job.contactTime=e.successful,core.getRealTime()
            end
        end,
    },
    engineHandlers={
        onLoad=function() conversation,closed,field,job=nil,nil,nil,nil end,
        onFrame=function()
            if field and not fieldReady(field) then field=nil end
            if job and not pcall(step) and job then finish('unavailable') end
        end,
    },
}
