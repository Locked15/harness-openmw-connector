-- Exercise the PLAYER event and actual context wire without loading the engine.
package.path='openmw/project-harness/?.lua;'..package.path
local cell={name='Balmora'}
local function actor(id,name)
    return {id=id,recordId='villager',enabled=true,cell=cell,isValid=function() return true end,
        position=setmetatable({},{__sub=function() return {length=function() return 55 end} end}),
        sendEvent=function(_,event) assert(event=='ProjectHarnessProbe') end,
        record={name=name,race='elf',class='trader',primaryFaction='guild',travelDestinations={}}}
end
local pc,npc,other=actor('1','Ада'),actor('2','Сэм'),actor('3','Сэм')
local sections={}
local function section(id)
    sections[id]=sections[id] or {setLifeTime=function() end,
        get=function(t,k) return t[k] end,getCopy=function(t,k) return t[k] end,
        set=function(t,k,v) t[k]=v end}
    return sections[id]
end
local options=section('SettingsProjectHarnessDialogue')
options.enabled,options.rewrite,options.draft,options.hover=true,true,false,false
local mode,marker,inbox,ack,style
local history,clock={},5
local function hex(s) return (s:gsub('.',function(c) return string.format('%02x',c:byte()) end)) end
local chosen={id='42',text='Hello!'}
local topics={town={infos={{id='1',text='Other answer'},chosen}},
    ['info refusal']={infos={{id='2',text='Go away.'}}}}
package.loaded['openmw.interfaces']={UI={getMode=function() return mode end}}
package.loaded['openmw.self']={object=pc,cell=cell}
package.loaded['openmw.core']={getRealTime=function() return clock end,
    dialogue={topic={records=topics}},
    factions={records={guild={name='Guild',ranks={{name='Novice'},{name='Master'}}}}}}
package.loaded['openmw.types']={
    Actor={isDead=function() return false end},
    Player={objectIsInstance=function(a) return a==pc end,getCrimeLevel=function() return 50 end},
    NPC={objectIsInstance=function(a) return a.record~=nil end,record=function(a) return a.record end,
        getFactionRank=function(a) return a==npc and 2 or 1 end,
        classes={records={trader={name='Trader'}}},races={records={elf={name='Elf'}}}}}
package.loaded['openmw.storage']={LIFE_TIME={GameSession=1},playerSection=section}
package.loaded['openmw.async']={callback=function(_,f) return f end}
package.loaded['openmw.ui']={
    showMessage=function(text,opts)
        assert(mode=='Dialogue' and opts.showInDialogue and not text:find('#'))
        history[#history+1]=text
    end,
    TYPE={Widget=1,TextEdit=2},create=function(w)
    if w.name:find('^OMWSE_Style_v1_') then
        assert(not style and w.props.ignorePointerEvents and not w.props.visible)
        style=w.name
        return {destroy=function() assert(style==w.name); style=nil end}
    elseif w.name:find('^OMWSE_Shown_v1_') then
        assert(not ack); ack=w.name
        return {destroy=function() assert(ack==w.name); ack=nil end}
    elseif w.name:find('^OMWSE_History_v1_') then
        assert(not inbox); inbox=w.events.textChanged
        return {destroy=function() inbox=nil end}
    elseif w.type==1 then
        assert(not marker and w.props.ignorePointerEvents and not w.props.visible)
        marker=w.name
    end
    return {destroy=function() if marker==w.name then marker=nil end end}
end}

local script=dofile('openmw/project-harness/scripts/project_harness/speaker.lua')
local events=script.eventHandlers
local tick=script.engineHandlers.onFrame
local function change(new)
    local old=mode
    mode=new
    events.UiModeChanged{oldMode=old,newMode=new,arg=mode and npc}
end
local function check(serial,index,text)
    local hex=text:gsub('.',function(c) return string.format('%02x',c:byte()) end)
    assert(marker=='OMWSE_Dialogue_Context_v1_'..serial..'_'..index..'_'..hex)
end
local function response(id,who,kind)
    events.DialogueResponse{actor=who or npc,type=kind or 'topic',recordId='town',infoId=id or chosen.id}
end
change('Dialogue')
check(1,0,'')
assert(style=='OMWSE_Style_v1_1_00')
for _,flags in ipairs({'01','11','10','00'}) do
    options.explicit_topic=flags:sub(1,1)=='1'
    options.italic_player=flags:sub(2,2)=='1'
    tick()
    assert(style=='OMWSE_Style_v1_1_'..flags and #history==0 and not ack)
end
response(nil,other)
response(nil,nil,'greeting')
options.rewrite=false
response()
options.rewrite=true
check(1,0,'')
response()
check(1,1,'Hello!')
response('2')
check(1,2,'Go away.')
response('3')
check(1,3,'')
local index=3
local function expect(raw,shown)
    chosen.text=raw
    response()
    index=index+1
    check(1,index,shown or '')
end
expect('%PCName, я ^name. @Город\127\127#\r\n@дом# 50%.','Ада, я Сэм. Город дом 50%.')
expect('%faction %rank %pcrank %nextpcrank %pcnextrank %pccrimelevel','Guild Master Novice Master Master 50')
expect('%cell %race %pcrace %class %pcclass','Balmora Elf Elf Trader Trader')
chosen.resultScript='untrusted'
expect('%pccrimelevel')
expect('%name','Сэм')
chosen.resultScript=nil
for _,raw in ipairs({'',' ','@bad','@#','@\127#','@a\127b#','#tag','{x}','\0','\194\128',
    '%secret','^unknown','50%%','50%^',string.rep('x',2049)}) do expect(raw) end
pc.record.name='@inject#'
expect('%pcname')
pc.record.name='^name'
expect('%pcname')
expect(string.rep('x',2048),string.rep('x',2048))
change(nil)
response()
assert(not marker and not style)
change('Dialogue')
check(2,0,'')
print('Topic reference checks passed.')

-- Enter, then a confirmed native topic, then the model's continuation.
local function send(role,id,q,text)
    inbox(role..' '..id..' '..q..' '..hex(text))
    tick()
end
assert(#history==0 and not ack)
options.remember=true
pc.record.name='Player'
chosen.text='Here is the guild.'
local q,r='1798798668956980000','1798798668956980001'
send('q',q,q,'Where is the guild?')
assert(ack=='OMWSE_Shown_v1_2_'..q..'_q' and history[1]=='Where is the guild?')
send('r',r,q,'Too soon')
assert(#history==1)
response()
check(2,1,chosen.text)
send('r',r,q,'Here, traveler.')
assert(history[2]=='Here, traveler.' and ack=='OMWSE_Shown_v1_2_'..r..'_r')
send('r',r,q,'Replay')
send('q',q,q,'Replay')
assert(#history==2)
local saved=script.engineHandlers.onSave()
assert(saved[2][4]=='Where is the guild?' and saved[2][5]=='Here, traveler.')
options.remember=false
options.rewrite=false
send('q','1798798668956980002','1798798668956980002','Добрый день')
local id='1798798668956980002'
response()
send('r','1798798668956980003',id,'Лишнее')
assert(#history==3 and history[3]=='Добрый день')
send('a',id,id,'Добрый день, путник.')
assert(history[4]=='Добрый день, путник.' and not script.engineHandlers.onSave())
send('a',id,id,'Ещё раз')
send('q','1798798668956980004','1798798668956980004','[беру хлеб]')
send('a','1798798668956980004','1798798668956980004','Ты медлишь.')
assert(#history==6 and history[6]=='Ты медлишь.')
local late=inbox
local stale='1798798668956980005'
inbox('q '..stale..' '..stale..' 41')
clock=clock+2
tick()
assert(#history==6)
inbox('q '..stale..' '..stale..' 42')
change(nil)
tick()
assert(not ack and not inbox and #history==6)
change('Dialogue')
late('q '..stale..' '..stale..' 43')
tick()
assert(not ack and #history==6)
send('q',stale,stale,'#{sTravel}')
assert(not history[7]:find('#'))
print('Dialogue-only transcript, guarded topic references and last-turn memory OK')
