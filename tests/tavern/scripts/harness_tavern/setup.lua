-- Only arm in a new game in the disposable English GOTY profile.
local core = require('openmw.core')
local world = require('openmw.world')
local types = require('openmw.types')
local mode = require('scripts.harness_tavern.mode')
local stage = require("scripts.harness_tavern.stage")
local started, state
local function report(role, a)
    local p = a.position
    print(('[TAVERN] role=%s id=%s record=%s xyz=%.1f,%.1f,%.1f yaw=%.2f'):format(
        role, a.id, a.recordId:gsub(' ', '_'), p.x, p.y, p.z, a.rotation:getYaw()))
end
local function setup()
    if core.getRealTime() - started < 0.6 then return end
    local p = world.players[1]
    if not p or not p.cell then return end
    assert(p.cell.name == 'Balmora, Eight Plates' and not p.cell.isExterior, 'wrong_cell')
    local actors = {}
    report('player', p)
    for _, a in ipairs(world.activeActors) do
        if a ~= p and a.enabled and a.cell == p.cell and types.NPC.objectIsInstance(a)
            and not types.Actor.isDead(a) then
            report('resident', a)
            actors[#actors + 1] = a
        end
    end
    local absent
    for _, a in ipairs(world.getCellByName('Balmora, Guild of Fighters'):getAll(types.NPC)) do
        if a.enabled and a.cell ~= p.cell and a.recordId:find('eydis', 1, true) then
            report('absent', a)
            absent = a
        end
    end
    started = nil
    if mode == 'survey' then return p:sendEvent('TavernSurvey', { actors = actors }) end
    assert(mode == 'hit' or mode == 'route','mode')
    state = stage.stage(p, actors, absent, mode)
end
local function run(fn, data)
    local ok, err = pcall(fn, state, data)
    if not ok or (started and core.getRealTime() - started > 12) then
        started,state = nil,nil
        print('[TAVERN] error=setup ' .. tostring(err))
        core.quit()
    end
end

return {
    eventHandlers = {
        TavernVerified = function(d) if state then run(stage.receipt,d) end end,
    },
    engineHandlers = {
        onNewGame = function() started,state = core.getRealTime(),nil end,
        onLoad = function() started,state = nil,nil end,
        onUpdate = function()
            if started then run(setup) elseif state then run(stage.tick) end
        end,
    },
}
