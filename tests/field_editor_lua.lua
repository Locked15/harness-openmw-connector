-- Synthetic UI and item state only. Use the real embedded bilingual catalogs.
package.path='openmw/project-harness/?.lua;'..package.path
local function catalog(language)
    local values={}
    for line in io.lines('openmw/project-harness/l10n/ProjectHarness/'..language..'.yaml') do
        local k,v=line:match('^(field_%w_?[%w_]*): "(.*)"$')
        if k then assert(not values[k]); values[k]=v end
    end
    return values
end
local en,ru=catalog('en'),catalog('ru')
for k in pairs(en) do assert(ru[k],k) end
for k in pairs(ru) do assert(en[k],k) end
for _,k in ipairs({'field_enabled','field_timeout','field_pending','field_unavailable','field_lost'}) do
    assert(ru[k] and en[k],k)
end
local lang=en
local function localize(key,args)
    return (assert(lang[key],key):gsub('{name}',args and args.name or ''))
end
local clock,sim,paused,cursor,held=0,0,false,false,false
local target,root,message,delivered,accepted,activated,inventory=nil,nil,nil,{},0,0,2
local function pos(n)
    return setmetatable({x=n},{__sub=function(a,b)
        return {length=function()return math.abs(a.x-b.x)end}
    end})
end
local function yes() return true end
local function no() return false end
local function actor(id)
    return {id=id,recordId='person',cell='room',position=pos(90),npc=true,enabled=true,isValid=yes}
end
local npc,other=actor('one'),actor('two')
local player=actor('player')
player.position=pos(0)
local me={object=player,cell=player.cell,position=player.position,isActive=yes}
local key={H=1,Y=2,Escape=3,Enter=4,NP_Enter=5}
local ui={modes={}}
function ui.getMode() return ui.modes[#ui.modes] end
function ui.addMode(mode,options)
    assert(not ui.getMode() and mode=='Interface' and not next(options.windows))
    ui.modes={mode}
end
function ui.removeMode(mode)
    assert(mode=='Interface' and ui.getMode()==mode and #ui.modes==1)
    ui.modes={}
end
local p=package.loaded
p['openmw.interfaces']={UI=ui,MWUI={templates={boxSolid={}}}}
p['openmw.async']={callback=function(_,f)return f end}
p['openmw.input']={KEY=key,isKeyPressed=function(k)assert(k==key.Y);return held end}
p['openmw.camera']={getFocusRay=function()return {hitObject=target} end}
p['openmw.core']={l10n=function(name)assert(name=='ProjectHarness');return localize end,
    isWorldPaused=function()return paused end,getRealTime=function()return clock end,
    getSimulationTime=function()return sim end}
p['openmw.self']=me
p['openmw.util']={vector2=function(x,y)return{x=x,y=y}end,color={rgb=yes}}
p['openmw.nearby']={items={}}
p['openmw.ui']={TYPE={Widget='widget',Text='text',TextEdit='edit'},
    screenSize=function()return{x=1024,y=720}end,
    getCursorVisible=function()return cursor end,
    content=function(t)return t end,
    showMessage=function(text)message=text end,
    create=function(layout)
        assert(not root and layout.layer=='Windows' and layout.props.visible)
        root=layout
        function root:destroy() assert(root==self);root=nil end
        return root
    end}
p['openmw.types']={
    NPC={objectIsInstance=function(o)return o.npc end,isWerewolf=no},
    Actor={isDead=function(o)return o.dead end,canMove=yes,getKnockedDown=no,
        inventory=function(who)assert(who==player);return {countOf=function()return inventory end}end},
    Player={getControlSwitch=yes,CONTROL_SWITCH={Controls=1}},
    Item={objectIsInstance=function(o)return not o.npc end},
    Miscellaneous={objectIsInstance=yes,record=function(o)return o end},
    Ingredient={objectIsInstance=no},
}
local editor=require('scripts.project_harness.field_editor')
editor.init(function(text,to)
    assert(not ui.getMode() and not root and not editor.isOpen() and to==npc)
    delivered[#delivered+1]=text
end)
local function press(k,ctrl)
    editor.onKeyPress{code=key[k],symbol='р',withCtrl=ctrl}
end
local function frame(dt)
    clock=clock+(dt or .05)
    if not paused and not ui.getMode() then sim=sim+(dt or .05) end
    editor.onFrame()
end
local function enter(text)
    press('H')
    assert(editor.isOpen() and root.name=='OMWSE_Editor_v1')
    local field
    local function scan(box)
        if box.type=='edit' then assert(not field and box.props.visible);field=box end
        for _,child in ipairs(box.content or {}) do scan(child) end
    end
    scan(root)
    field.events.textChanged(text)
    field.events.keyPress{code=key.Enter}
    press('Enter')
    frame()
    return field.events
end

-- No target or a foreign UI cannot initiate the editor.
press('H');assert(not root and message==en.field_lost)
target=npc
message=nil
cursor=true;press('H');assert(not root and not message);cursor=false
paused=true;press('H');assert(not root);paused=false
press('H',true);assert(not root)
ui.modes={'Dialogue'};press('H');assert(not root);ui.modes={}
press('H');ui.modes={'Dialogue'};frame();assert(not root and ui.getMode()=='Dialogue');ui.modes={}
local stale=enter('Hello')
assert(not root and #delivered==0)
frame();assert(delivered[1]=='Hello')
press('H');stale.textChanged('wrong');stale.keyPress{code=key.Escape};assert(root)
editor.onLoad();assert(not root)
enter('hello');target=other;frame();assert(#delivered==1)
target=npc
for _,bad in ipairs({'[]','[ ]','[a][b]','foo [a]','[a] b','[a[b]]','[a','a]','x#y','a\nb',('a'):rep(385)}) do
    enter(bad);assert(root and root.name=='OMWSE_Editor_v1' and message==en.field_invalid)
    press('Escape')
end
held=true
local old=enter('[look]')
old.textChanged('changed')
press('Y');frame();assert(root and #delivered==1)
held=false;frame();press('Y',true);frame();assert(root)
press('Y');frame();frame();frame()
assert(#delivered==2 and delivered[2]=='[look]')
local function accept()
    assert(not ui.getMode() and not root)
    accepted=accepted+1
end
assert(not editor.confirm(other,'Trade?',accept))
assert(editor.confirm(npc,'Trade?',accept))
press('Y');frame();assert(root and accepted==0)
press('Escape');frame();assert(accepted==0 and not root)
assert(editor.confirm(npc,'Trade?',accept))
frame();press('Y');frame();target=other;frame();assert(accepted==0)
target=npc
assert(editor.confirm(npc,'Trade?',accept))
frame();press('Y');frame();frame();frame();assert(accepted==1)

local cup={id='item',recordId='misc_com_wood_cup_01',name='Wooden Cup',cell='room',count=1,
    owner={},enabled=true,isValid=yes,position=pos(70)}
function cup:activateBy(who)
    assert(who==me and not ui.getMode() and target==self)
    activated=activated+1
end
target=cup
p['openmw.nearby'].items={cup}
local function approve()
    frame();press('Y');frame();frame()
end
for _,word in ipairs({'[steal the cup]','[take bread]','[take a cup and run]','hello'}) do
    enter(word);assert(root.name=='OMWSE_Editor_v1');press('Escape')
end
for k,v in pairs({mwscript='quest',isKey=true,globalVariable='owned',count=2,parentContainer={}}) do
    local before=cup[k];cup[k]=v
    enter('[take cup]');assert(root.name=='OMWSE_Editor_v1');press('Escape');cup[k]=before
end
cup.owner.recordId='owner';enter('[take the mug]');assert(message==en.field_owned);press('Escape')
cup.owner={}
enter('[take cup]');cup.owner.factionId='f';approve();cup.owner={}
enter('[take cup]');target=npc;approve();target=cup
enter('[take cup]');cup.position=pos(180);approve();cup.position=pos(70)
enter('[take cup]');editor.close();frame()
assert(activated==0 and #delivered==2)
lang=ru
enter('[Я беру кружку]');approve()
assert(activated==1 and editor.isOpen())
inventory=inventory+1;frame();assert(editor.isOpen())
cup.count=0;frame()
assert(not editor.isOpen() and message==localize('field_taken',{name=cup.name}))
cup.count=1
lang=en
enter('[I pick up the cup.]');approve();frame(3)
assert(activated==2 and message==en.field_unverified and not editor.isOpen())
assert(#delivered==2 and accepted==1)
print('Field editor and isolated item activation OK')
