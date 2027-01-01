-- Only a fresh --skip-menu --start "Seyda Neen" game can arm this fixture.
local core = require('openmw.core')
local types = require('openmw.types')
local world = require('openmw.world')
local util = require('openmw.util')
local started, player, authorized

local function fail(reason)
    started = nil
    print('[HARNESS_CHRONICLE] stage=error source=setup reason=' .. reason)
    core.quit()
end

local function update()
    local elapsed = core.getRealTime() - started
    if elapsed > 60 then return fail('setup_timeout') end
    if not player then
        local p = world.players[1]
        if not p or not p:isValid() or not p.cell then return end
        if not p.cell.isExterior or p.cell.name ~= 'Seyda Neen' then return fail('wrong_start') end
        player = p
        player:sendEvent('ChronicleNewGame', {})
    end
    -- Wait for the empty-profile check in MENU and any initial game pause.
    if not authorized or elapsed < 1.5 or core.isWorldPaused() then return end
    local target
    for _, actor in ipairs(world.activeActors) do
        if actor.recordId == 'fargoth' and actor.enabled and not types.Actor.isDead(actor) then
            if target then return fail('ambiguous_actor') end
            target = actor
        end
    end
    if not target or not target.cell then return end
    if not target.cell.isExterior or target.cell.name ~= 'Seyda Neen' then return fail('wrong_area') end
    -- The only teleport. Neither NPCs nor inventory are modified.
    started = nil
    player:teleport(target.cell, target.position + util.vector3(0, -72, 8),
        {rotation=util.transform.rotateZ(0), onGround=true})
    player:sendEvent('ChroniclePlaced', {id=target.id})
end

return {
    engineHandlers = {
        onNewGame=function()
            started, player, authorized = core.getRealTime(), nil, false
            print('[HARNESS_CHRONICLE] stage=new_game')
        end,
        onLoad=function() started = nil end,
        onUpdate=function()
            if started and not pcall(update) then fail('setup_exception') end
        end,
    },
    eventHandlers = {
        ChroniclePlace=function(data)
            if started and player and data.player == player then authorized = true end
        end,
    },
}
