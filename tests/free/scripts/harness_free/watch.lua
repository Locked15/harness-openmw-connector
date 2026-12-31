-- Read the native inventory without performing the transaction.
local core = require('openmw.core')
local camera = require('openmw.camera')
local self = require('openmw.self')
local types = require('openmw.types')
local util = require('openmw.util')
local mode = require('scripts.harness_free.mode')
local pickup = mode == 'pickup'
local record = pickup and 'misc_com_wood_cup_01' or 'ingred_scrib_jerky_01'
local target, started, ready, sent, done, since, gold, count
local function finish(message)
    print('[HARNESS_FREE] '..message)
    core.quit()
end
local function frame()
    local t=core.getRealTime()
    started=started or t
    if t-started>30 then return finish('error=timeout') end
    if not target then return end
    local bag=types.Actor.inventory(self.object)
    if sent then
        if bag:countOf(record) ~= count+1 then return end
        done=done or t
        if t-done<0.7 then return end
        if pickup and target:isValid() and target.enabled and target.cell and target.count>0 then
            return finish('error=duplicate')
        end
        return finish(('done mode=%s delta=1 paid=%d'):format(mode,gold-bag:countOf('gold_001')))
    end
    if not target:isValid() or target.cell~=self.cell then return end
    local delta=target.position+util.vector3(0,0,pickup and 4 or 85)-camera.getPosition()
    camera.setYaw(math.atan2(delta.x,delta.y))
    camera.setPitch(math.atan2(-delta.z,math.sqrt(delta.x*delta.x+delta.y*delta.y)))
    local hit=camera.getFocusRay()
    if not hit or hit.hitObject~=target then since=nil return end
    since=since or t
    if t-since<0.5 or (not pickup and not ready) then return end
    count, gold=bag:countOf(record),bag:countOf('gold_001')
    if not pickup and (gold~=1000 or target.recordId~='arrille') then return finish('error=setup') end
    print(('[HARNESS_FREE] start mode=%s actor=%s count=%d gold=%d'):format(mode,target.recordId,count,gold))
    sent=true
    self.object:sendEvent('FreeTest', {mode=mode})
end
return {engineHandlers={onFrame=frame},eventHandlers={
    FreeTarget=function(data) target=data.target end, FreeReady=function() ready=true end,
}}
