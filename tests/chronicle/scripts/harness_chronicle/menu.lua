-- This state belongs to the menu and survives loads. No save path is accepted from a script.
local core = require('openmw.core')
local menu = require('openmw.menu')
local storage = require('openmw.storage')
local bus = storage.playerSection('HarnessChronicleTrial')
bus:setLifeTime(storage.LIFE_TIME.GameSession)
local names = {A='HarnessChronicleA', B='HarnessChronicleB'}
local firstFrame, deadline, directory, request
local slots = {}
local phase = 'new'

local function fail(reason)
    print('[HARNESS_CHRONICLE] stage=error source=menu phase=' .. phase .. ' reason=' .. reason)
    phase = 'stopped'
    menu.quit()
end

local function audit(count)
    local saves = menu.getAllSaves()
    if count == 0 then return next(saves) == nil end
    local current = menu.getCurrentSaveDir()
    if not current or (directory and directory ~= current) then return false end
    directory = current
    for dir in pairs(saves) do
        if dir ~= directory then return false end
    end
    local found = {}
    for key, info in pairs(menu.getSaves(directory)) do
        local slot
        if info.description == names.A then slot = 'A'
        elseif info.description == names.B and count == 2 then slot = 'B'
        else return false end
        if found[slot] or (slots[slot] and key ~= slots[slot]) then return false end
        found[slot] = key
    end
    if not found.A or (count == 2 and not found.B) then return false end
    slots = found
    return true
end

local function command(value)
    phase = value
    bus:set('stage', value)
end

local function save(slot)
    if not audit(slot == 'A' and 0 or 1) then return fail('unexpected_saves') end
    request = slot
    command('saving_' .. slot)
    print('[HARNESS_CHRONICLE] stage=save_requested slot=' .. slot)
    menu.saveGame(names[slot]) -- no existing slot argument, hence no overwrite
end

local function load(slot)
    if not audit(2) then return fail('slots_changed') end
    request = slot
    command('loading_' .. slot)
    print('[HARNESS_CHRONICLE] stage=load_requested slot=' .. slot)
    menu.loadGame(directory, slots[slot])
end

local function frame()
    if phase == 'stopped' then return end
    local now = core.getRealTime()
    firstFrame = firstFrame or now
    if deadline and now > deadline then return fail('timeout') end
    if menu.getState() ~= menu.STATE.Running then return end
    local signal = bus:get('stage')
    if phase == 'new' then
        if signal ~= 'new_game' or now-firstFrame < 0.7 then return end
        if not audit(0) then return fail('existing_saves') end
        deadline = now + 180
        local settings = storage.playerSection('SettingsProjectHarnessDialogue')
        settings:set('remember', true)
        if settings:get('remember') ~= true then return fail('settings') end
        print('[HARNESS_CHRONICLE] stage=armed remember=1')
        command('armed')
    elseif phase == 'armed' and signal == 'prepared' then
        save('A')
    elseif phase == 'saving_A' or phase == 'saving_B' then
        if not audit(request == 'A' and 1 or 2) then return fail('save_unverified') end
        print('[HARNESS_CHRONICLE] stage=saved slot=' .. request)
        command(request == 'A' and 'talk_1' or 'talk_2')
    elseif phase == 'talk_1' and signal == 'closed_1' then save('B')
    elseif phase == 'talk_2' and signal == 'closed_2' then load('A')
    elseif phase == 'talk_3' and signal == 'closed_3' then load('B')
    elseif phase == 'loading_A' or phase == 'loading_B' then
        if signal ~= 'restored_' .. request then return end
        if not audit(2) then return fail('wrong_profile') end
        command(request == 'A' and 'talk_3' or 'talk_4')
    elseif phase == 'talk_4' and signal == 'closed_4' then
        if not audit(2) then return fail('final_slots') end
        command('finish')
    end
end

return {engineHandlers={onFrame=function()
    if not pcall(frame) then fail('menu_exception') end
end}}
