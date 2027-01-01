-- Session-only player context for the current native dialogue.
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local storage = require('openmw.storage')
local section = storage.playerSection('ProjectHarnessSpeaker')
section:setLifeTime(storage.LIFE_TIME.GameSession)
local actor, cell, suspended
local checks = require('scripts.project_harness.checks')
local core, async = require('openmw.core'), require('openmw.async')
local widgets = require('openmw.ui')
local history = storage.playerSection('ProjectHarnessResultIds')
history:setLifeTime(storage.LIFE_TIME.GameSession)
local scene, widget, sequence = nil, nil, 0
local function report(result, status)
    print('[HARNESS_CHECK] id='..result.id..' verb='..result.verb..' status='..status)
end

local function clear()
    if widget then widget:destroy(); widget=nil end
    scene=nil
    actor, cell, suspended = nil, nil, nil
    section:set('current', nil)
end

local function integer(read, fallback)
    local ok, value = pcall(read)
    if ok and type(value)=='number' and value >= -32768 and value <= 32767 then
        return (math.modf(value))
    end
    return fallback
end

local function route()
    -- ESM3 exterior IDs are serialized from the destination grid, not a localized name.
    for _, dest in ipairs(types.NPC.record(actor).travelDestinations) do
        if dest.cellId == 'Esm3ExteriorCell:-3:-3' then return true end
    end
    return false
end

local function valid()
    return actor and actor:isValid() and actor.enabled and types.NPC.objectIsInstance(actor)
        and not types.Actor.isDead(actor) and actor ~= self.object
        and cell and self.cell == cell and actor.cell == cell
end

local function eligible()
    return valid() and checks.pair(actor,self.object,256)
        and storage.playerSection('SettingsProjectHarnessDialogue'):get('enabled')==true
end

local function receive(view, text)
    local r = checks.parse(text)
    if not r or history:get(r.id) then return end
    history:set(r.id,true)
    if view~=scene or ui.getMode()~='Dialogue' or not eligible() then return report(r,'stale') end
    local now = core.getRealTime()
    local n = #view.items
    if n>=8 or (n>=4 and now-view.items[n-3].time<1) then return report(r,'limited') end
    view.items[n+1]={text=text,time=now}
    report(r,'pending_close')
end

local function open()
    if not eligible() then return end
    sequence=sequence+1
    local view={token=sequence,items={}}
    scene=view
    widget=widgets.create{
        type=widgets.TYPE.TextEdit,name='OMWSE_Dialogue_Result_v1',layer='Windows',
        props={visible=false,ignorePointerEvents=true},
        events={textChanged=async:callback(function(text) receive(view,text) end)},
    }
    actor:sendEvent('ProjectHarnessProbe',{player=self.object,token=view.token})
end

local function availability(data)
    if not scene or data.actor~=actor or data.token~=scene.token or not eligible() then return end
    local snapshot=section:getCopy('current')
    local ok, facts=pcall(checks.facts,actor,self.object,data.busy)
    if ok and snapshot then
        snapshot.facts=facts
        section:set('current',snapshot)
    end
end

-- Topic changes keep the same dialogue. Submenus, reloads or changed targets discard work.
local function commit()
    if not eligible() or ui.getMode() then return end
    for _,item in ipairs(scene.items) do
        local r=checks.parse(item.text)
        if core.getRealTime()-item.time>90 then
            report(r,'expired')
        else
            r.actor=actor
            self.object:sendEvent('ProjectHarnessCheck',r)
            if r.verb~='theft' then
                actor:sendEvent('ProjectHarnessApply',{player=self.object,token=scene.token,
                    text=item.text, issued=core.getRealTime()})
            end
        end
    end
end

local function changed(data)
    if scene and data.oldMode=='Dialogue' and not data.newMode then commit() end
    local previous, oldCell, travel = actor, cell, suspended
    clear()
    if data.newMode == 'Travel' and data.oldMode == 'Dialogue' and previous
        and data.arg == previous and ui.modes[#ui.modes-1] == 'Dialogue' then
        actor, cell, suspended = previous, oldCell, true
        return
    end
    if data.newMode ~= 'Dialogue' or ui.getMode() ~= 'Dialogue' then return end
    actor, cell = data.arg, self.cell
    if not actor and data.oldMode == 'Travel' and travel then actor, cell = previous, oldCell end
    if not valid() then return clear() end
    local player = self.object
    local ok, balmora = pcall(route)
    section:set('current', {
        speech=integer(function() return types.NPC.stats.skills.speechcraft(player).modified end),
        personality=integer(function() return types.Actor.stats.attributes.personality(player).modified end),
        reputation=integer(function() return types.NPC.stats.reputation(player).current end, 0),
        disposition=integer(function() return types.NPC.getDisposition(actor,player) end, 50),
        balmora=ok and balmora or false,
    })
    pcall(open)
end

clear()
return {
    eventHandlers={ProjectHarnessAvailability=availability, UiModeChanged=function(data)
        if not pcall(changed, data) then clear() end
    end},
    engineHandlers={onLoad=clear, onFrame=function()
        if actor and not suspended and ui.getMode() == 'Dialogue' and not valid() then clear() end
    end},
}
