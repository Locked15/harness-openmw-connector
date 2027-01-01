package.path='openmw/project-harness/?.lua;'..package.path
-- Isolated MENU settings contract, including persisted state and game locale.
local path = 'openmw/project-harness/'
local sections, registered, root, locale = {}, {}, nil, 'en'
local function playerSection(id)
    sections[id] = sections[id] or {
        data={},
        setLifeTime=function(s,v) assert(v=='session'); s.lifetime=v end,
        get=function(s,k) return s.data[k] end,
        getCopy=function(s,k) return s.data[k] end,
        subscribe=function(s,f) s.callback=f end,
        set=function(s,k,v) s.data[k]=v; s.callback() end,
    }
    return sections[id]
end
local keys = {}
local renderer
local settings = {
    registerRenderer=function(_,f) renderer=f end,
    registerPage=function(page)
        assert(page.key=='ProjectHarness')
        keys[page.name], keys[page.description] = true, true
    end,
    registerGroup=function(group)
        assert(group.permanentStorage and group.page=='ProjectHarness')
        keys[group.name], keys[group.description] = true, true
        local section = playerSection(group.key)
        for _, opt in ipairs(group.settings) do
            if section.data[opt.key] == nil then section.data[opt.key] = opt.default end
            registered[opt.key] = section
            keys[opt.name] = true
        end
    end,
}
package.loaded['openmw.storage'] = {playerSection=playerSection,LIFE_TIME={GameSession='session'}}
package.loaded['openmw.interfaces'] = {Settings=settings, MWUI={templates={}}}
package.loaded['openmw.async'] = {callback=function(_,f) return f end}
package.loaded['openmw.core'] = {l10n=function(name)
    assert(name=='ProjectHarness')
    return function(k) assert(k=='languageCode'); return locale end
end}
package.loaded['openmw.ui'] = {
    TYPE={Widget='widget'}, content=function(t) return t end,
    create=function(layout)
        assert(not root and layout.layer=='Windows' and layout.props.visible==false)
        assert(layout.props.ignorePointerEvents)
        root=layout
        root.destroy=function(self) assert(root==self); root=nil end
        return root
    end,
}
local function load()
    local frame = dofile(path..'scripts/project_harness/settings.lua').engineHandlers.onFrame
    frame(.01)
    return frame
end
local frame=load()
local function check(bits, fields)
    local prefix, hex=root.name:match('^OMWSE_Dialogue_v1_([01]+)_([0-9a-f]+)$')
    assert(bits==prefix and (#fields==19 or #fields==20))
    assert(hex:gsub('..',function(s) return string.char(tonumber(s,16)) end)==table.concat(fields,'|'))
end
local values={'auto','','en','','','','','','','','','','','0','0','1','','0',''}
check('111',values)
assert(not registered.language)
for _, lang in ipairs({'en','ru'}) do
    local text=assert(io.open(path..'l10n/ProjectHarness/'..lang..'.yaml'))
    local yaml='\n'..text:read('*a')
    text:close()
    for key in pairs(keys) do assert(yaml:find('\n'..key..': ',1,true),key) end
    assert(yaml:find('languageCode: "'..lang..'"',1,true))
end
local section=registered.profile
local edit=renderer('',function(s) section:set('profile',s) end).content[1].events.textChanged
edit('lab-1')
for _,bad in ipairs({'bad|field','bad\nline','https://invalid','sk-demo','ghp_demo',string.rep('x',65)}) do
    edit(bad)
    assert(section:get('profile')=='lab-1')
end
registered.mode:set('mode','offline')
for _,k in ipairs({'enabled','hover','draft','ai_drafts','speech_enabled','rewrite'}) do
    registered[k]:set(k,not registered[k]:get(k))
end
for i,k in ipairs({'chat','player_character','game_master','director','target','summary','stt','tts','voice','embed'}) do
    registered[k]:set(k,'m'..i)
    values[i+3]='m'..i
end
values[1],values[2],values[14],values[15],values[16]='offline','lab-1','1','1','0'
frame(.02)
check('000', values)
local previous=root
frame(1)
assert(root==previous)
locale,values[3]='ru','ru'
frame(1)
check('000',values)
root:destroy()
frame=load()
check('000',values)
registered.chat:set('chat','bad|override')
values[4]=''
frame(.02)
check('000',values)
local player, cell, mode = {}, {}
local npc={cell=cell,enabled=true,isValid=function() return true end}
local ui={getMode=function() return mode end, modes={'Dialogue','Travel'}}
package.loaded['openmw.interfaces'].UI=ui
package.loaded['openmw.self']={object=player,cell=cell}
local speech=57.8
local dest={cellId='Esm3ExteriorCell:-3:-3'}
local types={
    NPC={
        objectIsInstance=function(o) return o==npc end,
        record=function() return {travelDestinations={dest}} end,
        getDisposition=function(o,p) assert(o==npc and p==player); return 42 end,
        stats={skills={speechcraft=function(p) assert(p==player); return {modified=speech} end},
            reputation=function() return {current=-3} end},
    },
    Actor={isDead=function() return false end,stats={attributes={
        personality=function() return {modified=61} end}}},
}
package.loaded['openmw.types']=types
local script=dofile(path..'scripts/project_harness/speaker.lua')
local function change(new,arg,stats,route)
    local old=mode
    mode=new
    script.eventHandlers.UiModeChanged{oldMode=old,newMode=new,arg=arg}
    values[17],values[18]=stats,route
    frame(.01)
    check('000',values)
end
assert(sections.ProjectHarnessSpeaker.lifetime=='session')
change('Dialogue',npc,'57,61,-3,42','1')
local snapshot=sections.ProjectHarnessSpeaker:getCopy('current')
snapshot.facts={record='fargoth',intelligence=61,resistance=13,busy=false,
    duty=false,favor=true,theft=true,sneak=29}
sections.ProjectHarnessSpeaker:set('current',snapshot)
values[19]='666172676f7468,61,13,0,0,1,1,29'
frame(.02)
check('000',values)
snapshot.facts.sneak=nil
sections.ProjectHarnessSpeaker:set('current',snapshot)
values[19]=''
frame(.02)
check('000',values)
change('Travel',npc,'','0')
speech=63
change('Dialogue',nil,'63,61,-3,42','1')
change(nil,nil,'','0')
dest.cellId='Balmora'
types.NPC.getDisposition=nil
types.NPC.stats.reputation=nil
change('Dialogue',npc,'63,61,0,50','0')
speech=nil
change('Dialogue',npc,'','0')
speech=9
change('Dialogue',npc,'9,61,0,50','0')
script.engineHandlers.onLoad()
values[17]=''
frame(.01)
check('000',values)
-- Identically named objects and restored slots never share a conversation.
npc.id='0x10'
values[20]='1:30783130'
change('Dialogue',npc,'9,61,0,50','0')
script.engineHandlers.onLoad()
values[17],values[20]='',nil
frame(.01)
check('000',values)
script=dofile(path..'scripts/project_harness/speaker.lua')
values[20]='2:30783130'
change('Dialogue',npc,'9,61,0,50','0')
npc.id='0x11'
values[20]='3:30783131'
change('Dialogue',npc,'9,61,0,50','0')
values[20]=nil
change(nil,nil,'','0')
print('Project Harness settings passed')
