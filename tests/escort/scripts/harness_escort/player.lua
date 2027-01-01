-- onFrame keeps the watchdog running even when Dialogue pauses the game.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local nearby = require('openmw.nearby')
local eye = require('openmw.util').vector3(0, 0, 80)
local deadline, phase, actor

local function finish(message)
    deadline = nil
    print('[HARNESS_ESCORT] ' .. message)
    core.quit()
end

local function frame()
    if not deadline then return end
    if core.getRealTime() >= deadline then return finish('error=timeout_' .. phase) end
    local mode = ui.getMode()
    if phase == 'ready' and not mode and not core.isWorldPaused() then
        if not actor:isValid() or actor.recordId ~= 'fargoth' or actor.cell ~= self.cell
            or (actor.position - self.position):length() >= 160 then return finish('error=wrong_target') end
        local ray = nearby.castRay(self.position + eye, actor.position + eye, {ignore=self})
        if ray.hit and ray.hitObject ~= actor then return finish('error=blocked_view') end
        phase = 'opening'
        print('[HARNESS_ESCORT] open')
        ui.setMode('Dialogue', {target=actor})
    elseif phase == 'opening' and mode == 'Dialogue' then
        phase = 'dialogue'
    elseif phase == 'dialogue' and not mode and not core.isWorldPaused() then
        phase = 'watching'
        print('[HARNESS_ESCORT] closed')
        core.sendGlobalEvent('HarnessEscortWithdraw', {})
    end
end

return {
    engineHandlers = {
        onFrame = frame,
        onLoad = function() deadline = nil end,
    },
    eventHandlers = {
        HarnessEscortWatch = function(data)
            deadline, phase = data.deadline, 'setup'
            types.NPC.stats.skills.speechcraft(self).base = 95
        end,
        HarnessEscortOpen = function(data)
            if deadline and phase == 'setup' then actor, phase = data.actor, 'ready' end
        end,
        HarnessEscortRestored = function()
            if phase == 'watching' then finish('done') end
        end,
    },
}
