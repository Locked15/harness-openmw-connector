-- Only the disposable new character is moved, once, before the first turn.
local world = require('openmw.world')
local types = require('openmw.types')
local core = require('openmw.core')
local util = require('openmw.util')
local started

local function update()
    if not started or core.getRealTime() - started < 1.3 then return end
    local player = world.players[1]
    if not player then return end
    for _, actor in ipairs(world.activeActors) do
        if actor.recordId == 'arrille' and actor.cell == player.cell and not types.Actor.isDead(actor) then
            started = nil
            player:teleport(actor.cell, actor.position + util.vector3(0, 103, 8),
                {rotation=util.transform.rotateZ(math.pi), onGround=true})
            player:sendEvent('BranchTarget', {target=actor})
            return
        end
    end
end

return {engineHandlers={
    onNewGame=function() started = core.getRealTime() end,
    onLoad=function() started = nil end,
    onUpdate=update,
}}
