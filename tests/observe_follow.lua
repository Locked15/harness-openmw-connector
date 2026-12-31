-- Read-only corroboration, for isolated game tests only.
local core = require('openmw.core')
local self = require('openmw.self')
local ai = require('openmw.interfaces').AI
local subject = require('scripts.harness.trial_actor')
local initial
local previous
local last = 0
local stopTime, stopPosition, sampleTime, samplePosition
local function update()
    if self.recordId ~= subject then return end
    local now = core.getRealTime()
    local package = ai.getActivePackage()
    local mode = package and package.type or 'Idle'
    -- Sample the actor independently after Follow ends, even when the
    -- original package stays active throughout the confirmation window.
    if previous == 'Follow' and mode ~= 'Follow' then
        stopTime, stopPosition = now, self.position
        sampleTime, samplePosition = nil, stopPosition
    end
    if stopTime and now - stopTime <= 5 and (not sampleTime or now - sampleTime >= 0.1) then
        local position = self.position
        local moved = (position - stopPosition):length() / 70
        local step = (position - samplePosition):length() / 70
        print(('[FOLLOW_POST] mode=%s elapsed=%.3f moved=%.4f step=%.4f x=%.3f y=%.3f z=%.3f')
            :format(mode, now-stopTime, moved, step, position.x, position.y, position.z))
        sampleTime, samplePosition = now, position
    end
    if previous == mode and (now-last < 0.25 or mode ~= 'Follow') then return end
    if mode ~= previous and mode=='Follow' then initial=self.position end
    local moved = initial and (self.position-initial):length()/70 or 0
    print(('[FOLLOW_TEST] %s moved=%.3f'):format(mode,moved))
    previous,last=mode,now
end
return {engineHandlers={onUpdate=update}}
