-- Disposable new game in Seyda Neen. Only the player is ever teleported.
local world = require('openmw.world')
local types = require('openmw.types')
local core = require('openmw.core')
local util = require('openmw.util')
local started, player, fargoth, placed, ready

local function fail(reason)
    started, ready = nil, false
    print('[HARNESS_ESCORT] error=' .. reason)
    core.quit()
end

local function setup()
    if not started then return end
    local now = core.getRealTime()
    if now - started > 15 then return fail('setup_timeout') end
    if not player then
        player = world.players[1]
        if not player then return end
        player:sendEvent('HarnessEscortWatch', {deadline=started + 55})
    end
    if now - started < 2 or not player.cell then return end
    if not fargoth then
        if not player.cell.isExterior or player.cell.name ~= 'Seyda Neen' then return fail('wrong_start') end
        for _, actor in ipairs(world.activeActors) do
            if actor.recordId == 'fargoth' and actor.enabled and not types.Actor.isDead(actor) then
                if fargoth then return fail('ambiguous_actor') end
                fargoth = actor
            end
        end
        if not fargoth then return end
        types.NPC.setBaseDisposition(fargoth, player, 95)
        player:teleport(fargoth.cell, fargoth.position + util.vector3(96, 0, 20), {onGround=true})
        fargoth:sendEvent('HarnessEscortObserve', {player=player})
        placed = now
        return
    end
    if now - placed < 0.4 then return end
    if not fargoth:isValid() or fargoth.cell ~= player.cell then return fail('lost_actor') end
    local speech = types.NPC.stats.skills.speechcraft(player).modified
    local disposition = types.NPC.getDisposition(fargoth, player)
    print(('[HARNESS_ESCORT] setup disposition=%.1f speech=%.1f'):format(disposition, speech))
    ready, started = true, nil
    player:sendEvent('HarnessEscortOpen', {actor=fargoth})
end

local function withdraw()
    if not ready or not fargoth:isValid() or fargoth.cell ~= player.cell then return fail('invalid_exit') end
    ready = false
    player:teleport(fargoth.cell, fargoth.position + util.vector3(490, 0, 20), {onGround=true})
    print('[HARNESS_ESCORT] withdraw')
end

return {
    engineHandlers = {
        onNewGame = function()
            started, player, fargoth, ready = core.getRealTime(), nil, nil, false
            print('[HARNESS_ESCORT] start')
        end,
        onLoad = function() started, ready = nil, false end,
        onUpdate = setup,
    },
    eventHandlers = {HarnessEscortWithdraw = withdraw},
}
