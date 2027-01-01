-- PLAYER fixture only. Frame the scene before activation; no attack, hit or roll injection.
local core=require('openmw.core')
local camera=require('openmw.camera')
local self=require('openmw.self')
local types=require('openmw.types')
local storage=require('openmw.storage')
local ui=require('openmw.interfaces').UI
local mode=require('scripts.strike_stage.mode')
local record='iron war axe'
local phase, deadline, actor, item, hp, crime, placed, initial, seen, token, hit, outcome, settled

local function finish(reason)
    print('[HARNESS_STRIKE_TEST] '..(reason and 'error='..reason or 'stage=done'))
    phase=nil
    core.quit()
end

local function health() return types.Actor.stats.dynamic.health(actor).current end
local function count() return types.Actor.inventory(self.object):countOf(record) end
local function bounty() return types.Player.getCrimeLevel(self.object) end
local function ids() return storage.playerSection('ProjectHarnessResultIds'):asTable() end

local function verify()
    local status=outcome.status
    local actual=health()
    print(('[HARNESS_STRIKE_TEST] stage=observed status=%s inventory=%d hpBefore=%.3f hpAfter=%.3f crimeBefore=%d crimeAfter=%d')
        :format(status,count(),hp,actual,crime,bounty()))
    if status=='refused' and not outcome.attempted and not outcome.picked and count()==0 and actual==hp then
        print('[HARNESS_STRIKE_TEST] stage=refused')
        return finish()
    end
    if mode=='missing' then
        if status~='missing' or count()~=0 or actual~=hp or crime~=bounty() or hit
            or outcome.attempted or outcome.picked then return finish('unsafe_missing') end
    else
        local gone=not item:isValid() or item.parentContainer==self.object
            or (not item.parentContainer and item.count==0)
        if not gone or count()~=1 or not outcome.picked then return finish('pickup_unverified') end
        if not outcome.attempted or not hit or hit.actor~=actor or hit.id~=outcome.id
            or not hit.weapon or hit.weapon.recordId~=record then return finish('missing_hit_event') end
        if hp~=outcome.hpBefore or actual~=outcome.hpAfter then return finish('health_changed') end
        if not ((status=='miss' and not hit.successful and actual==hp)
            or (status=='contact' and hit.successful and actual==hp)
            or (status=='hit' and hit.successful and actual<hp)) then return finish('wrong_result') end
    end
    finish()
end

local function frame()
    if not phase then return end
    local now=core.getRealTime()
    if now>deadline then return finish('timeout_'..phase) end
    if phase=='setup' then return end
    local menu=ui.getMode()
    if phase=='placed' then
        if menu or core.isWorldPaused() then return end
        if not actor:isValid() or actor.recordId~='meldor' or self.cell~=actor.cell
            or (actor.position-self.position):length()>110 or count()~=0 then return finish('wrong_scene') end
        if camera.getMode()~=camera.MODE.FirstPerson then camera.setMode(camera.MODE.FirstPerson) end
        local d=actor.position-camera.getPosition()
        camera.setYaw((math.atan2 or math.atan)(d.x,d.y))
        camera.setPitch(0.56)
        local focus=camera.getFocusRay()
        if not focus or focus.hitObject~=actor or now-placed<0.7 then return end
        initial,hp,crime=ids(),health(),bounty()
        print(('[HARNESS_STRIKE_TEST] stage=activate hp=%.3f crime=%d'):format(hp,crime))
        phase='activating'
        actor:activateBy(self)
    elseif phase=='activating' and menu=='Dialogue' then
        phase='dialogue'
        print('[HARNESS_STRIKE_TEST] stage=dialogue')
    elseif phase=='dialogue' then
        for key in pairs(ids()) do
            if not initial[key] then seen=seen or now end
        end
        if not menu then phase='closed'
        elseif seen and menu=='Dialogue' and now-seen>0.8 then
            phase='closing'
            print('[HARNESS_STRIKE_TEST] stage=request_close')
            ui.removeMode('Dialogue')
        end
    elseif phase=='closing' and not menu then
        phase='closed'
    end
    if phase=='closed' and mode=='missing' and not outcome then
        if not token and count()==0 and health()==hp and bounty()==crime and not hit then
            print('[HARNESS_STRIKE_TEST] stage=empty inventory=0 hp='..health()..' crime='..bounty())
            return finish()
        end
        return finish('unexpected_action')
    end
    if phase=='closed' and count()==1 and not outcome then
        local d=actor.position-camera.getPosition()
        camera.setYaw((math.atan2 or math.atan)(d.x,d.y));camera.setPitch(0.25)
    end
    if outcome and now-settled>=0.5 then verify() end
end

return {
    eventHandlers={
        StrikeWatch=function(d) deadline,phase=d.deadline,'setup' end,
        StrikePlaced=function(d)
            if phase~='setup' then return end
            actor,item,placed,phase=d.actor,d.item,core.getRealTime(),'placed'
            print('[HARNESS_STRIKE_TEST] stage=placed')
        end,
        ProjectHarnessCheck=function(d)
            if not phase or d.verb~='strike' then return end
            if token or d.actor~=actor or d.recordId~='axe' then return finish('wrong_check') end
            token=d.id
            print('[HARNESS_STRIKE_TEST] stage=check success='..tostring(d.success))
        end,
        ProjectHarnessStrikeHit=function(d)
            if not phase then return end
            if hit then return finish('duplicate_impact') end
            hit=d
        end,
        ProjectHarnessStrikeResult=function(d)
            if not phase then return end
            if outcome or not token or token~=d.id then return finish('wrong_receipt') end
            outcome,settled=d,core.getRealTime()
        end,
    },
    engineHandlers={
        onLoad=function() phase=nil end,
        onFrame=function() if phase and not pcall(frame) then finish('observer_exception') end end,
    },
}
