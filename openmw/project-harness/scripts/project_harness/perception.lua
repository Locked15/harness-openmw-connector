-- PLAYER only. These are conservative sensory estimates, not the engine's
-- crime witnesses. Commit observations only after verifying the action itself.
local self = require('openmw.self')
local nearby = require('openmw.nearby')
local types = require('openmw.types')
local util = require('openmw.util')
local Actor = types.Actor
local M = {}

-- OpenMW units. Fine hand movements require a closer view than a melee hit.
local SIGHT, DETAIL, NOISE = 700, 420, 175
local FORWARD = util.vector3(0, 1, 0)
local MAX_SCAN, MAX_CHECK, MAX_RESULTS = 128, 48, 32

local function present(obj, cell)
    return obj:isValid() and obj.enabled and obj.cell == cell
end

local function activePlayer(player)
    return self:isActive() and player == self.object and player:isValid() and player.enabled
        and player.cell and types.Player.objectIsInstance(player) and not Actor.isDead(player)
end

local function conscious(npc)
    return types.NPC.objectIsInstance(npc) and Actor.isInActorsProcessingRange(npc)
        and not Actor.isDead(npc) and not Actor.getKnockedDown(npc) and Actor.canMove(npc)
end

local function exposed(person)
    local effects = Actor.activeEffects(person)
    return effects:getEffect('invisibility').magnitude <= 0
        and effects:getEffect('chameleon').magnitude <= 0
end

local function point(person, factor)
    local half = Actor.getPathfindingAgentBounds(person).halfExtents.z
    assert(half > 0 and half < math.huge)
    return person.position + util.vector3(0, 0, half * factor)
end

-- Sneak input is available to PLAYER; the internal detection roll is not.
local function playerPoint(player)
    if self.controls.sneak == false and exposed(player) and not types.NPC.isWerewolf(player) then
        return point(player, 1.4)
    end
end

local function eyes(npc)
    if Actor.activeEffects(npc):getEffect('blind').magnitude <= 0 then
        return point(npc, 1.7), npc.rotation:apply(FORWARD)
    end
end

local function sees(observer, origin, facing, target, destination, radius)
    if not origin or not destination then return false end
    local offset = destination - origin
    local distance = offset:length()
    -- A 120-degree cone around the actor's forward direction.
    if not (distance > 0 and distance <= radius and facing:dot(offset) >= 0.5 * distance) then
        return false
    end
    local ray = nearby.castRay(origin, destination, {ignore=observer})
    assert(type(ray.hit)=='boolean')
    return not ray.hit or ray.hitObject == target
end

local function identify(observer, player)
    if not activePlayer(player) or observer == player or not present(observer, player.cell)
        or not conscious(observer) then return false end
    local origin, facing = eyes(observer)
    return sees(observer, origin, facing, player, playerPoint(player), SIGHT)
end

function M.identifies(observer, player)
    local ok, known = pcall(identify, observer, player)
    return ok and known == true
end

local function collect(player, focus, verb)
    local results = {}
    if not activePlayer(player) or focus == player or not present(focus, player.cell) then
        return results
    end
    local impact = verb == 'hit'
    local event, radius
    if impact then
        if not types.NPC.objectIsInstance(focus) or Actor.isDead(focus) then return results end
        if exposed(focus) then event = point(focus, 1.15) end
        radius = SIGHT
    elseif verb == 'take' then
        if not types.Item.objectIsInstance(focus) or focus.parentContainer or not (focus.count > 0) then
            return results
        end
        event, radius = focus.position + util.vector3(0, 0, 3), DETAIL
    else
        return results
    end
    local person = playerPoint(player)
    if not impact and not person then return results end

    -- Bound work even in crowded modded cells: at most two rays per observer.
    local checked, visited, actors = 0, {}, nearby.actors
    for i=1,math.min(#actors, MAX_SCAN) do
        local npc = actors[i]
        if npc ~= player and npc ~= focus and present(npc, player.cell) and not visited[npc.id] then
            local distance = (npc.position - focus.position):length()
            if distance <= radius and conscious(npc) then
                visited[npc.id] = true
                checked = checked + 1
                local origin, facing = eyes(npc)
                local sense
                if sees(npc, origin, facing, focus, event, radius) then
                    if sees(npc, origin, facing, player, person, radius) then
                        sense = 'seen'
                    elseif impact then
                        sense = 'glimpse'
                    end
                elseif impact and distance <= NOISE then
                    sense = 'heard'
                end
                if sense then results[#results+1] = {actor=npc, sense=sense} end
                if checked >= MAX_CHECK or #results >= MAX_RESULTS then break end
            end
        end
    end
    return results
end

function M.snapshot(player, focus, verb)
    local ok, results = pcall(collect, player, focus, verb)
    return ok and results or {}
end

return M
