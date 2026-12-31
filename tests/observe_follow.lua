-- Read-only corroboration, for isolated game tests only.
local core = require('openmw.core')
local self = require('openmw.self')
local ai = require('openmw.interfaces').AI
local initial
local previous
local last = 0
local function update()
    if self.recordId ~= 'fargoth' then return end
    local now = core.getRealTime()
    local package = ai.getActivePackage()
    local mode = package and package.type or 'Idle'
    if previous == mode and (now-last < 0.25 or mode ~= 'Follow') then return end
    if mode ~= previous and mode=='Follow' then initial=self.position end
    local moved = initial and (self.position-initial):length()/70 or 0
    print(('[FOLLOW_TEST] %s moved=%.3f'):format(mode,moved))
    previous,last=mode,now
end
return {engineHandlers={onUpdate=update}}
