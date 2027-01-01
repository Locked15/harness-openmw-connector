-- Only public aliases cross this boundary. Credentials belong to the native profile.
local I = require('openmw.interfaces')
local ui = require('openmw.ui')
local core = require('openmw.core')
local async = require('openmw.async')
local storage = require('openmw.storage')
local channel=require('scripts.project_harness.field_channel')
local page = 'ProjectHarness'
local renderer = 'ProjectHarnessAlias'
local models = {'chat','player_character','game_master','director','target','summary'}
local audio = {'stt','tts','voice','embed'}
local sections, groups = {}, {}

local function safe(value, model)
    if type(value) ~= 'string' or #value > 64 then return false end
    if value == '' then return true end
    local s = value:lower()
    local pattern = model and '^[a-z0-9][a-z0-9._%-/:]*$' or '^[a-z0-9][a-z0-9._%-]*$'
    return s:match(pattern) and not s:find('://', 1, true) and not s:find('..', 1, true)
        and not s:match('^sk[-_]')
        and not s:match('^gh%w_') and not s:match('^github_pat_')
        and not s:match('^www%.') and not s:match('^https?%.')
        and not s:match(string.rep('%w', 32)) and not s:match('^eyj')
end

local function alias(value, model)
    return safe(value, model) and value or ''
end

I.Settings.registerRenderer(renderer, function(value, set, arg)
    local model = arg and arg.model
    return {
        template=I.MWUI.templates.box,
        content=ui.content{{
            template=I.MWUI.templates.textEditLine,
            props={text=alias(value, model)},
            events={textChanged=async:callback(function(text)
                if safe(text, model) then set(text) end
            end)},
        }},
    }
end)

I.Settings.registerPage{key=page, l10n=page, name='title', description='about'}

local function group(name, keys, defaults)
    local id = 'Settings' .. page .. name
    local section = storage.playerSection(id)
    local settings = {}
    for _, key in ipairs(keys) do
        sections[key] = section
        local default = defaults[key]
        local setting = {key=key, name=key, default='', renderer=renderer}
        if key ~= 'profile' and key ~= 'mode' and default == nil then setting.argument = {model=true} end
        if type(default) == 'boolean' then
            setting.renderer, setting.default = 'checkbox', default
        elseif key == 'mode' then
            setting.renderer, setting.default = 'select', 'auto'
            setting.argument = {l10n=page, items={'auto','offline'}}
        end
        settings[#settings+1] = setting
    end
    groups[#groups+1] = section
    I.Settings.registerGroup{key=id, page=page, l10n=page, name=name,
        description=name .. 'Help', order=#groups, permanentStorage=true, settings=settings}
end

group('Dialogue', {'enabled','hover','draft','ai_drafts','rewrite','explicit_topic','italic_player','witnesses','remember','field_enabled'},
    {enabled=true, hover=true, draft=true, ai_drafts=true, rewrite=true, explicit_topic=false, italic_player=false, witnesses=true, remember=false, field_enabled=true})
group('Connection', {'mode','profile'}, {})
group('Models', models, {})
group('Speech', {'speech_enabled','stt','tts','voice','embed'}, {speech_enabled=false})

local function get(key) return sections[key]:get(key) end
local function bit(key) return get(key) == true and '1' or '0' end
local function hex(c) return string.format('%02x', c:byte()) end
local speaker = storage.playerSection('ProjectHarnessSpeaker')
speaker:setLifeTime(storage.LIFE_TIME.GameSession)
local function facts(f)
    if type(f)~='table' or type(f.record)~='string' or #f.record<1 or #f.record>128
        or f.record:find('%c') then return '' end
    local out = {(f.record:gsub('.',hex))}
    for _,key in ipairs({'intelligence','resistance','busy','duty','favor','theft','sneak'}) do
        local v = f[key]
        if key=='intelligence' or key=='resistance' or key=='sneak' then
            if type(v)~='number' or v%1~=0 or v < -32768 or v > 32767 then return '' end
            out[#out+1]=string.format('%d',v)
        else
            if type(v)~='boolean' then return '' end
            out[#out+1]=v and '1' or '0'
        end
    end
    if type(f.axe)=='number' and type(f.strength)=='number' and type(f.smith)=='boolean' then
        out[#out+1]=string.format('%d,%d,%d',f.axe,f.strength,f.smith and 1 or 0)
    end
    return table.concat(out,',')
end
local function identity(data)
    if type(data)~='table' then return end
    local n,id = data.serial,data.instance
    if type(n)~='number' or n%1~=0 or n<1 or n>2147483647 then return end
    if type(id)~='string' or not id:find('%S') or #id>128 or id:find('%c') then return end
    return string.format('%d:', n)..id:gsub('.',hex)
end
local function details(view)
    if not view then return end
    local out={}
    for _,key in ipairs({'location','profession','race'}) do
        local v=view[key]
        if type(v)~='string' or #v>128 or v:find('%c') then return end
        out[#out+1]=v:gsub('.',hex)
    end
    out[4]=tostring(view.axes)
    out[5]=view.outfit or ''
    return table.concat(out,',')
end
local function speakerFields()
    local data = speaker:getCopy('current')
    if type(data) ~= 'table' then return '', '0', '' end
    local conversation = identity(data.conversation)
    local route = data.balmora == true and '1' or '0'
    local values = {}
    for _, key in ipairs({'speech','personality','reputation','disposition'}) do
        local n = data[key]
        if type(n) ~= 'number' or n%1 ~= 0 or n < -32768 or n > 32767 then return '', route, '', conversation end
        values[#values+1] = string.format('%d', n)
    end
    return table.concat(values, ','), route, facts(data.facts), conversation
end
local root,last,inbox,fieldName
local function field(view,value)
    local identity=view and view.conversation
    local name=identity and get('enabled')==true and get('field_enabled')==true
        and channel.name(identity.serial,view.field,value) or nil
    if fieldName==name then return end
    if inbox then inbox:destroy(); inbox=nil end
    fieldName=name
    if not name then return end
    inbox=ui.create{
        type=ui.TYPE.TextEdit,name=name,layer='Windows',
        props={visible=false,ignorePointerEvents=true},
        events={textChanged=async:callback(function(text)
            if fieldName==name and type(text)=='string' and #text<=4450 then
                speaker:set('fieldReply',{serial=identity.serial,instance=identity.instance,wire=text})
            end
        end)},
    }
end
local function publish()
    local language = core.l10n('ProjectHarness')('languageCode')
    if language ~= 'ru' and language ~= 'en' then return end
    local fields = {get('mode') == 'auto' and 'auto' or 'offline', alias(get('profile')), language}
    for _, keys in ipairs({models, audio}) do
        for _, key in ipairs(keys) do fields[#fields+1] = alias(get(key), true) end
    end
    for _, key in ipairs({'speech_enabled','rewrite','ai_drafts'}) do
        fields[#fields+1] = bit(key)
    end
    fields[17], fields[18], fields[19], fields[20] = speakerFields()
    if fields[20] then
        local current=speaker:getCopy('current')
        local detail=details(current.details)
        if detail and #table.concat(fields,'|')+#detail<2700 then fields[21]=detail end
        local backlog=current.backlog
        if (get('remember')==true or current.field) and get('enabled')==true and type(backlog)=='string'
            and not backlog:find('[^0-9a-fv:;,]') then
            local base=#table.concat(fields,'|')+(fields[21] and 0 or 1)
            if base<=2700 and base+1+#backlog<=16000 then
                fields[21],fields[22]=fields[21] or '',backlog
            end
        end
        local facts=current.observations
        if get('witnesses')==true and get('enabled')==true and type(facts)=='string'
            and #facts<=400 and not facts:find('[^0-9a-z:;,]') then
            local prior=fields[22] or ('v1:'..fields[20]..':')
            local base=0
            for i=1,21 do base=base+#(fields[i] or '') end
            if base+20<=2700 and base+22+#prior+#facts<=16000 then
                fields[21],fields[22],fields[23]=fields[21] or '',prior,facts
            end
        end
    end
    local value = bit('enabled') .. bit('hover') .. bit('draft') .. '_' .. table.concat(fields,'|'):gsub('.',hex)
    local name='OMWSE_Dialogue_v1_'..value
    field(fields[20] and speaker:getCopy('current'),value)
    if last == name then return end
    if root then root:destroy() end
    root = ui.create{type=ui.TYPE.Widget, layer='Windows', name=name,
        props={visible=false, ignorePointerEvents=true}}
    last = name
end

local dirty, elapsed = true, 0
speaker:subscribe(async:callback(function() dirty = true end))
for _, section in ipairs(groups) do
    section:subscribe(async:callback(function() dirty = true end))
end
-- First frame also publishes persistent values after reload. Poll for locale changes.
return {engineHandlers={onFrame=function(dt)
    elapsed = elapsed + dt
    if dirty or elapsed >= 1 then
        dirty, elapsed = false, 0
        publish()
    end
end}}
