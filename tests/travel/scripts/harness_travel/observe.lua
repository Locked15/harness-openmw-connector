-- The player can observe UI even while the world clock is paused.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local interfaces = require('openmw.interfaces')
local deadline, carrier, phase, arrival

local function finish(message)
    deadline = nil
    print('[HARNESS_TRAVEL] ' .. message)
    core.quit()
end

local function sample(label, extra)
    local cell, pos = self.cell, self.position
    local gold = types.Actor.inventory(self.object):countOf('gold_001')
    print(string.format('[HARNESS_TRAVEL] %s cell=%s grid=%d,%d x=%.3f y=%.3f z=%.3f gold=%d%s',
        label, cell.name:gsub(' ', '_'), cell.gridX, cell.gridY, pos.x, pos.y, pos.z, gold, extra or ''))
end

local function frame()
    if not deadline then return end
    local now = core.getRealTime()
    if now >= deadline then return finish('error=timeout_' .. phase) end
    local mode = interfaces.UI.getMode()
    if phase == 'ready' and not mode and not core.isWorldPaused() then
        if not carrier:isValid() or carrier.cell ~= self.cell or not self.cell.isExterior
            or carrier.recordId ~= 'darvame hleran' then return finish('error=wrong_carrier') end
        local distance = (self.position - carrier.position):length()
        if distance > 180 then return finish('error=out_of_range') end
        sample('before', string.format(' range=%.3f', distance))
        phase = 'opening'
        interfaces.UI.setMode('Dialogue', {target=carrier})
    elseif phase == 'opening' and mode == 'Dialogue' then
        phase = 'travel'
        print('[HARNESS_TRAVEL] dialogue')
    elseif phase == 'travel' and self.cell and self.cell.isExterior and self.cell.name == 'Balmora' then
        -- Allow the engine to finish adjusting the actor to the ground.
        arrival = arrival or now
        if now - arrival >= 0.4 then
            sample('after')
            finish('done')
        end
    end
end

return {
    engineHandlers = {
        onFrame = frame,
        onLoad = function() deadline = nil end,
    },
    eventHandlers = {
        HarnessTravelWatch = function(data)
            deadline, phase, arrival = data.deadline, 'setup', nil
        end,
        HarnessTravelOpen = function(data)
            if deadline and phase == 'setup' then
                carrier, phase = data.carrier, 'ready'
            end
        end,
    },
}
