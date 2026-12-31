-- The player can observe UI even while the world clock is paused.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local interfaces = require('openmw.interfaces')
local scenario = require('scripts.harness_travel.mode')
local deadline, carrier, phase, arrival
local origin, returned
local opening = scenario == 'poor' and 0 or 1000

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

local function unchanged()
    local cell = self.cell
    return cell and cell.isExterior and cell.name == 'Seyda Neen'
        and cell.gridX == -2 and cell.gridY == -9 and carrier:isValid()
        and carrier.recordId == 'darvame hleran' and carrier.enabled
        and not types.Actor.isDead(carrier) and carrier.cell == cell
        and types.Actor.inventory(self.object):countOf('gold_001') == opening
        and (self.position - origin):length() <= 1
end

local function onMode(data)
    if scenario == 'travel' or not deadline or not origin then return end
    local old, new = data.oldMode, data.newMode
    if data.arg and data.arg ~= carrier then return finish('error=different_actor') end
    -- Paying the fare can pop both windows before loading the destination.
    if phase == 'travel' then return end
    if not unchanged() then return finish('error=changed_origin_or_gold') end
    local modes = interfaces.UI.modes
    if not modes or interfaces.UI.getMode() ~= new then return finish('error=mode_mismatch') end
    if phase == 'opening' and new == 'Dialogue' and data.arg == carrier
        and #modes == 1 and modes[1] == 'Dialogue' then
        phase = 'first'
        print('[HARNESS_TRAVEL] dialogue')
    elseif (phase == 'first' or phase == 'retry') and old == 'Dialogue' and new == 'Travel'
        and data.arg == carrier and #modes == 2 and modes[1] == 'Dialogue' and modes[2] == 'Travel' then
        if phase == 'first' then
            phase = 'cancel'
            print('[HARNESS_TRAVEL] opened same=1')
        else
            phase = 'travel'
            print('[HARNESS_TRAVEL] reopened same=1')
        end
    elseif phase == 'cancel' and old == 'Travel' and new == 'Dialogue' and data.arg == nil
        and #modes == 1 and modes[1] == 'Dialogue' then
        -- The pop carries no target. Only accept the original lower Dialogue.
        sample('returned', ' same=1')
        returned = core.getRealTime()
        phase = scenario == 'poor' and 'settle' or 'retry'
    else
        finish('error=unexpected_transition')
    end
end

local function frame()
    if not deadline then return end
    local now = core.getRealTime()
    if now >= deadline then return finish('error=timeout_' .. phase) end
    local mode = interfaces.UI.getMode()
    if origin and phase ~= 'travel' then
        if not unchanged() then return finish('error=changed_origin_or_gold') end
        if phase == 'settle' then
            if mode ~= 'Dialogue' then return finish('error=lost_dialogue') end
            if now - returned >= 0.5 then return finish('done') end
        end
    end
    if phase == 'ready' and not mode and not core.isWorldPaused() then
        if not carrier:isValid() or carrier.cell ~= self.cell or not self.cell.isExterior
            or carrier.recordId ~= 'darvame hleran' then return finish('error=wrong_carrier') end
        local distance = (self.position - carrier.position):length()
        if distance > 180 then return finish('error=out_of_range') end
        sample('before', string.format(' range=%.3f', distance))
        phase = 'opening'
        if scenario == 'travel' then
            interfaces.UI.setMode('Dialogue', {target=carrier})
        else
            origin = self.position
            if not unchanged() then return finish('error=wrong_origin_or_gold') end
            carrier:activateBy(self)
        end
    elseif scenario == 'travel' and phase == 'opening' and mode == 'Dialogue' then
        phase = 'travel'
        print('[HARNESS_TRAVEL] dialogue')
    elseif phase == 'travel' and self.cell and self.cell.isExterior and self.cell.name == 'Balmora' then
        -- Allow the engine to finish adjusting the actor to the ground.
        arrival = arrival or now
        if now - arrival >= 0.4 then
            if scenario == 'cancel' and types.Actor.inventory(self.object):countOf('gold_001') >= opening then
                return finish('error=missing_payment')
            end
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
        UiModeChanged = onMode,
        HarnessTravelWatch = function(data)
            deadline, phase, arrival = data.deadline, 'setup', nil
            origin, returned = nil, nil
        end,
        HarnessTravelOpen = function(data)
            if deadline and phase == 'setup' then
                carrier, phase = data.carrier, 'ready'
            end
        end,
    },
}
