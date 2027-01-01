-- Only for a disposable --skip-menu --start "Seyda Neen" profile.
local core = require('openmw.core')
local types = require('openmw.types')
local world = require('openmw.world')
local util = require('openmw.util')
local scenario = require('scripts.harness_travel.mode')
local grant = scenario == 'poor' and 0 or 1000

local started, player, carrier, initialGold
local function fail(reason)
    started = nil
    print('[HARNESS_TRAVEL] error=' .. reason)
    core.quit()
end

local function setup()
    if not started then return end
    local now = core.getRealTime()
    if now - started > 20 then return fail('setup_timeout') end
    if not player then
        local candidate = world.players[1]
        if not candidate or not candidate:isValid() or not candidate.cell then return end
        if not candidate.cell.isExterior or candidate.cell.name ~= 'Seyda Neen' then
            return fail('wrong_start')
        end
        player = candidate
        player:sendEvent('HarnessTravelWatch', {deadline = started + 90})
    end
    if not carrier then
        for _, actor in ipairs(world.activeActors) do
            if actor.recordId == 'darvame hleran' and actor.enabled and not types.Actor.isDead(actor) then
                if carrier then return fail('ambiguous_carrier') end
                carrier = actor
            end
        end
        if not carrier then return end
        local record = types.NPC.record(carrier)
        if not record.servicesOffered.Travel then return fail('no_service') end
        local destination
        for _, route in ipairs(record.travelDestinations) do
            local cell = world.getCellById(route.cellId)
            if cell and cell.isExterior and cell.name == 'Balmora' then
                if destination then return fail('ambiguous_route') end
                destination = route.position
            end
        end
        if not destination then return fail('no_route') end
        local inventory = types.Actor.inventory(player)
        initialGold = inventory:countOf('gold_001')
        if scenario ~= 'travel' and initialGold ~= 0 then return fail('initial_gold') end
        print(string.format('[HARNESS_TRAVEL] route npc=darvame_hleran destination=Balmora x=%.3f y=%.3f z=%.3f initial=%d',
            destination.x, destination.y, destination.z, initialGold))
        -- This is the only scene setup. No movement or payments after this.
        if grant > 0 then world.createObject('gold_001', grant):moveInto(inventory) end
        player:teleport(carrier.cell, carrier.position + util.vector3(0, -96, 8), {onGround=true})
        return
    end
    if now - started < 4 or core.isWorldPaused() then return end
    if not carrier:isValid() or player.cell ~= carrier.cell then return fail('lost_carrier') end
    if scenario ~= 'travel' then
        -- Recheck after teleport, once the new exterior cells have loaded.
        local found = false
        for _, actor in ipairs(world.activeActors) do
            if actor.recordId == 'darvame hleran' and actor.enabled and not types.Actor.isDead(actor) then
                if found or actor ~= carrier then return fail('ambiguous_carrier') end
                found = true
            end
        end
        if not found then return fail('lost_carrier') end
    end
    local gold = types.Actor.inventory(player):countOf('gold_001')
    if gold ~= initialGold + grant then return fail('setup_gold') end
    started = nil
    player:sendEvent('HarnessTravelOpen', {carrier=carrier})
end

return {
    engineHandlers = {
        onNewGame = function()
            print('[HARNESS_TRAVEL] start')
            started = core.getRealTime()
            player, carrier, initialGold = nil, nil, nil
        end,
        onLoad = function() started = nil end,
        onUpdate = setup,
    },
}
