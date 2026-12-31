-- Independent observer. Never install, remove or otherwise change AI packages.
local ai = require('openmw.interfaces').AI
local self = require('openmw.self')
local types = require('openmw.types')
local core = require('openmw.core')
local player, previous, last, restored

local function update()
    if not player then return end
    if not player:isValid() or not types.Player.objectIsInstance(player) or types.Actor.isDead(self)
        or types.Actor.isDead(player) or not player.cell or not player.cell.isExterior then
        player = nil
        print('[HARNESS_ESCORT] error=lost_actor')
        return
    end
    local package = ai.getActivePackage()
    local mode = package and package.type or 'Idle'
    local now = core.getSimulationTime()
    local target = package and package.target
    local count = 0
    ai.forEachPackage(function(p) if p.type == 'Follow' then count = count + 1 end end)
    if mode == 'Follow' and (not target or target.id ~= player.id or count ~= 1)
        or mode ~= 'Follow' and count ~= 0 then
        print('[HARNESS_ESCORT] error=unexpected_follow')
        player = nil
        return
    end
    if previous == 'Follow' and mode == 'Wander' then restored = now end
    if previous == mode and now - last < 0.25 then return end
    local n, p = self.position, player.position
    print(('[HARNESS_ESCORT] sample t=%.3f mode=%s target=%s player=%s npc=%.2f,%.2f,%.2f pos=%.2f,%.2f,%.2f')
        :format(now, mode, target and target.id or '-', player.id, n.x, n.y, n.z, p.x, p.y, p.z))
    previous, last = mode, now
    if restored and now - restored >= 1 and mode == 'Wander' then
        player:sendEvent('HarnessEscortRestored', {})
        player = nil
    end
end

return {
    engineHandlers = {
        onUpdate = update,
        onLoad = function() player = nil end,
    },
    eventHandlers = {
        HarnessEscortObserve = function(data)
            if self.recordId ~= 'fargoth' then return end
            player, previous, last, restored = data.player, nil, nil, nil
        end,
    },
}
