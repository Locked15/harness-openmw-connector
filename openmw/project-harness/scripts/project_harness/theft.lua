-- Only a parsed, successful bracketed attempt committed on normal dialogue exit.
-- The engine's activation handlers own the transfer, crime and witness checks.
local core = require('openmw.core')
local camera = require('openmw.camera')
local nearby = require('openmw.nearby')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local util = require('openmw.util')
local storage = require('openmw.storage')
local checks = require('scripts.project_harness.checks')
local settings = storage.playerSection('SettingsProjectHarnessDialogue')
local history = storage.playerSection('ProjectHarnessResultIds')
local processed = storage.playerSection('ProjectHarnessTheftIds')
processed:setLifeTime(storage.LIFE_TIME.GameSession)
local allowed = {
    ingred_bread_01=true, ingred_scrib_jerky_01=true,
    ingred_shalk_resin_01=true, ingred_corkbulb_root_01=true,
}
local scene, closed, pending

local function report(e, status)
    local result = {
        id=e.id, status=status, executed=status=='taken',
        observers=status=='taken' and e.observers or nil,
        recordId=e.recordId, itemId=e.itemId, activationRequested=e.started~=nil,
        removed=e.removed, inventoryDelta=e.delta, crimeBefore=e.before, crimeAfter=e.after,
    }
    self.object:sendEvent('ProjectHarnessTheftResult',result)
    print(('[HARNESS_THEFT] id=%s status=%s inventoryDelta=%s removed=%s crimeBefore=%s crimeAfter=%s')
        :format(e.id,status,tostring(e.delta),tostring(e.removed),tostring(e.before),tostring(e.after)))
end

-- Keep only unambiguous, nearby loose items. An obstructed second instance
-- must not silently change which item a noun refers to.
local function candidates()
    local items={}
    for _,obj in ipairs(nearby.items) do
        if obj:isValid() and obj.enabled and obj.cell==self.cell and not obj.parentContainer
            and allowed[obj.recordId] and (obj.position-self.position):length()<=180 then
            local key=obj.recordId
            if items[key]~=nil then items[key]=false else items[key]=obj end
        end
    end
    return items
end

local function changed(data)
    local previous=scene
    scene,closed=nil,nil
    if pending and not pending.started then
        local cancelled=pending
        pending=nil
        report(cancelled,'refused')
    end
    if data.newMode=='Dialogue' and ui.getMode()=='Dialogue' and not pending
        and checks.pair(data.arg,self.object,220) then
        scene={actor=data.arg,cell=self.cell,items=candidates()}
    elseif previous and data.oldMode=='Dialogue' and not data.newMode and not ui.getMode()
        and previous.cell==self.cell then
        closed=previous
        closed.at=core.getRealTime()
    end
end

local function integer(x,low,high)
    return type(x)=='number' and x>=low and x<=high and x==math.floor(x)
end

local function check(e)
    if type(e)~='table' or e.verb~='theft' or type(e.id)~='string' or #e.id>20
        or not e.id:match('^[1-9]%d*$') or processed:get(e.id) then return end
    -- Retire a known result even on failure. Never retry activation after a load.
    if history:get(e.id)~=true then return report({id=e.id},'refused') end
    processed:set(e.id,true)
    local view=closed
    closed=nil
    if not view or pending or view.actor~=e.actor
        or not allowed[e.recordId] or not integer(e.grade,-5,5)
        or not integer(e.chance,0,100) or not integer(e.roll,1,100)
        or e.success~=true or e.roll>e.chance then
        return report({id=e.id},'refused')
    end
    pending={id=e.id, actor=e.actor, recordId=e.recordId, cell=view.cell,
        original=view.items[e.recordId], at=view.at}
end

-- Rendering queries must run onFrame. Use both the actual camera frustum
-- and a physical ray from the player, including in third-person view.
local function visible(item)
    local from, view = camera.getPosition(), camera.getViewTransform()
    local corner = view:apply(from + camera.viewportToWorldVector(util.vector2(1,1)))
    local eye = self.position + util.vector3(0,0,80)
    for _,height in ipairs({2,0,5}) do
        local point = item.position + util.vector3(0,0,height)
        local p = view:apply(point)
        if p.z<0 and corner.z<0 and math.abs(p.x)<math.abs(corner.x*p.z/corner.z)
            and math.abs(p.y)<math.abs(corner.y*p.z/corner.z) and (eye-point):length()<=180 then
            local obstacle=nearby.castRay(eye,point,{ignore=self})
            if not obstacle.hit or obstacle.hitObject==item then
                local ray=nearby.castRenderingRay(from,point+(point-from)*0.05,{ignore=self})
                if ray.hit and ray.hitObject==item then return true end
            end
        end
    end
    return false
end

local function count(e)
    return types.Actor.inventory(self.object):countOf(e.recordId)
end

local function activate(e)
    if core.getRealTime()-e.at>0.75 or ui.getMode() or not self:isActive()
        or self.cell~=e.cell or settings:get('enabled')~=true
        or not checks.pair(e.actor,self.object,220) then return 'refused' end
    if core.isWorldPaused() then return end
    local player=self.object
    if not types.Actor.canMove(player) or types.Actor.getKnockedDown(player)
        or types.NPC.isWerewolf(player) or types.Actor.getStance(player)~=types.Actor.STANCE.Nothing
        or not types.Player.getControlSwitch(player,types.Player.CONTROL_SWITCH.Controls) then return 'refused' end
    local item=candidates()[e.recordId]
    if item==false or e.original==false then return 'ambiguous' end
    if not item or not e.original then return 'missing' end
    if item~=e.original or not types.Ingredient.objectIsInstance(item)
        or item.count~=1 or item.globalVariable or item.owner.factionId
        or item.owner.recordId~=e.actor.recordId then return 'refused' end
    local record=types.Ingredient.record(item)
    if not record or (record.mwscript and record.mwscript~='') then return 'refused' end
    if not visible(item) then return 'missing' end
    e.itemId=item.id
    e.initial=count(e)
    e.before=types.Player.getCrimeLevel(player)
    if settings:get('witnesses')==true then
        local ok,rows=pcall(function()
            return require('scripts.project_harness.perception').snapshot(player,item,'take')
        end)
        if ok then e.observers=rows end
    end
    e.started=core.getRealTime()
    item:activateBy(self)
end

local function observe(e)
    if not self:isActive() or self.cell~=e.cell then return 'unverified' end
    e.delta=count(e)-e.initial
    e.after=types.Player.getCrimeLevel(self.object)
    local obj=e.original
    e.removed=not obj:isValid() or obj.count==0 or obj.parentContainer==self.object
    if e.removed then
        for _,other in ipairs(nearby.items) do
            if other:isValid() and other.id==e.itemId and other.cell and other.count>0 then
                e.removed=false
                break
            end
        end
    end
    if e.delta==1 and e.removed then return 'taken' end
    if e.delta<0 or e.delta>1 or core.getRealTime()-e.started>=2 then return 'unverified' end
end

local function frame()
    if closed and core.getRealTime()-closed.at>0.75 then closed=nil end
    local e=pending
    if not e then return end
    local ok,status=pcall(e.started and observe or activate,e)
    if not ok then status=e.started and 'unverified' or 'refused' end
    if status then
        pending=nil
        report(e,status)
    end
end

return {
    eventHandlers={ProjectHarnessCheck=check, UiModeChanged=changed},
    engineHandlers={onFrame=frame,onLoad=function() scene,closed,pending=nil,nil,nil end},
}
