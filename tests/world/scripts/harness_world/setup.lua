-- Only arm a fresh, disposable --skip-menu --start "Balmora, Meldor: Armorer" game.
local core = require('openmw.core')
local types = require('openmw.types')
local util = require('openmw.util')
local world = require('openmw.world')
local mode = require('scripts.harness_world.mode')
local cellName = 'Balmora, Meldor: Armorer'
local record = mode == 'throw' and 'misc_com_wood_cup_01' or 'iron war axe'
local started, player, smith, item, placed

local function fail(reason)
    started = nil
    print('[HARNESS_WORLD] error=' .. reason)
    core.quit()
end

local function setup()
    if not started then return end
    local now = core.getRealTime()
    if now - started > 20 then return fail('setup_timeout') end
    if not player then
        local p = world.players[1]
        if not p or not p:isValid() or not p.cell then return end
        if p.cell.isExterior or p.cell.name ~= cellName then return fail('wrong_start') end
        player = p
        player:sendEvent('HarnessWorldWatch', {deadline = started + 90})
    end
    if not placed then
        for _, actor in ipairs(world.activeActors) do
            if actor.recordId == 'meldor' and actor.cell == player.cell
                and actor.enabled and not types.Actor.isDead(actor) then
                if smith then return fail('ambiguous_actor') end
                smith = actor
            end
        end
        if not smith then return end
        if types.Actor.inventory(player):countOf(record) ~= 0 then return fail('existing_inventory') end
        for _, object in ipairs(player.cell:getAll()) do
            if object.recordId == record and object.enabled then return fail('existing_item') end
        end
        -- Only these initial placements mutate the scene. The player faces south
        -- in the clear strip behind the shop counter. Nothing sets HP or skills.
        local range = mode == 'throw' and 155 or 85
        player:teleport(smith.cell, smith.position + util.vector3(0,range,8),
            {rotation=util.transform.rotateZ(math.pi), onGround=true})
        item = world.createObject(record, 1)
        if mode == 'take' then item.owner.recordId = smith.recordId end
        item:teleport(smith.cell, smith.position + util.vector3(0,range-40,8), {onGround=true})
        placed = now
        return
    end
    if now - placed < 3 or core.isWorldPaused() then return end
    if not smith:isValid() or smith.cell ~= player.cell then return fail('lost_actor') end
    if not item:isValid() or not item.enabled or item.cell ~= player.cell or item.count ~= 1 then
        return fail('placement')
    end
    if (item.owner.recordId or '') ~= (mode == 'take' and 'meldor' or '') then
        return fail('ownership')
    end
    started = nil
    player:sendEvent('HarnessWorldOpen', {smith=smith, item=item})
end

return {
    engineHandlers = {
        onNewGame = function()
            if mode ~= 'take' and mode ~= 'throw' and mode ~= 'strike' then return fail('mode') end
            print('[HARNESS_WORLD] start mode=' .. mode)
            started = core.getRealTime()
            player, smith, item, placed = nil, nil, nil, nil
        end,
        onLoad = function() started = nil end,
        onUpdate = setup,
    },
}
