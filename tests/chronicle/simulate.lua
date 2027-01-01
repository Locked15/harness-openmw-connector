-- Simulate the documented OpenMW interfaces. No game, saves, connector or input device.
local base = (arg[0]:match('^(.*[/\\])') or './') .. 'scripts/harness_chronicle/'
local function exercise(case)
    local time, stopped, mode, roots, calls, photos, moves = 0, false, nil, 0, 0, 0, 0
    local global, observer, widget, active, loading, firstSignal
    local nextOrdinal, saved, requests, sections = 1, {}, {}, {}
    local recordsLogged, lastClose = {}, nil
    local env = setmetatable({print=function(line)
        recordsLogged[#recordsLogged+1] = line
    end}, {__index=_G})
    local function script(file) return assert(loadfile(base..file..'.lua', 't', env))() end
    local function section(name)
        if not sections[name] then
            local data = {}
            sections[name] = {
                get=function(_, key) return data[key] end,
                set=function(_, key, value) data[key] = value end,
                setLifeTime=function(_, v) assert(v == 'session') end,
            }
        end
        return sections[name]
    end
    local function vector(y)
        return setmetatable({y=y, length=function() return math.abs(y) end}, {
            __sub=function(a,b) return vector(a.y-b.y) end,
            __add=function(a,b) return vector(a.y+b.y) end,
        })
    end
    local cell = {name='Seyda Neen', isExterior=true}
    local player = {cell=cell, position=vector(1200), isValid=function() return true end}
    local self = setmetatable({object=player}, {__index=player})
    local npc
    local function refresh()
        npc = {id='0x105ef89', recordId='fargoth', cell=cell, position=vector(0),
            isValid=function() return true end, enabled=true}
        function npc:activateBy(who)
            assert(self == npc and who.object == player and not mode and not loading and not active)
            assert(section('SettingsProjectHarnessDialogue'):get('remember') == true)
            assert(time >= 1.8 and moves == 1)
            assert(saved.HarnessChronicleA and (calls == 0 or saved.HarnessChronicleB))
            if lastClose then assert(time-lastClose >= 0.8) end
            assert(widget and widget.name == 'Harness_Chronicle_Shot' and not widget.props.visible)
            calls, active, mode = calls+1, time, 'Dialogue'
            firstSignal = nextOrdinal
            observer.eventHandlers.UiModeChanged{
                newMode=mode, arg=case=='wrong_actor' and player or npc,
            }
        end
    end
    refresh()
    local nearby = {actors={npc,player}}
    function player:sendEvent(event, data) observer.eventHandlers[event](data) end
    function player:teleport(where, pos, opts)
        assert(time >= 1.8 and opts.onGround and where == cell)
        self.position, moves = pos, moves+1
    end
    local function quit() stopped=true end
    local function answer()
        local value = case=='wrong_signal' and 8 or nextOrdinal
        widget.events.textChanged(tostring(value))
        nextOrdinal = nextOrdinal+1
    end
    local function records()
        local out={}
        for name in pairs(saved) do out[name]={description=name} end
        return out
    end
    package.loaded['openmw.types'] = {Actor={isDead=function() return false end}}
    package.loaded['openmw.world'] = {activeActors=nearby.actors,players={player}}
    package.loaded['openmw.nearby'] = nearby
    package.loaded['openmw.self'] = self
    package.loaded['openmw.util'] = {vector3=function(_,y) return vector(y) end,
        transform={rotateZ=function() return 0 end}}
    package.loaded['openmw.core'] = {
        quit=quit, getRealTime=function() return time end,
        getGMST=function(key) assert(key=='iMaxActivateDist'); return 192 end,
        isWorldPaused=function() return mode~=nil or time<1.8 end,
        sendGlobalEvent=function(event,data) global.eventHandlers[event](data) end,
    }
    package.loaded['openmw.menu'] = {
        STATE={Running=1}, getState=function() return 1 end, quit=quit,
        getCurrentSaveDir=function() return next(saved) and 'test' end,
        getSaves=function(dir) assert(dir=='test'); return records() end,
        getAllSaves=function() return next(saved) and {test=records()} or {} end,
        saveGame=function(name, key)
            assert(not saved[name] and key==nil and not active and not loading)
            if lastClose then assert(time-lastClose >= 0.8) end
            requests[#requests+1] = 'save'..name:sub(-1)
            saved[name] = assert(observer.engineHandlers.onSave())
        end,
        loadGame=function(dir,name)
            assert(dir=='test' and saved[name] and not active and not loading)
            requests[#requests+1] = 'load'..name:sub(-1)
            mode, loading = 'Loading',{name=name, at=time}
        end,
    }
    package.loaded['openmw.debug'] = {
        takeScreenshot=function()
            if case=='no_debug' then error('unavailable') end
            assert(mode=='Dialogue')
            photos=photos+1
        end,
    }
    package.loaded['openmw.storage'] = {playerSection=section,LIFE_TIME={GameSession='session'}}
    package.loaded['openmw.interfaces'] = {UI={
        getMode=function() return mode end, isWindowVisible=function(key) return mode==key end,
    }}
    package.loaded['openmw.async'] = {callback=function(_,f) return f end}
    package.loaded['openmw.ui'] = {TYPE={TextEdit='TextEdit'}, create=function(layout)
        assert(not widget and layout.props.ignorePointerEvents)
        widget, roots = layout, roots+1
        function layout:destroy() widget=nil end
        return widget
    end}

    local menu = script('menu')
    global, observer = script('setup'), script('observe')
    if case=='existing' then saved.Unrelated={} end
    global.engineHandlers.onNewGame()
    for _=1,1000 do
        time=time+0.05
        if loading and time-loading.at>0.3 then
            global.engineHandlers.onLoad()
            refresh()
            nearby.actors={npc,player}
            observer=script('observe')
            observer.engineHandlers.onLoad(saved[case=='wrong_save' and 'HarnessChronicleB' or loading.name])
            loading, mode = nil, nil
        end
        if not stopped and not loading then global.engineHandlers.onUpdate() end
        if not stopped then menu.engineHandlers.onFrame(0.05) end
        if not stopped then observer.engineHandlers.onFrame(0.05) end
        if not stopped and active then
            local dt=time-active
            if dt>1.3 and nextOrdinal==firstSignal then answer()
            elseif dt>2.6 and nextOrdinal==firstSignal+1 and case~='early_close' then answer()
            elseif dt>3.1 then
                active,mode,lastClose=nil,nil,time
                observer.eventHandlers.UiModeChanged{oldMode='Dialogue'}
            end
        end
        if stopped then break end
    end
    assert(stopped, case)
    local final = recordsLogged[#recordsLogged]
    local errors = {
        existing='existing_saves', wrong_save='wrong_checkpoint', wrong_signal='answer_order',
        wrong_actor='unexpected_dialogue', early_close='missing_answer',
    }
    if errors[case] then
        assert(final:find('stage=error',1,true) and final:find('reason='..errors[case],1,true), case)
    else
        assert(final:find('stage=done round=4',1,true), case)
        local ordered = {}
        for _,line in ipairs(recordsLogged) do
            assert(not line:find('stage=error',1,true))
            if line:find('stage=closed',1,true) then ordered[#ordered+1]=line:match('round=(%d+)') end
        end
        assert(table.concat(ordered)=='1234')
    end
    if case=='existing' then
        assert(moves==0 and calls==0 and #requests==0)
        assert(not section('SettingsProjectHarnessDialogue'):get('remember'))
    elseif case=='wrong_save' then
        assert(calls==2 and #requests==3)
    elseif case=='wrong_signal' or case=='wrong_actor' or case=='early_close' then
        assert(calls==1 and #requests==1)
    else
        assert(calls==4 and moves==1 and roots==4 and not widget)
        assert(photos==(case=='no_debug' and 0 or 8))
        assert(table.concat(requests,' ')=='saveA saveB loadA loadB')
    end
end

for _,case in ipairs({'existing','wrong_save','wrong_signal','wrong_actor','early_close','no_debug','ok'}) do
    exercise(case)
end
print('Chronicle simulation passed')
