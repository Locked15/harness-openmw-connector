-- New disposable game only. Never change stock, health or the NPC's position.
local world = require('openmw.world')
local types = require('openmw.types')
local core = require('openmw.core')
local util = require('openmw.util')
local pickup = require('scripts.harness_free.mode') == 'pickup'
local started, aimed, placed, attempt
local function update()
    if not started then return end
    local now = core.getRealTime()
    if now - started < 1.3 then return end
    local player = world.players[1]
    if not player then return end
    if pickup then
        local cup = world.createObject('misc_com_wood_cup_01', 1)
        cup:teleport(player.cell, player.position + util.vector3(0, 76, 25), {onGround=true})
        player:sendEvent('FreeTarget', {target=cup})
        started = nil
        return
    end
    if aimed and now - aimed > 1 then
        started = nil
        player:sendEvent('FreeReady', {})
        return
    end
    if aimed or attempt >= 8 then return end
    for _, actor in ipairs(world.activeActors) do
        if actor.recordId == 'arrille' and actor.cell == player.cell and not types.Actor.isDead(actor) then
            if not placed then
                placed = true
                world.createObject('gold_001',1000):moveInto(types.Actor.inventory(player))
            end
            local angle = attempt * math.pi/4
            local offset = util.vector3(103*math.sin(angle), 103*math.cos(angle), 8)
            player:teleport(actor.cell, actor.position + offset, {rotation=util.transform.rotateZ(math.pi-angle),onGround=true})
            player:sendEvent('FreeTarget', {target=actor})
            started,attempt = now,attempt+1
            return
        end
    end
end
return {
    engineHandlers = {
        onNewGame=function() started,aimed,placed,attempt=core.getRealTime(),nil,nil,0 end,
        onLoad=function() started=nil end,
        onUpdate=update,
    },
    eventHandlers = {ZdorpgTargetChanged=function(data)
        aimed = data.npcId=='arrille' and core.getRealTime() or nil
    end}
}
