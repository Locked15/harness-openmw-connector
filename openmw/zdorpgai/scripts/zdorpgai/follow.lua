-- Project Harness. Optional NPC script, loaded by harness-follow.omwscripts only.
local core = require('openmw.core')
local interfaces = require('openmw.interfaces')
local self = require('openmw.self')
local types = require('openmw.types')

local job, consultation
local lastSession, lastId
local function distance(a, b)
    return math.sqrt((a.x-b.x)^2 + (a.y-b.y)^2 + (a.z-b.z)^2) / 70
end

-- OpenMW 0.52 exposes no package ID. A new Follow is allowed only
-- after a scan finds no other Follow. Stop on any loss of ownership.
local function onlyFollow(state)
    local count, candidate = 0, nil
    interfaces.AI.forEachPackage(function(p)
        if p.type == 'Follow' then
            count = count + 1
            if p.target and p.target.id == state.playerId then candidate = p end
        end
    end)
    if count ~= 1 or (state.identity and candidate ~= state.identity) then return nil end
    return candidate
end

local function removeOwned(state)
    if not onlyFollow(state) then return false end
    local removed = false
    interfaces.AI.filterPackages(function(p)
        if p.type == 'Follow' and p.target and p.target.id == state.playerId
            and (not state.identity or p == state.identity) then
            removed = true
            return false
        end
        return true
    end)
    return removed
end

local function activeMode()
    local package = interfaces.AI.getActivePackage()
    return package and package.type or 'Idle'
end

local function report(state, err, meters, ended, evidence)
    core.sendGlobalEvent('HarnessMovement', {
        npc = self.object, sessionId = state.sessionId, owner = state.owner, id = state.id,
        error = err, followsPlayer = not err and not state.stop,
        displacementMeters = meters, ended = ended,
        resumePackage = state.resumePackage, stopEvidence = evidence,
    })
end

local function retire(reason)
    local old = job
    job = nil
    if old then
        if not old.stop then removeOwned(old) end
        local moved = self:isActive() and distance(old.origin, self.position) or nil
        report(old, reason, moved, true)
    end
end

local function safe(player, owner)
    local ai = interfaces.AI
    if not ai or not self:isActive() or core.isWorldPaused() or ai.isFleeing()
        or not player:isValid() or not types.Player.objectIsInstance(player)
        or not self.cell or player.cell ~= self.cell or distance(self.position, player.position) >= 15
        or not types.Actor.canMove(self.object) then return false end
    for _, actor in ipairs({self.object, player}) do
        if not actor.enabled or types.Actor.isDead(actor)
            or types.Actor.getStance(actor) ~= types.Actor.STANCE.Nothing then return false end
    end
    local available = true
    ai.forEachPackage(function(p)
        if p.type ~= 'Wander' and not (owner and p.type == 'Follow') then available = false end
    end)
    return available
end

local function following(state)
    local ai = interfaces.AI
    local p = onlyFollow(state)
    if not p or ai.getActiveTarget('Follow') ~= state.player then return false end
    if not state.checked then
        -- Some bindings return a fresh wrapper for each enumeration.
        if p == onlyFollow(state) then state.identity = p end
        state.checked = true
    end
    return true
end

local function consult(data)
    if type(data.sessionId) ~= 'string' or data.sessionId:sub(1,3) ~= 'h1-'
        or core.getRealTime() >= data.validUntil then return end
    consultation = nil
    local ok, available = pcall(safe, data.player)
    local busy
    if ok then
        busy = job ~= nil or not available
        if not busy then consultation = data end
    end
    core.sendGlobalEvent('HarnessAvailability', {
        npc = self.object, sessionId = data.sessionId, snapshotId = data.snapshotId, busy = busy,
    })
end

local function move(data)
    local now = core.getRealTime()
    if type(data.sessionId) ~= 'string' or data.sessionId:sub(1,3) ~= 'h1-'
        or (lastSession == data.sessionId and data.id <= lastId) then return end
    lastSession, lastId = data.sessionId, data.id
    if now >= data.validUntil or now >= data.deadline then
        return report(data, 'expired')
    end
    local resume
    if data.stop then
        if not job or job.stop or not job.confirmed or data.sessionId ~= job.sessionId
            or data.owner ~= job.owner or not following(job) then return report(data, 'not_owned') end
        if not safe(data.player, job) then return report(data, 'unsafe') end
        resume = job.resumePackage
        if not removeOwned(job) then return report(data, 'not_owned') end
        job = nil
    elseif job or data.owner ~= data.id then
        return report(data, 'busy')
    else
        local view = consultation
        consultation = nil
        if not view or view.player ~= data.player or view.sessionId ~= data.sessionId
            or view.snapshotId ~= data.snapshotId or now >= view.validUntil
            or (data.reason ~= 'favor' and data.reason ~= 'brief_help'
                and data.reason ~= 'known_theft' and data.reason ~= 'inspect') then
            return report(data, 'no_agreement')
        end
    end
    if not safe(data.player) then return report(data, 'unsafe') end
    local mode = activeMode()
    if (mode ~= 'Idle' and mode ~= 'Wander') or (data.stop and mode ~= resume) then
        return report(data, 'package_changed')
    end
    job = {
        sessionId = data.sessionId, owner = data.owner, id = data.id, stop = data.stop,
        deadline = data.deadline, player = data.player,
        cell = self.cell, origin = self.position, since = now, resumePackage = mode,
    }
    if not job.stop then
        job.playerId = data.player.id
        local ok = pcall(interfaces.AI.startPackage, {
            type = 'Follow', target = job.player, cancelOther = false, isRepeat = false,
            duration = 1,  -- Saved duration is integer game hours. Also expire after 30 real seconds.
        })
        if not ok then
            job = nil
            report(data, 'start_failed')
        end
    end
end

local function update()
    if not job then return end
    local now = core.getRealTime()
    if now >= job.deadline then return retire('timeout') end
    if self.cell ~= job.cell or not safe(job.player, not job.stop and job) then return retire('unsafe') end
    local moved = distance(job.origin, self.position)
    if job.stop then
        -- safe() scans the entire queue each update. During Stop it permits
        -- only Wander or an empty queue, so no hidden Follow can survive.
        local mode = activeMode()
        if mode ~= job.resumePackage then return retire('package_changed') end
        if mode == 'Idle' and moved > 0.02 then
            job.origin, job.since = self.position, now
        elseif now - job.since >= 0.4 then
            report(job, nil, moved, nil, {
                previousPackage = 'Follow', resumePackage = job.resumePackage,
                activePackage = mode, followAbsent = true, observedSeconds = now - job.since,
            })
            job = nil
        end
    elseif not following(job) then
        retire('package_changed')
    elseif not job.confirmed then
        -- Project the NPC's own motion toward the player. A player walking
        -- up to a stationary NPC must never count as a successful Follow.
        local target = job.player.position
        local progress = distance(job.origin, target) - distance(self.position, target)
        if progress > 0.1 then
            job.confirmed, job.deadline = true, now + 30
            report(job, nil, moved)
        end
    end
end

return {
    eventHandlers = {
        HarnessConsult = consult,
        HarnessMove = move,
        HarnessEndFollow = function(data)
            if job and data.sessionId == job.sessionId and data.owner == job.owner then retire('cancelled') end
        end,
    },
    engineHandlers = {
        onUpdate = update,
        onInactive = function() consultation = nil retire('inactive') end,
        -- Never transfer ownership across loads. A saved package has its
        -- own finite game-time duration, independent of this script.
        onLoad = function() job, consultation, lastSession, lastId = nil, nil, nil, nil end,
    },
}
