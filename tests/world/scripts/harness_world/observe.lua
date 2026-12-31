-- Read native world state on the player thread, including paused dialogue frames.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local nearby = require('openmw.nearby')
local interfaces = require('openmw.interfaces')
local mode = require('scripts.harness_world.mode')
local record = mode == 'throw' and 'misc_com_wood_cup_01' or 'iron war axe'
local deadline, phase, smith, reference, initial, changed

local function finish(message)
    deadline = nil
    print('[HARNESS_WORLD] ' .. message)
    core.quit()
end

local function itemInWorld()
    local found
    for _, object in ipairs(nearby.items) do
        if object:isValid() and object.enabled and object.cell == self.cell and object.recordId == record then
            if found or object.id ~= reference or object.count ~= 1 then return nil, 'wrong_instance' end
            found = object
        end
    end
    return found
end

local function sample(stage, item, inventory)
    local pos = item and item.position
    local point = pos and string.format('%.4f,%.4f,%.4f', pos.x, pos.y, pos.z) or '-'
    local owner = item and item.owner.recordId or '-'
    if owner == '' then owner = '-' end
    local health = types.Actor.stats.dynamic.health(smith).current
    print(string.format('[HARNESS_WORLD] %s actor=%s target=%s record=%s ref=%s owner=%s pos=%s world=%d inv=%d hp=%.5f dead=%d range=%.3f reach=%.3f',
        stage, smith.recordId, smith.id, record:gsub(' ', '_'), item and item.id or '-', owner, point,
        item and item.count or 0, inventory, health, types.Actor.isDead(smith) and 1 or 0,
        (self.position - smith.position):length(), pos and (self.position - pos):length() or -1))
end

local function frame()
    if not deadline then return end
    local now = core.getRealTime()
    if now >= deadline then return finish('error=timeout_' .. phase) end
    if phase == 'setup' then return end
    if not self.cell or self.cell.name ~= 'Balmora, Meldor: Armorer' or not smith:isValid()
        or smith.cell ~= self.cell or smith.recordId ~= 'meldor' then return finish('error=wrong_scene') end
    local ui = interfaces.UI
    local item, err = itemInWorld()
    if err then return finish('error=' .. err) end
    local inventory = types.Actor.inventory(self.object):countOf(record)
    if phase == 'ready' and not ui.getMode() and not core.isWorldPaused() then
        if not item or inventory ~= 0 then return finish('error=wrong_baseline') end
        local range = (self.position - smith.position):length()
        if range > (mode == 'throw' and 200 or 100) or (self.position - item.position):length() > 180 then
            return finish('error=out_of_range')
        end
        initial = item.position
        sample('before', item, inventory)
        phase = 'opening'
        ui.setMode('Dialogue', {target=smith})
    elseif phase == 'opening' and ui.getMode() == 'Dialogue' then
        phase = 'action'
        print('[HARNESS_WORLD] dialogue')
    elseif phase == 'action' then
        local moved = mode == 'throw' and item and inventory == 0 and (item.position - initial):length() > 0.01
        local taken = mode ~= 'throw' and not item and inventory == 1
        if moved or taken then
            changed = changed or now
            if now - changed >= 2 then
                sample('after', item, inventory)
                finish('done')
            end
        else
            changed = nil
        end
    end
end

return {
    engineHandlers = {
        onFrame = frame,
        onLoad = function() deadline = nil end,
    },
    eventHandlers = {
        HarnessWorldWatch = function(data)
            deadline, phase, changed = data.deadline, 'setup', nil
        end,
        HarnessWorldOpen = function(data)
            if deadline and phase == 'setup' then
                smith, reference, phase = data.smith, data.item.id, 'ready'
            end
        end,
    },
}
