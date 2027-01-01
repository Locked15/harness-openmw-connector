-- The victim passively observes the engine event. This script never emits Hit.
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local ai = require('openmw.interfaces').AI
local geometry = require('scripts.harness_tavern.geometry')
local scene, hold, calm

local function hit(data)
    if not scene or calm or data.attacker ~= scene.player then return end
    local bare = data.weapon == nil and data.sourceType == 'melee'
    local damage = data.damage or {}
    print(('[TAVERN] stage=Hit actor=%s attacker=%s melee_unarmed=%s successful=%s health=%.3f fatigue=%.3f')
        :format(self.id,data.attacker.id,tostring(bare),tostring(data.successful),
            damage.health or 0,damage.fatigue or 0))
    local valid = scene.target == self.object and geometry('impact',scene)
    scene.player:sendEvent('TavernContact', {
        target=self.object, bare=bare, valid=valid, successful=data.successful,
        hp=damage.health or 0, fatigue=damage.fatigue or 0,
    })
end

local function update()
    if not scene then return end
    if core.getRealTime() > scene.deadline then scene = nil; return end
    if hold then
        -- Keep the staged poses only until the attack resolves.
        self.controls.movement, self.controls.sideMovement, self.controls.yawChange = 0, 0, 0
    end
    if calm then
        ai.filterPackages(function(p)
            if p.type == 'Combat' and p.target == scene.player then
                print('[TAVERN] stage=test_stop_combat actor='..self.id)
                return false
            end
            return true
        end)
    end
end

return {
    eventHandlers = {
        TavernPrepare = function(d)
            if self.cell ~= d.player.cell or self.cell.name ~= 'Balmora, Eight Plates'
                or not types.Player.objectIsInstance(d.player) then return end
            scene, hold, calm = d, self.object == d.front or self.object == d.back or self.object == d.target, false
            d.player:sendEvent('TavernReady',{actor=self.object})
        end,
        Hit = hit,
        TavernInterview = function()
            if scene and scene.walk then hold,calm = false,true end
        end,
    },
    engineHandlers = {
        onLoad = function() scene = nil end,
        onUpdate = update,
    },
}
