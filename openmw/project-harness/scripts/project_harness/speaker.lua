-- Session-only player context for the current native dialogue.
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local storage = require('openmw.storage')
local section = storage.playerSection('ProjectHarnessSpeaker')
section:setLifeTime(storage.LIFE_TIME.GameSession)
local actor, cell, suspended

local function clear()
    actor, cell, suspended = nil, nil, nil
    section:set('current', nil)
end

local function integer(read, fallback)
    local ok, value = pcall(read)
    if ok and type(value)=='number' and value >= -32768 and value <= 32767 then
        return (math.modf(value))
    end
    return fallback
end

local function route()
    -- ESM3 exterior IDs are serialized from the destination grid, not a localized name.
    for _, dest in ipairs(types.NPC.record(actor).travelDestinations) do
        if dest.cellId == 'Esm3ExteriorCell:-3:-3' then return true end
    end
    return false
end

local function valid()
    return actor and actor:isValid() and actor.enabled and types.NPC.objectIsInstance(actor)
        and not types.Actor.isDead(actor) and actor ~= self.object
        and cell and self.cell == cell and actor.cell == cell
end

local function changed(data)
    local previous, oldCell, travel = actor, cell, suspended
    clear()
    if data.newMode == 'Travel' and data.oldMode == 'Dialogue' and previous
        and data.arg == previous and ui.modes[#ui.modes-1] == 'Dialogue' then
        actor, cell, suspended = previous, oldCell, true
        return
    end
    if data.newMode ~= 'Dialogue' or ui.getMode() ~= 'Dialogue' then return end
    actor, cell = data.arg, self.cell
    if not actor and data.oldMode == 'Travel' and travel then actor, cell = previous, oldCell end
    if not valid() then return clear() end
    local player = self.object
    local ok, balmora = pcall(route)
    section:set('current', {
        speech=integer(function() return types.NPC.stats.skills.speechcraft(player).modified end),
        personality=integer(function() return types.Actor.stats.attributes.personality(player).modified end),
        reputation=integer(function() return types.NPC.stats.reputation(player).current end, 0),
        disposition=integer(function() return types.NPC.getDisposition(actor,player) end, 50),
        balmora=ok and balmora or false,
    })
end

clear()
return {
    eventHandlers={UiModeChanged=function(data)
        if not pcall(changed, data) then clear() end
    end},
    engineHandlers={onLoad=clear, onFrame=function()
        if actor and not suspended and ui.getMode() == 'Dialogue' and not valid() then clear() end
    end},
}
