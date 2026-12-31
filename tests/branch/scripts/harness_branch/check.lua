-- Menu-local progress survives a game load. Never overwrite an existing slot.
local menu = require('openmw.menu')
local command = require('scripts.harness_branch.step')
local actions = {'save-before', 'save-after', 'load-before', 'load-after', 'done'}
local names = {'HarnessBefore', 'HarnessAfter'}
local nextStep, elapsed, pending = 1, 0, nil

local function slot(name)
    local directory = menu.getCurrentSaveDir()
    if not directory then return end
    local found
    for key, entry in pairs(menu.getSaves(directory)) do
        if entry.description == name then
            assert(not found)
            found = key
        end
    end
    if found then return directory, found end
end

local function advance(dt)
    elapsed = elapsed + dt
    if elapsed > 70 then error('timeout') end
    if menu.getState() ~= menu.STATE.Running then return end
    local cmd = command()
    if cmd == 'abort' then menu.quit() return end
    if pending then
        if slot(names[pending]) then
            print('[HARNESS_BRANCH] saved-' .. pending)
            pending = nil
        end
        return
    end
    if cmd ~= actions[nextStep] then return end
    local step = nextStep
    nextStep = step + 1
    print('[HARNESS_BRANCH] ' .. cmd)
    if step <= 2 then
        if step == 1 then assert(next(menu.getAllSaves()) == nil) end
        assert(not slot(names[step]))
        pending = step
        menu.saveGame(names[step])
    elseif step <= 4 then
        local directory, key = slot(names[step-2])
        assert(directory and key)
        menu.loadGame(directory, key)
    else
        menu.quit()
    end
end

return {engineHandlers={onFrame=function(dt)
    if not pcall(advance, dt) then
        print('[HARNESS_BRANCH] error=menu_' .. nextStep)
        menu.quit()
    end
end}}
