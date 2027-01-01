-- Only the native trial submits questions and chooses Goodbye. This observer
-- never reads dialogue contents, native history, or any connector-owned data.
local core = require('openmw.core')
local storage = require('openmw.storage')
local self = require('openmw.self')
local nearby = require('openmw.nearby')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local widgets = require('openmw.ui')
local async = require('openmw.async')
local hasDebug, debug = pcall(require, 'openmw.debug')
local bus = storage.playerSection('HarnessChronicleTrial')
bus:setLifeTime(storage.LIFE_TIME.GameSession)
local phase, instance, actor, round, deadline, readyAt, shots, restored, receiver
local labels = {'first', 'after_first', 'from_A', 'from_B'}

local function mark(stage, extra)
    print(('[HARNESS_CHRONICLE] stage=%s round=%d branch=%s actor=%s%s'):format(
        stage, round or 0, labels[round] or 'setup', instance or 'none', extra or ''))
end

local function detach()
    if receiver then receiver:destroy(); receiver = nil end
end

local function finish(reason)
    if reason then mark('error', ' source=player reason=' .. reason)
    else mark('done') end
    phase = nil
    detach()
    core.quit()
end

local function newGame()
    if phase or bus:get('stage') then return finish('duplicate_start') end
    phase, deadline = 'new', core.getRealTime()+80
    bus:set('stage', 'new_game')
end

local function placed(data)
    if phase ~= 'placing' then return end
    if type(data.id) ~= 'string' or not data.id:match('^[@%w_%-]+$') then return finish('invalid_id') end
    instance = data.id
    bus:set('actor', instance)
    readyAt, phase = core.getRealTime()+0.5, 'settling'
    mark('placed')
end

-- Save only a test tag. A loader must observe the requested slot being restored;
-- the continued presence of the menu's session state alone proves nothing.
local function save()
    local stage = bus:get('stage')
    if phase == 'waiting' and (stage == 'saving_A' or stage == 'saving_B') then
        local slot = stage:sub(-1)
        mark('saving', ' slot=' .. slot)
        return {slot=slot, instance=instance}
    end
end

local function load(data)
    detach()
    phase, actor, instance, round, shots, readyAt = nil, nil, nil, nil, nil, nil
    local stage = bus:get('stage')
    if stage ~= 'loading_A' and stage ~= 'loading_B' then return end
    restored = stage:sub(-1)
    if not data or data.slot ~= restored or not data.instance or data.instance ~= bus:get('actor') then
        return finish('wrong_checkpoint')
    end
    instance, phase, deadline = data.instance, 'restoring', core.getRealTime()+60
    round = restored == 'A' and 3 or 4
end

local function findActor()
    for _, npc in ipairs(nearby.actors) do
        if npc:isValid() and npc.id == instance and npc.recordId == 'fargoth'
            and npc.enabled and npc.cell and npc.cell == self.cell and not types.Actor.isDead(npc) then
            return npc
        end
    end
end

local function onMode(data)
    if not phase then return end
    if data.newMode == 'Dialogue' then
        if phase ~= 'activating' or data.arg ~= actor or data.arg.id ~= instance then
            return finish('unexpected_dialogue')
        end
        phase = 'opening'
    elseif data.oldMode == 'Dialogue' then
        if phase ~= 'open' or data.newMode ~= nil then return finish('unexpected_exit') end
        if shots ~= 2 then return finish('missing_answer') end
        detach()
        phase, readyAt = 'leaving', core.getRealTime()+0.85
        mark('goodbye')
    end
end

local function capture(index, value)
    if not phase or value == '' then return end
    if phase ~= 'open' or index ~= round or ui.getMode() ~= 'Dialogue'
        or not ui.isWindowVisible('Dialogue') or not actor:isValid() or actor.id ~= instance then
        return finish('stale_signal')
    end
    local ordinal = (round-1)*2 + shots + 1
    if shots >= 2 or value ~= tostring(ordinal) then return finish('answer_order') end
    shots = shots + 1
    -- This is a request for the next frame, not proof of a completed image write.
    local ok = hasDebug and pcall(debug.takeScreenshot)
    mark('answer', (' ordinal=%d screenshot_requested=%d'):format(ordinal, ok and 1 or 0))
end

local function attach(index)
    shots = 0
    receiver = widgets.create{
        type=widgets.TYPE.TextEdit, name='Harness_Chronicle_Shot', layer='Windows',
        props={visible=false, ignorePointerEvents=true},
        events={textChanged=async:callback(function(value) capture(index, value) end)},
    }
end

local function frame()
    if not phase then return end
    local now = core.getRealTime()
    if now > deadline then return finish('timeout_' .. phase) end
    local mode, stage = ui.getMode(), bus:get('stage')
    if phase == 'opening' then
        if mode == 'Dialogue' and ui.isWindowVisible('Dialogue') then
            phase = 'open'
            mark('opened')
        end
        return
    end
    -- Never dismiss a tutorial, modal or loading screen on behalf of the user.
    if mode or core.isWorldPaused() then return end
    if phase == 'new' and stage == 'armed' then
        phase = 'placing'
        core.sendGlobalEvent('ChroniclePlace', {player=self.object})
    elseif phase == 'settling' and now >= readyAt and findActor() then
        phase = 'waiting'
        bus:set('stage', 'prepared')
    elseif phase == 'restoring' and findActor() then
        phase = 'waiting'
        mark('restored', ' slot=' .. restored)
        bus:set('stage', 'restored_' .. restored)
    elseif phase == 'leaving' and now >= readyAt and not ui.isWindowVisible('Dialogue') then
        if not actor:isValid() or actor.id ~= instance then return finish('lost_actor') end
        phase = 'waiting'
        mark('closed')
        bus:set('stage', 'closed_' .. round)
    elseif phase == 'waiting' and stage == 'finish' and round == 4 then
        finish()
    elseif phase == 'waiting' then
        local index = tonumber(stage:match('^talk_([1-4])$'))
        if not index then return end
        local npc = findActor()
        if not npc then return end
        local distance = (self.position-npc.position):length()
        if distance > core.getGMST('iMaxActivateDist') then return finish('out_of_range') end
        actor, round, phase, deadline = npc, index, 'activating', now+45
        attach(index)
        mark('activate', (' range=%.2f'):format(distance))
        actor:activateBy(self)
    end
end

return {
    engineHandlers = {
        onFrame=function()
            if phase and not pcall(frame) then finish('frame_exception') end
        end,
        onSave=save,
        onLoad=load,
    },
    eventHandlers = {
        ChronicleNewGame=newGame,
        ChroniclePlaced=placed,
        UiModeChanged=onMode,
    },
}
