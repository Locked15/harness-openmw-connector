local core = require('openmw.core')
local self = require('openmw.self')
local nearby = require('openmw.nearby')
local v = require('openmw.util').vector3
local wall = { collisionType = nearby.COLLISION_TYPE.World + nearby.COLLISION_TYPE.Door }
local function survey(data)
    local a = self.position
    for _, target in ipairs(data.actors) do
        local b = target.position
        local visible = not nearby.castRay(a + v(0,0,100), b + v(0,0,100), wall).hit
        print(('[TAVERN] id=%s spawn_los=%s distance=%.1f'):format(target.id,tostring(visible),(a-b):length()))
    end
    -- Physical floor at spawn height with headroom. Excludes actors from the static map.
    print(('[TAVERN] survey origin=%.1f,%.1f,%.1f spacing=80'):format(a.x,a.y,a.z))
    for j = 10, -10, -1 do
        local row = ''
        for i = -10, 10 do
            local q = a + v(i*80,j*80,0)
            local floor = nearby.castRay(q + v(0,0,150), q - v(0,0,24), wall)
            local clear = floor.hit and math.abs(floor.hitPos.z-a.z) < 14 and
                not nearby.castRay(q + v(0,0,32), q + v(0,0,119),
                    { collisionType=wall.collisionType, radius=24 }).hit
            row = row .. (clear and '.' or '#')
        end
        print(('[TAVERN] row=%3d %s'):format(j,row))
    end
    print('[TAVERN] stage=survey_done')
end
local types=require('openmw.types')
local cam=require('openmw.camera')
local ui=require('openmw.interfaces').UI
local debug=require('openmw.debug')
local geometry=require('scripts.harness_tavern.geometry')
local Actor=types.Actor
local scene,phase,since,health,fatigue,crime,contact,at
local attempts,ready=0,{}
local function log(s) print('[TAVERN] '..s) end
local function read(npc)
    return Actor.stats.dynamic.health(npc).current,
        Actor.stats.dynamic.fatigue(npc).current,types.Player.getCrimeLevel(self.object)
end
local function finish(reason)
    if not phase then return end
    phase=nil
    if reason then log('error='..reason) end
    -- Do not let a synthetic fixture failure masquerade as an observed hit.
    if Actor.getStance(self)==Actor.STANCE.Weapon then
        Actor.setStance(self,Actor.STANCE.Nothing)
    end
    self.controls.use=self.ATTACK_TYPE.NoAttack
    cam.setPitch(0)
    core.sendGlobalEvent('TavernVerified',{target=scene.target,player=self.object,verified=not reason})
end
local function change(p) phase,since=p,core.getRealTime() end
local function frame()
    if not phase then return end
    local now=core.getRealTime()
    local age=now-since
    if age>12 then return finish('timeout_'..phase) end
    if ui.getMode() or core.isWorldPaused() then return end
    local target=scene.target
    if not target:isValid() or target.cell~=self.cell or self.object~=scene.player then return finish('lost') end
    if phase=='released' then
        if not contact then
            if age>3.5 then finish('no_contact') end
            return
        end
        if now-at<0.24 then return end
        local hp,fp,bounty=read(target)
        log(('stage=observed attempt=%d hp=%.2f/%.2f fatigue=%.2f/%.2f bounty=%d/%d'):
            format(attempts,health,hp,fatigue,fp,crime,bounty))
        debug.takeScreenshot()
        if contact.target~=target or not contact.bare then return finish('unconfirmed_target') end
        if not contact.successful then
            if attempts>=4 then return finish('miss') end
            contact=nil
            return change('draw')
        end
        if not contact.valid then return finish('changed_geometry') end
        if hp>=health and fp>=fatigue then return finish('no_damage') end
        log('stage=verified')
        return finish()
    end
    if Actor.getEquipment(self,Actor.EQUIPMENT_SLOT.CarriedRight) then return finish('armed') end
    if (self.position-target.position):length()>112 then return finish('distance') end
    if cam.getMode()~=cam.MODE.FirstPerson then cam.setMode(cam.MODE.FirstPerson) end
    local delta=target.position-cam.getPosition()
    cam.setYaw((math.atan2 or math.atan)(delta.x,delta.y))
    cam.setPitch(0.18)
    local ray=cam.getFocusRay()
    local focused=ray and ray.hitObject==target
    if phase=='wait' then
        if age<1 or not focused or not ready[target.id] or not ready[scene.front.id] or not ready[scene.back.id] then return end
        geometry('before',scene)
        log(('stage=draw skill=%.1f'):format(types.NPC.stats.skills.handtohand(self).modified))
        Actor.setStance(self,Actor.STANCE.Weapon)
        return change('draw')
    elseif phase=='draw' then
        if age<1.15 or Actor.getStance(self)~=Actor.STANCE.Weapon or not focused then return end
        health,fatigue,crime=read(target)
        attempts=attempts+1
        change('swing')
        age=0
    elseif phase=='swing' and not focused then return finish('lost_focus') end
    if age<0.75 then self.controls.use=self.ATTACK_TYPE.Chop
    else
        self.controls.use=self.ATTACK_TYPE.NoAttack
        change('released')
        debug.takeScreenshot()
    end
end
return {
    eventHandlers={
        TavernSurvey=function(data)
            local ok,err=pcall(survey,data)
            if not ok then log('error=survey '..tostring(err)) end
            core.quit()
        end,
        TavernScene=function(data)
            local skill=types.NPC.stats.skills.handtohand(self)
            log(('stage=test_skill before=%.1f requested=100'):format(skill.base))
            skill.base=100
            scene=data
            change('wait')
        end,
        TavernReady=function(data) ready[data.actor.id]=true end,
        TavernContact=function(data)
            if phase=='released' and not contact then contact,at=data,core.getRealTime() end
        end,
    },
    engineHandlers={
        onLoad=function() phase,scene=nil,nil end,
        onFrame=function()
            if phase then
                local ok,err=pcall(frame)
                if not ok then finish('frame '..tostring(err)) end
            end
        end,
    },
}
