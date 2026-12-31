-- Observe the stock dialogue even while simulation time is paused.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local command = require('scripts.harness_branch.step')
local target, phase, ready, deadline

local function frame()
    deadline = deadline or core.getRealTime() + 60
    if core.getRealTime() > deadline then
        print('[HARNESS_BRANCH] error=player_timeout')
        core.quit()
        return
    end
    if not phase then return end
    local mode = ui.getMode()
    if phase == 'opening' and mode == 'Dialogue' then
        phase = 'opened'
        print('[HARNESS_BRANCH] opened')
    elseif phase == 'opened' and not mode and not core.isWorldPaused() then
        phase = nil
        print('[HARNESS_BRANCH] closed')
    elseif (phase == 'settling' or phase == 'ready') and not mode and not core.isWorldPaused() then
        if core.getRealTime() < ready then return end
        if not target:isValid() or target.recordId ~= 'arrille' or target.cell ~= self.cell
            or types.Actor.isDead(target) or (self.position-target.position):length() > 190 then
            print('[HARNESS_BRANCH] error=target')
            core.quit()
        elseif phase == 'settling' then
            phase = 'ready'
            print('[HARNESS_BRANCH] ready')
        elseif command() == 'talk' then
            phase = 'opening'
            ui.setMode('Dialogue', {target=target})
        end
    end
end

return {
    engineHandlers={onFrame=frame, onLoad=function() target, phase, deadline = nil, nil, nil end},
    eventHandlers={BranchTarget=function(data)
        target, phase, ready = data.target, 'settling', core.getRealTime()+1
    end},
}
