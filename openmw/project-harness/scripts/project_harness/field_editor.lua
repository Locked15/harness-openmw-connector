-- PLAYER only. The caller owns conversation state and validates service offers.
local async = require('openmw.async')
local camera = require('openmw.camera')
local core = require('openmw.core')
local input = require('openmw.input')
local I = require('openmw.interfaces')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.ui')
local util = require('openmw.util')
local pickup = require('scripts.project_harness.field_item')
local L = core.l10n('ProjectHarness')
local v2 = util.vector2
local gold = util.color.rgb(0.95,0.79,0.52)
local white = util.color.rgb(1,0.96,0.85)
local editor = {}
local deliver, current, covered
local MODE_TIMEOUT, CONFIRM_TIMEOUT, MAX_GAP = 2, 15, 1.5

local function free()
    return not I.UI.getMode() and not core.isWorldPaused() and not ui.getCursorVisible()
        and self:isActive() and self.cell and not types.Actor.isDead(self.object)
end

local function owns(state)
    return state.ownsMode and I.UI.getMode()=='Interface' and #I.UI.modes==1
end

-- Never remove a non-top Interface: OpenMW would pop and recreate every
-- window above it, including a foreign dialogue with its own target.
local function cleanup()
    if not covered then return end
    local modes=I.UI.modes
    if modes[1]~='Interface' then covered=nil; return end
    if #modes==1 and I.UI.getMode()=='Interface' then
        -- The Lua stack can change before its queued UiModeChanged arrives.
        -- Never pop an unrelated Interface just because the name matches.
        if covered.returned then
            covered=nil
            I.UI.removeMode('Interface')
        else
            local now=core.getRealTime()
            covered.deadline=covered.deadline or (now+MODE_TIMEOUT)
            if now>=covered.deadline then covered=nil end
        end
    end
end

local function hide(state)
    if state.panel then state.panel:destroy(); state.panel=nil end
    if owns(state) then
        I.UI.removeMode('Interface')
    elseif state.ownsMode and I.UI.modes[1]=='Interface' and I.UI.modes[2] then
        covered={by=I.UI.modes[2]}
    end
    state.ownsMode=false
end

function editor.isOpen()
    return current~=nil or covered~=nil or pickup.busy()
end

function editor.close()
    local state=current
    current=nil
    pickup.cancel()
    if state then hide(state) end
end

function editor.onLoad()
    -- A mode visible after loading cannot belong to the previous scene.
    covered=nil
    if current then current.ownsMode=false end
    editor.close()
end

-- addMode/removeMode change the Lua stack immediately. The engine can still
-- decline an opening, or another window can intervene before the next tick.
function editor.onModeChanged(event)
    if covered then
        if not event.newMode or not event.oldMode or I.UI.modes[1]~='Interface' then
            covered=nil
        elseif event.newMode=='Interface' then
            if event.oldMode==covered.by and #I.UI.modes==1 then covered.returned=true
            else covered=nil end
        elseif I.UI.modes[2]~=covered.by or covered.returned then
            covered=nil
        end
        return
    end
    local s=current
    if not s then return end
    if s.leaving then
        if not s.closed and not event.newMode and event.oldMode=='Interface'
            and not I.UI.getMode() and core.getRealTime()<s.deadline then s.closed=true
        else editor.close() end
    elseif not s.ready and event.newMode=='Interface' and not event.oldMode and owns(s) then
        if core.getRealTime()>=s.deadline then
            editor.close()
            return ui.showMessage(L('field_unavailable'))
        end
        s.ready=true
    else
        -- A close/reopen can already have replaced our panel's mode when
        -- the first event is delivered. Discard rather than pop that mode.
        if not event.newMode or event.newMode=='Interface' or not event.oldMode then
            s.ownsMode=false
        end
        editor.close()
    end
end

function editor.init(callback)
    assert(type(callback)=='function')
    editor.close()
    deliver=callback
end

local function valid(state)
    local obj=state.target
    return self:isActive() and self.cell==state.cell and not types.Actor.isDead(self.object)
        and obj:isValid() and obj.enabled and obj.cell==state.cell and obj.id==state.id
        and obj.recordId==state.record and (self.position-obj.position):length()<=(state.npc and 220 or 160)
        and (not state.npc or not types.Actor.isDead(obj))
end

local function focus()
    local ray=camera.getFocusRay()
    return ray and ray.hitObject
end

local function label(y,width,text,color,height)
    return {
        type=ui.TYPE.Text,
        props={position=v2(14,y),size=v2(width,height),text=text,textColor=color,
            textSize=17,autoSize=false,multiline=true,wordWrap=true,ignorePointerEvents=true},
    }
end

local function draw(s)
    if s.panel then s.panel:destroy(); s.panel=nil end
    local screen=ui.screenSize()
    local width=math.max(200,math.min(730,screen.x-64))
    local height=s.confirming and math.max(60,math.min(270,screen.y-180)) or 36
    local field,hint
    if s.confirming then
        field=label(54,width,s.text,white,height)
        hint=s.pickup and L('field_take_confirm',{name=s.pickup.name})
            or L(s.onYes and 'field_service' or 'field_confirm')
    else
        hint=L('field_keys')
        field={
            type=ui.TYPE.TextEdit,
            props={position=v2(14,54),size=v2(width,height),textSize=19,
                textColor=white,multiline=false,visible=true},
            events={
                textChanged=async:callback(function(text)
                    if current==s and not s.confirming and not s.leaving then s.text=text end
                end),
                keyPress=async:callback(function(key)
                    if current==s and not s.confirming and not s.leaving then
                        if key.code==input.KEY.Escape then editor.close()
                        elseif s.ready and (key.code==input.KEY.Enter or key.code==input.KEY.NP_Enter) then
                            s.submit=true
                        end
                    end
                end),
            },
        }
    end
    s.panel=ui.create {
        layer='Windows',name=s.confirming and 'OMWSE_Confirm_v1' or 'OMWSE_Editor_v1',
        template=I.MWUI.templates.boxSolid,
        props={visible=true,relativePosition=v2(0.5,0.92),anchor=v2(0.5,1)},
        content=ui.content{{
            type=ui.TYPE.Widget,props={size=v2(width+28,height+118)},
            content=ui.content{
                label(11,width,L(s.onYes and 'field_offer' or 'field_hint'),gold,40),
                field,label(height+63,width,hint,gold,48),
            },
        }},
    }
end

local function open(target,question,onYes)
    if not target or target==self.object or not target:isValid() then return false end
    local npc=types.NPC.objectIsInstance(target)
    if not npc and (onYes or not types.Item.objectIsInstance(target)) then return false end
    local s={target=target,npc=npc,cell=self.cell,id=target.id,record=target.recordId,
        text=question or '',onYes=onYes,confirming=onYes~=nil}
    if not valid(s) then return false end
    -- Push one empty Interface only from ordinary gameplay. Never replace
    -- somebody else's mode stack or change persistent control switches.
    I.UI.addMode('Interface',{windows={}})
    current=s
    s.lastFrame=core.getRealTime()
    s.deadline=s.lastFrame+MODE_TIMEOUT
    if s.confirming then s.expires=s.lastFrame+CONFIRM_TIMEOUT end
    s.ownsMode=true
    draw(s)
    return true
end

local function plain(text)
    return type(text)=='string' and #text<=1024 and text:find('%S') and not text:find('[%c#]')
        and select(2,text:gsub('[^\128-\191]',''))<=384
end

function editor.confirm(npc,question,onYes)
    if editor.isOpen() or type(onYes)~='function' or not plain(question) or not free() then return false end
    local ok,opened=pcall(function()
        return npc==focus() and open(npc,question,onYes)
    end)
    if not ok then editor.close() end
    return ok and opened
end

local function leave(s)
    hide(s)
    s.leaving=core.getSimulationTime()
    s.deadline=core.getRealTime()+MODE_TIMEOUT
end

local function submit(s)
    s.submit=false
    if not plain(s.text) then return ui.showMessage(L('field_invalid')) end
    local text=s.text:match('^%s*(.-)%s*$')
    local body=text:match('^%[([^%[%]]+)%]$')
    if not body then
        if not s.npc or text:find('[%[%]]') then return ui.showMessage(L('field_invalid')) end
        s.text=text
        return leave(s)
    end
    if not body:find('%S') then return ui.showMessage(L('field_invalid')) end
    if not s.npc then
        local request,reason=pickup.inspect(s.target,body)
        if not request then return ui.showMessage(L(reason)) end
        s.pickup=request
    end
    s.text,s.confirming=text,true
    s.expires=core.getRealTime()+CONFIRM_TIMEOUT
    draw(s)
end

local function unmodified(key)
    return not (key.withAlt or key.withSuper or key.withCtrl or key.withShift)
end

function editor.onKeyPress(key)
    -- code is a physical SDL scancode. Never synthesize H or Y from a
    -- polled key state: PLAYER key events are suppressed in the console.
    local s=current
    if s then
        if key.code==input.KEY.Escape then editor.close()
        elseif s.ready and not s.leaving and owns(s) then
            if s.confirming then
                if s.armed and key.code==input.KEY.Y and unmodified(key) then s.accept=true end
            elseif key.code==input.KEY.Enter or key.code==input.KEY.NP_Enter then
                s.submit=true
            end
        end
        return
    end
    if key.code~=input.KEY.H or not unmodified(key) or not deliver or editor.isOpen() or not free() then return end
    local ok,opened=pcall(function() return open(focus()) end)
    if not ok then editor.close() end
    if not ok or not opened then ui.showMessage(L('field_lost')) end
end

local function frame()
    pickup.onFrame()
    local s=current
    if not s then return end
    if not valid(s) then return editor.close() end
    local now=core.getRealTime()
    if (s.expires and now>=s.expires) or ((s.confirming or s.submit or s.leaving)
        and now-s.lastFrame>MAX_GAP) then
        editor.close()
        return ui.showMessage(L('field_expired'))
    end
    s.lastFrame=now
    if s.leaving then
        -- GUI focus follows the pointer. Require a fresh gameplay frame
        -- and the same instance under the crosshair after removing Interface.
        if I.UI.getMode() or now>=s.deadline then return editor.close() end
        if not s.closed or not free() or core.getSimulationTime()<=s.leaving then return end
        current=nil
        if focus()~=s.target then return ui.showMessage(L('field_lost')) end
        if s.pickup then return pickup.activate(s.pickup) end
        if s.onYes then return s.onYes() end
        return deliver(s.text,s.target)
    end
    if not owns(s) then return editor.close() end
    if not s.ready then
        if now>=s.deadline then
            editor.close()
            ui.showMessage(L('field_unavailable'))
        end
        return
    end
    if s.confirming then
        if s.accept then return leave(s) end
        if not input.isKeyPressed(input.KEY.Y) then s.armed=true end
    elseif s.submit then
        submit(s)
    end
end

function editor.onFrame(disabled)
    cleanup()
    if disabled then return editor.close() end
    if (current or pickup.busy()) and not pcall(frame) then
        editor.close()
        if free() then ui.showMessage(L('field_unavailable')) end
    end
end

return editor
