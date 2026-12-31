-- Real PLAYER and GLOBAL scripts, deterministic engine and IPC stubs.
package.path = 'openmw/zdorpgai/?.lua;' .. package.path
local json = require('scripts.zdorpgai.json')
local cell = {name = 'Tavern'}
local player = {recordId='player', cell=cell, position={x=0,y=0,z=0}}
local npc = {recordId='merchant', id='0x000010', cell=cell, position={x=100,y=0,z=0}}
local replacement = {recordId=npc.recordId, id='0x000011', cell=cell, position=npc.position}
local now, paused, down, active, mode, target = 0, false, false, true, nil, npc
local audio, stopped, failSay = 0, 0, false
local hud, messages = {}, {}
local content, global, localScript
local log = print
print = function(line)
    local body = line:match('^%[ZDORPG_MSG%](.+)')
    if body then table.insert(messages, json.decode(body)) end
end
local function no() return false end
local function noop() end
local vec = {}
local function vector() return vec end
setmetatable(vec, {__add=vector, __mul=vector, __sub=vector})
vec.inverse, vec.apply, vec.normalize = vector, vector, vector
package.loaded['openmw.camera'] = {getPosition=vector, getViewTransform=vector}
package.loaded['openmw.nearby'] = {castRenderingRay=function() return {hitObject=target} end}
package.loaded['openmw.util'] = {vector3=vector, vector2=vector, color={rgb=noop}}
package.loaded['openmw.ui'] = {
    TYPE={}, ALIGNMENT={}, showMessage=noop,
    screenSize=function() return {x=1280} end,
    create=function(data)
        local text = data.props.text
        hud[text] = true
        return {destroy=function() hud[text]=nil end}
    end,
}
package.loaded['openmw.input'] = {
    KEY={V=99}, isKeyPressed=function(k) assert(k == 99) return down end,
    isAltPressed=no, isSuperPressed=no, isCtrlPressed=no,
}
local page, group, changed, speechEnabled
package.loaded['openmw.interfaces'] = {
    UI={getMode=function() return mode end},
    Settings={
        registerPage=function(spec) page=spec end,
        registerGroup=function(spec) group=spec end,
    },
}
require('scripts.zdorpgai.settings')
assert(page.key=='Harness' and group.page==page.key and group.permanentStorage==true)
local option = group.settings[1]
assert(group.key=='SettingsHarnessVoice' and option.key=='speechEnabled')
assert(option.renderer=='checkbox' and option.default==true)
package.loaded['openmw.async'] = {callback=function(_, fn) return fn end}
package.loaded['openmw.storage'] = {
    playerSection=function(name)
        assert(name==group.key)
        return {
            get=function(_,key) assert(key==option.key) return speechEnabled end,
            subscribe=function(_,fn) changed=fn end,
        }
    end,
}
local function setSpeech(value)
    speechEnabled = value
    changed(group.key, value ~= nil and option.key or nil)
end
package.loaded['openmw.self'] = {object=player, isActive=function() return active end}
package.loaded['openmw.types'] = {
    NPC={
        objectIsInstance=function(actor) return actor == npc or actor == replacement end,
        record=function() return {name='Trader'} end,
    },
    Actor={isDead=function(actor) return actor.dead end},
    Player={objectIsInstance=function(actor) return actor == player end},
}
package.loaded['openmw.world'] = {activeActors={npc,player}}
package.loaded['openmw.vfs'] = {open=function()
    return {read=function() return content end,close=noop}
end}
package.loaded['openmw.core'] = {
    l10n=function() return noop end,
    getRealTime=function() return now end,
    isWorldPaused=function() return paused end,
    sound={
        say=function(_, actor)
            if failSay then error('audio unavailable') end
            assert(actor == npc)
            audio=audio+1
        end,
        stopSay=function(actor) assert(actor == npc) stopped=stopped+1 end,
    },
    sendGlobalEvent=function(kind,data) global.eventHandlers[kind](data) end,
}
function player:sendEvent(kind,data) localScript.eventHandlers[kind](data) end
global = require('scripts.zdorpgai.global')
localScript = require('scripts.zdorpgai.player')
local function poll()
    for _=1,5 do global.engineHandlers.onUpdate(0.01) end
end
local id = 0
local function connect(session)
    id = 0
    content = 'session:' .. session .. '\n'
    poll()
end
local function command(kind,data)
    id = id+1
    content = content .. json.encode({id=id,type=kind,data=data}) .. '\n'
    poll()
end
local function frame(pressed,elapsed)
    down = pressed
    now = now + (elapsed or 0)
    localScript.engineHandlers.onFrame(elapsed or 0)
end
local function last(kind)
    local msg = messages[#messages]
    assert(msg.type == kind, msg.type .. ' instead of ' .. kind)
    return msg
end

global.engineHandlers.onPlayerAdded(player)
connect('legacy')
local count = #messages
setSpeech(false)
setSpeech(nil)
frame(false)
frame(true)
command('HarnessStatus',{text='Invalid'})
assert(#messages == count and not hud.Invalid)
command('GetCharactersWhoHear',{characterId='player'})
local legacy = last('GetCharactersWhoHear').data.characters[1]
assert(not legacy.name and not legacy.instanceId)
content = 'session:h1-stale\n{"id":1,"type":"HarnessStatus","data":{"text":"Old"}}\n'
poll()
poll()
assert(not hud.Old)
connect('h1-one')
local setting = last('HarnessSpeechSetting').data
assert(setting.enabled==true and setting.sessionId=='h1-one' and setting.player==nil)
count = #messages
frame(true) -- Already pressed at handshake.
assert(#messages == count)
frame(false)
frame(true)
local press = last('HarnessPress')
assert(press.data.playerId=='player' and press.data.npcId=='merchant' and press.data.instanceId==npc.id)
count = #messages
frame(true,0.249)
assert(#messages == count)
frame(true,0.001)
last('HarnessHeld')
frame(false)
last('HarnessRelease')
count = #messages
frame(false,0.5)
assert(#messages == count)
command('GetCharactersWhoHear',{characterId='player'})
local entry = last('GetCharactersWhoHear').data.characters[1]
assert(entry.name=='Trader' and entry.instanceId==npc.id)
command('HarnessStatus',{text='Слушаю'})
assert(hud['Слушаю'])
command('HarnessStatus',{text=''})
assert(not hud['Слушаю'])

for _, block in ipairs({
    function(v) paused=v end,
    function(v) mode=v and 'Dialogue' or nil end,
    function(v) active=not v end,
    function(v) player.dead=v end,
    function(v) player.cell=v and {} or cell end,
}) do
    frame(false)
    frame(true)
    last('HarnessPress')
    block(true)
    frame(true)
    last('HarnessCancel')
    block(false)
    count = #messages
    frame(true,0.5)
    frame(false)
    assert(#messages == count)
end
target=nil
frame(true)
assert(not last('HarnessPress').data.npcId)
frame(false,1.3)
last('HarnessCancel')

local speech={npcId='merchant', instanceId=npc.id, text='Ответ', durationSec=2, mp3Name='voice_001.mp3'}
command('HarnessSubtitle',speech)
local receipt=last('HarnessReceipt')
assert(receipt.responseTo==id and receipt.data.npcId=='merchant' and receipt.data.audio==false)
assert(receipt.data.instanceId==npc.id)
assert(hud['Trader: Ответ'] and audio==0)
command('HarnessInterrupt')
assert(not hud['Trader: Ответ'] and stopped==0)
local free = {sessionId='h1-one', player=player, npcId=npc.recordId, instanceId=npc.id, hex='6162'}
global.eventHandlers.HarnessFreeLine(free)
assert(last('HarnessFreeLine').data.instanceId==npc.id)
local world = package.loaded['openmw.world']
world.activeActors = {player,replacement}
command('GetCharactersWhoHear',{characterId='player'})
assert(last('GetCharactersWhoHear').data.characters[1].instanceId==replacement.id)
command('GetNpcInfo',{npcId=npc.recordId,instanceId=npc.id})
assert(last('GetNpcInfo').data.error=='not_found')
count = #messages
global.eventHandlers.HarnessFreeLine(free)
global.eventHandlers.HarnessInput({sessionId='h1-one',kind='HarnessPress',playerId='player',
    npcId=npc.recordId,instanceId=npc.id})
command('SayMp3File',speech)
command('HarnessSubtitle',speech)
speech.instanceId=nil
command('HarnessSubtitle',speech)
speech.instanceId=npc.id
assert(#messages==count and audio==0 and not hud['Trader: Ответ'])
world.activeActors = {npc,player,replacement}
command('GetCharactersWhoHear',{characterId='player'})
assert(not next(last('GetCharactersWhoHear').data.characters))
world.activeActors = {npc,player}
count = #messages
npc.dead = true
command('HarnessSubtitle',speech)
npc.dead = false
npc.position.x=1051
command('HarnessSubtitle',speech)
npc.position.x=100
assert(#messages==count and not hud['Trader: Ответ'])
command('SayMp3File',speech)
assert(audio==1 and last('HarnessReceipt').data.audio==true)
command('HarnessInterrupt')
command('HarnessInterrupt')
assert(stopped==1 and not next(hud))
failSay = true
command('SayMp3File',speech)
assert(last('HarnessReceipt').data.audio==false and hud['Trader: Ответ'])
failSay = false

frame(false)
frame(true)
last('HarnessPress')
connect('h1-two')
count = #messages
global.eventHandlers.HarnessInput({sessionId='h1-one',kind='HarnessPress',playerId='player'})
localScript.eventHandlers.HarnessStatus({sessionId='h1-one',text='Old'})
frame(false)
assert(#messages==count and not next(hud))
local save = global.engineHandlers.onSave()
local localSave = localScript.engineHandlers.onSave()
connect('h1-three')
command('SayMp3File',speech)
assert(audio==2)
localScript.engineHandlers.onLoad(localSave)
global.engineHandlers.onLoad(save)
last('GameSaveLoad')
count = #messages
poll()
frame(false)
frame(true)
assert(audio==2 and #messages==count and not next(hud))
connect('h1-four')
frame(false)
frame(true)
last('HarnessPress')
frame(false)

-- Only the active player in this session may change speech. The voice
-- command can already be in flight when the checkbox is switched off.
command('SayMp3File',speech)
assert(audio==3 and stopped==1 and hud['Trader: '])
count = #messages
local receive = global.eventHandlers.HarnessSpeechSetting
receive(nil)
receive({sessionId='h1-one', player=player, playerId='player', enabled=false})
receive({sessionId='h1-four', player=npc, playerId='player', enabled=false})
receive({sessionId='h1-four', player=player, playerId='merchant', enabled=false})
receive({sessionId='h1-four', player=player, playerId='player', enabled='false'})
changed(group.key,'other')
assert(#messages==count and stopped==1)
setSpeech(false)
assert(stopped==2 and hud['Trader: Ответ'] and last('HarnessSpeechSetting').data.enabled==false)
count = #messages
setSpeech(false)
setSpeech('false')
setSpeech(false)
assert(#messages==count and stopped==2)
localScript.eventHandlers.ZdorpgShowSpeech({
    sessionId='h1-four', npcName='Trader', text='Queued', animate=true, durationSec=2,
})
assert(hud['Trader: Queued'])
command('SayMp3File',speech)
assert(audio==3 and last('HarnessReceipt').data.audio==false and hud['Trader: Ответ'])
connect('h1-five')
setting = last('HarnessSpeechSetting').data
assert(setting.sessionId=='h1-five' and setting.enabled==false)
command('SayMp3File',speech)
assert(audio==3 and stopped==2 and hud['Trader: Ответ'])
setSpeech(nil) -- Reset to the default. Do not replay old text.
assert(last('HarnessSpeechSetting').data.enabled==true and audio==3)
command('SayMp3File',speech)
assert(audio==4 and last('HarnessReceipt').data.audio==true)
frame(false,2.1)
setSpeech(false)
assert(stopped==2)
setSpeech(true)
log('Lua push-to-talk and receipts OK')

-- End-to-end test. The Rust client owns the command file; GLOBAL writes the log.
if arg[1] == '--client' then
    local output = assert(io.open(arg[3], 'a'))
    print = function(line)
        output:write('[Test] ',line,'\n')
        output:flush()
    end
    npc.recordId = 'arrille'
    target = npc
    package.loaded['openmw.types'].NPC.record = function() return {name='Arrille'} end
    local received = {}
    local originalEvent = player.sendEvent
    function player:sendEvent(kind,data)
        if kind == 'ZdorpgShowSpeech' then table.insert(received,data.text) end
        originalEvent(self,kind,data)
    end
    local function await(predicate)
        local deadline=os.time()+8
        repeat
            local file=assert(io.open(arg[2],'r'))
            content=file:read('*a')
            file:close()
            poll()
            if predicate() then return end
            os.execute('sleep 0.02')
        until os.time()>=deadline
        error('timeout with '..#received..' replies')
    end
    await(function() return content:match('^session:h1%-') end)
    local function ask()
        frame(false,0.01)
        frame(true,0.01)
        frame(true,0.26)
        frame(false,0.01)
    end
    local before = audio
    local emptySave = global.engineHandlers.onSave()
    if arg[4] == '--pcm-once' then
        print('[PROBE] ready')
        await(function() return #received==1 end)
        assert(received[1]=='Меня зовут Аррилл.')
        print('[PROBE] first')
        await(function() return #received==2 end)
        assert(received[2]=='Я уже представился. Хочешь посмотреть товар?')
        assert(audio == before)
        await(function() return not content:find('HarnessSubtitle') end)
        output:close()
        log('PCM and text with subtitles only OK')
        return
    end
    ask()
    await(function() return #received==1 end)
    assert(received[1]=='Меня зовут Аррилл.')
    local knownSave = global.engineHandlers.onSave()
    ask()
    await(function() return #received==2 end)
    assert(received[2]=='Я уже представился. Хочешь посмотреть товар?')
    assert(audio==before+2)
    -- Restoring an older save invalidates the session and all its memories.
    local previous=content:match('^session:([^\n]+)')
    localScript.engineHandlers.onLoad(localSave)
    global.engineHandlers.onLoad(emptySave)
    await(function() return content:match('^session:h1%-') and content:match('^session:([^\n]+)')~=previous end)
    ask()
    await(function() return #received==3 end)
    assert(received[3]==received[1])
    await(function() return not content:find('SayMp3File') end)
    previous=content:match('^session:([^\n]+)')
    localScript.engineHandlers.onLoad(localSave)
    global.engineHandlers.onLoad(knownSave)
    await(function() return content:match('^session:h1%-') and content:match('^session:([^\n]+)')~=previous end)
    ask()
    await(function() return #received==4 end)
    assert(received[4]==received[2])
    await(function() return not content:find('SayMp3File') end)
    output:close()
    log('Client and Lua: two turns and two save branches OK')
end

if not arg[1] then
    -- A stale mailbox cannot arm a subsequent manual conversation.
    local actor = require('openmw.types').Actor
    actor.getStance = function() return 0 end
    actor.STANCE = {Nothing=0}
    require('openmw.types').NPC.record = function() return {servicesOffered={Barter=true}} end
    local self = require('openmw.self')
    self.controls, self.cell = {}, cell
    local focus, armed, opened = nil, nil, false
    require('openmw.camera').getFocusRay = function() return {hitObject=focus} end
    npc.enabled, npc.isValid = true, function() return true end
    function npc:harnessBarterTicket(token) assert(not armed) armed=token end
    function npc:activateBy(who) assert(who==require('openmw.self') and armed=='125') opened=true end
    local function stage(key, session)
        localScript.eventHandlers.HarnessBarter({sessionId=session or 'h1-five',target=npc,
            instanceId=npc.id,ticket=key})
    end
    stage('123')
    focus=player
    stage('124')
    focus=npc
    stage('124','h1-stale')
    stage('bad')
    self.controls.sneak=true
    stage('124')
    self.controls.sneak=false
    command('HarnessBarter',{sessionId='h1-five',npcId=npc.recordId,instanceId=replacement.id,ticket='123'})
    assert(not armed and not opened)
    stage('125')
    assert(opened)
    log('Lua trade requires current focus, ticket, session and stance OK')
end
