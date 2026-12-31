-- In a synthetic bench session, sample the engine's active voice flag.
local core = require('openmw.core')
local world = require('openmw.world')
local types = require('openmw.types')
local seen, active, last = false, false, 0
local function onUpdate()
    local now = core.getRealTime()
    if now-last < 0.1 then return end
    last = now
    for _,actor in ipairs(world.activeActors) do
        if actor.recordId == 'arrille' and types.NPC.objectIsInstance(actor) then
            if not seen then
                seen = true
                print('[HARNESS_BENCH] arrille active')
            end
            local ok, state = pcall(core.sound.isSayActive, actor)
            if ok and active ~= state then
                active = state
                print('[HARNESS_BENCH] voice_active=' .. tostring(active))
            end
            return
        end
    end
end
return {engineHandlers = {onUpdate = onUpdate}}
