-- Read-only inspection after Dialogue closes. A roll is never authority to take an item.
local core = require('openmw.core')
local camera = require('openmw.camera')
local nearby = require('openmw.nearby')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local util = require('openmw.util')
local allowed = {
    ingred_bread_01=true, ingred_scrib_jerky_01=true,
    ingred_shalk_resin_01=true, ingred_corkbulb_root_01=true,
}
local queued

local function report(id, status)
    self.object:sendEvent('ProjectHarnessTheftResult', {id=id, status=status, executed=false})
end

local function integer(x, low, high)
    return type(x)=='number' and x>=low and x<=high and x==math.floor(x)
end

local function check(e)
    if type(e)~='table' or e.verb~='theft' or type(e.id)~='string' or #e.id>96
        or not e.id:match('^[0-9%-]+$') or not e.id:find('%d') then return end
    if queued or not allowed[e.recordId] or not integer(e.grade,-5,5)
        or not integer(e.chance,0,100) or not integer(e.roll,1,100)
        or e.success~=true or e.roll>e.chance then return report(e.id,'refused') end
    queued={id=e.id, actor=e.actor, recordId=e.recordId, cell=self.cell, at=core.getRealTime()}
end

local function visible(item)
    -- Check the projected point against the actual camera frustum, then demand
    -- an exact first rendered hit. Behind-camera and obstructed items do not count.
    local point = item.position + util.vector3(0,0,2)
    local from, view = camera.getPosition(), camera.getViewTransform()
    local corner = view:apply(from + camera.viewportToWorldVector(util.vector2(1,1)))
    local p = view:apply(point)
    if not (p.z<0 and corner.z<0 and math.abs(p.x)<math.abs(corner.x*p.z/corner.z)
        and math.abs(p.y)<math.abs(corner.y*p.z/corner.z)) then return false end
    local eye = self.position + util.vector3(0,0,80)
    if (eye-point):length()>180 then return false end
    local obstacle = nearby.castRay(eye,point,{ignore=self})
    if obstacle.hit and obstacle.hitObject~=item then return false end
    local ray = nearby.castRenderingRay(from, point, {ignore=self})
    return ray.hit and ray.hitObject==item
end

local function inspect(e)
    local actor=e.actor
    if not self:isActive() or not e.cell or self.cell~=e.cell or ui.getMode() or core.isWorldPaused()
        or core.getRealTime()-e.at>0.5 or types.Actor.isDead(self.object)
        or not types.Actor.canMove(self.object) or types.NPC.isWerewolf(self.object)
        or not actor or actor==self.object or not actor:isValid() or not actor.enabled
        or not types.NPC.objectIsInstance(actor) or actor.cell~=e.cell or types.Actor.isDead(actor)
        or (actor.position-self.position):length()>220 then return 'refused' end
    local found
    for _, item in ipairs(nearby.items) do
        if item:isValid() and item.recordId==e.recordId and item.enabled and item.cell==e.cell
            and not item.parentContainer and (self.position-item.position):length()<=180
            and visible(item) then
            if found then return 'ambiguous' end
            found=item
        end
    end
    if not found then return 'missing' end
    if not types.Ingredient.objectIsInstance(found) or found.count~=1 or found.globalVariable
        or found.owner.recordId~=actor.recordId or found.owner.factionId
        or types.Ingredient.record(found).mwscript then return 'refused' end
    -- No public proof of all attached scripts, quest references, or witnesses.
    return 'visible_only'
end

local function frame()
    if not queued then return end
    local e=queued
    queued=nil
    local ok, status=pcall(inspect,e)
    report(e.id,ok and status or 'refused')
end

return {
    eventHandlers={ProjectHarnessCheck=check},
    engineHandlers={onFrame=frame,onLoad=function() queued=nil end},
}
