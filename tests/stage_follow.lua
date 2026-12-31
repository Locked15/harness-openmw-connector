-- Disposable test scene only. Position the player before the trial. Never move the NPC.
local world = require('openmw.world')
local types = require('openmw.types')
local core = require('openmw.core')
local util = require('openmw.util')
local subject = require('scripts.harness.trial_actor')
local since, ready
local function update()
    if ready then return end
    local now = core.getRealTime()
    if not since then since = now end
    if now-since < 1 then return end
    local player = world.players[1]
    if not player then return end
    for _,actor in ipairs(world.activeActors) do
        if types.NPC.objectIsInstance(actor) and actor.recordId==subject then
            -- A friendly disposition is a fixture input, never a result of a command.
            types.NPC.setBaseDisposition(actor,player,95)
            local disposition = types.NPC.getDisposition(actor,player)
            print(('[FOLLOW_SETUP] disposition=%d'):format(disposition))
            local offset = subject == 'eldafire' and util.vector3(0,350,20) or util.vector3(490,0,20)
            local dest = actor.position + offset
            player:teleport(actor.cell,dest)
            ready = true
            print('[FOLLOW_FIXTURE] player placed before trial')
            return
        end
    end
end
return {engineHandlers={onUpdate=update}}
