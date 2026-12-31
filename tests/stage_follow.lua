-- Disposable test scene only. Position the player before the trial. Never move the NPC.
local world = require('openmw.world')
local types = require('openmw.types')
local core = require('openmw.core')
local util = require('openmw.util')
local since, ready
local function update()
    if ready then return end
    local now = core.getRealTime()
    if not since then since = now end
    if now-since < 1 then return end
    local player = world.players[1]
    if not player then return end
    for _,actor in ipairs(world.activeActors) do
        if types.NPC.objectIsInstance(actor) and actor.recordId=='fargoth' then
            local dest = actor.position + util.vector3(420,0,20)
            player:teleport(actor.cell,dest)
            ready = true
            print('[FOLLOW_FIXTURE] player placed before trial')
            return
        end
    end
end
return {engineHandlers={onUpdate=update}}
