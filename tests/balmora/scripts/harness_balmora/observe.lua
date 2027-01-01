local core,self,ui=require('openmw.core'),require('openmw.self'),require('openmw.interfaces').UI
local debug=require('openmw.debug')
local started,walk,scene,opened,shot,step,origin
local function log(s) print('[BALMORA] '..s) end
local function frame()
    local t=core.getRealTime()
    started=started or t
    if t-started>170 then log('error watchdog'); core.quit(); return end
    if walk then
        if t-walk<1.35 and not ui.getMode() then
            self.controls.movement=1
            self.controls.run=false
        else
            self.controls.movement=0
            log(('street=%d distance=%.1f'):format(step,(self.position-origin):length()))
            debug.takeScreenshot()
            walk=nil
        end
    end
    if not scene then return end
    if t-scene.start>16 then log('error dialogue timeout');core.quit();return end
    if ui.getMode()=='Dialogue' then
        opened=opened or t
        if t-opened>0.85+0.57*shot and shot<12 then
            log(('shot=%d talk=%d'):format(shot,scene.step))
            debug.takeScreenshot()
            shot=shot+1
        end
    elseif opened and not ui.getMode() then
        log('closed='..scene.step)
        core.sendGlobalEvent('WalkFinished',{actor=scene.actor,step=scene.step})
        scene,opened=nil,nil
    end
end
return {
    eventHandlers={
        WalkDialogue=function(d)
            scene={actor=d.actor,step=d.step,start=core.getRealTime()}
            shot=0
            d.actor:activateBy(self)
        end,
        WalkStreet=function(d) step=d.step; walk=core.getRealTime(); origin=self.position end,
        UiModeChanged=function(d)
            if scene and d.newMode=='Dialogue' and d.arg~=scene.actor then
                log('error mismatched actor')
                core.quit()
            end
        end,
    },
    engineHandlers={onFrame=frame},
}
