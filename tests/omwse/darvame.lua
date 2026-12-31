-- Observation only. Never push a service mode, dispatch a result script or click a widget.
local I = require('openmw.interfaces')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.ui')
local core = require('openmw.core')
local target, started, opened, sent, answered, token, checked, control
local function report(label, value)
    print('[STOCK_DIALOGUE] '..label..'='..tostring(value))
end
local function keys(value)
    local names = {}
    for k in pairs(value) do names[#names+1]=tostring(k) end
    table.sort(names)
    return table.concat(names,',')
end
local function read(label, f)
    local ok, value = pcall(f)
    report(label, ok and tostring(value) or 'unavailable')
end
local function inventory()
    return types.Actor.inventory(self.object):countOf('gold_001')
end
local function onMode(data)
    if not started then return end
    report('mode',data.newMode)
    if data.newMode=='Dialogue' then
        report('event_fields',keys(data))
        report('mode_target',data.arg and data.arg.recordId)
        opened=core.getRealTime()
    end
end
local function inspect()
    report('same_instance',I.OMWSE.dialogue()==target)
    report('actor',target.recordId)
    report('instance',target.id)
    report('travel_record',types.NPC.record(target).servicesOffered.Travel)
    read('allowed_windows',function() return keys(I.UI.getWindowsForMode('Dialogue')) end)
    read('visible',function() return I.UI.isWindowVisible('Dialogue') end)
    read('lua_windows',function() return #ui.getElements('Windows') end)
    read('all_lua_elements',function() return #ui.getElements() end)
    read('ui_interface',function() return keys(I.UI) end)
    read('ui_api',function() return keys(ui) end)
    read('dialogue_api',function() return keys(core.dialogue) end)
    read('topic_store_size',function() return #core.dialogue.topic.records end)
    read('topic_catalogue',function() return keys(core.dialogue.topic) end)
    read('focus',function() return type(ui.getKeyFocusWidget) end)
    read('window_handle',function() return type(I.UI.getWindow) end)
    read('available_topics',function() return type(core.dialogue.getAvailableTopics) end)
    read('live_choices',function() return type(core.dialogue.getChoices) end)
    read('select_topic',function() return type(core.dialogue.keywordSelected) end)
    read('answer_choice',function() return type(core.dialogue.questionAnswered) end)
    read('service_check',function() return type(core.dialogue.checkServiceRefused) end)
    read('select_service',function() return type(core.dialogue.selectService) end)
    report('before_gold',inventory())
    report('before_cell',self.cell.name)
end
local function frame()
    if not started then return end
    local now=core.getRealTime()
    if now-started>22 then report('error','timeout') started=nil core.quit() return end
    if not target then return end
    if not checked and not core.isWorldPaused() and not I.UI.getMode() then
        checked=true
        target:activateBy(self)
        return
    end
    if not opened or now-opened<0.7 then return end
    if not sent then
        sent=now
        inspect()
        -- Positive control: this Lua widget should be enumerable next frame.
        local v2=require('openmw.util').vector2
        control=ui.create{layer='Windows',type=ui.TYPE.Widget,props={position=v2(0,0),size=v2(1,1)}}
        read('append_message_call',function()
            ui.showMessage('OMWSE', {showInDialogue=true})
            return true
        end)
        token=I.OMWSE.request('harness.chat','Хочу поехать в Балмору.')
        report('request',token)
    elseif answered and now-answered>1 then
        read('control_enumerated',function()
            for _,element in ipairs(ui.getElements('Windows')) do
                if element==control then return true end
            end
            return false
        end)
        read('control_count',function() return #ui.getElements('Windows') end)
        control:destroy()
        report('after_mode',I.UI.getMode())
        report('after_gold',inventory())
        report('after_cell',self.cell.name)
        report('done',true)
        started=nil
        core.quit()
    end
end
return {
    engineHandlers={onFrame=frame},
    eventHandlers={
        HarnessTravelWatch=function() started=core.getRealTime() end,
        HarnessTravelOpen=function(data) target=data.carrier end,
        UiModeChanged=onMode,
        DialogueResponse=function(data)
            if started then
                report('response_fields',keys(data))
                report('response_type',data.type)
                report('response_target',data.actor and data.actor.recordId)
            end
        end,
        OmwseResult=function(data)
            if token and data.id==token and data.service=='harness.chat' then
                report('chat_returned',data.ok)
                answered=core.getRealTime()
            end
        end,
    }
}
