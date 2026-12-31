-- Only active inside a real OpenMW Dialogue. No changes to native services.
local I = require('openmw.interfaces')
local core = require('openmw.core')
local input = require('openmw.input')
local ui = require('openmw.ui')
local async = require('openmw.async')
local v2 = require('openmw.util').vector2
local L = core.l10n('harnessomwse')
local active

local function close()
    if active then active.panel:destroy() end
    active = nil
end

local function send(s)
    if active ~= s or s.id or I.OMWSE.dialogue() ~= s.target then return end
    if not s.text:find('%S') then return end
    s.id = I.OMWSE.request('harness.chat',s.text)
    if s.id then
        s.text = ''
        s.field.props.text = ''
    end
    s.line.props.text = s.id and L('waiting') or L('unavailable')
    s.panel:update()
end

local function open(target)
    local s = {target=target,text=''}
    local w = math.min(730,ui.screenSize().x-60)
    s.line = {type=ui.TYPE.Text,props={position=v2(10,6),size=v2(w,54),
        text=L('prompt'),textSize=16,autoSize=false,multiline=true,wordWrap=true}}
    s.field = {type=ui.TYPE.TextEdit,props={position=v2(10,64),size=v2(w,30),
        text='',textSize=18,multiline=false},events={
            textChanged=async:callback(function(text)
                if active==s then s.text=text end
            end),
            keyPress=async:callback(function(key)
                if active==s and (key.code==input.KEY.Enter or key.code==input.KEY.NP_Enter) then
                    s.submit=true
                end
            end),
        }}
    s.panel = ui.create{
        layer='Windows',template=I.MWUI.templates.boxSolid,
        props={relativePosition=v2(0.5,0.99),anchor=v2(0.5,1)},
        content=ui.content{{type=ui.TYPE.Widget,props={size=v2(w+20,102)},
            content=ui.content{s.line,s.field}}},
    }
    active=s
end

local function frame()
    if not I.OMWSE or I.OMWSE.version~=1 then return close() end
    local target=I.OMWSE.dialogue()
    if active and active.target~=target then close() end
    if not target then return end
    if not active then open(target) end
    if active.submit then
        active.submit=false
        send(active)
    end
end

local function result(data)
    local s=active
    if not s or not s.id or data.id~=s.id or data.service~='harness.chat'
        or I.OMWSE.dialogue()~=s.target then return end
    s.id=nil
    s.line.props.text=data.ok and data.text or L('unavailable')
    s.field.props.text=s.text
    s.panel:update()
end

return {engineHandlers={onFrame=frame,onLoad=close},eventHandlers={OmwseResult=result}}
