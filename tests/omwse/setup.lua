-- One disposable new game, only the player is moved.
local core = require('openmw.core')
local world = require('openmw.world')
local types = require('openmw.types')
local util = require('openmw.util')
local started, target
local function update()
    if not started or core.getRealTime()-started < 1.3 then return end
    local player=world.players[1]
    if not player then return end
    if target then
        started=nil
        if target:isValid() and player.cell==target.cell then
            target:activateBy(player)
            print('[EXT_TEST] activated')
        end
        return
    end
    for _,actor in ipairs(world.activeActors) do
        if actor.recordId=='arrille' and actor.cell==player.cell and not types.Actor.isDead(actor) then
            player:teleport(actor.cell,actor.position+util.vector3(0,103,8),{rotation=util.transform.rotateZ(math.pi),onGround=true})
            target,started=actor,core.getRealTime()
            return
        end
    end
end
return {engineHandlers={onNewGame=function() started=core.getRealTime() end,onLoad=function() started=nil end,onUpdate=update}}
