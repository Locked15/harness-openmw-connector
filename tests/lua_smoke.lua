-- Exercise the real GLOBAL script with a fake OpenMW engine.
package.path = 'openmw/zdorpgai/?.lua;' .. package.path
local json = require('scripts.zdorpgai.json')
local cell = {name = 'Demo Tavern'}
local npc = {recordId='demo_merchant', cell=cell, position={x=175,y=0,z=0}}
local player = {recordId='player', cell=cell, position={x=0,y=0,z=0}}
local subtitles, audio, messages, ack = {}, {}, {}, 0
function player:sendEvent(kind, data)
    if kind == 'ZdorpgShowSpeech' then table.insert(subtitles, data.text) end
end
package.loaded['openmw.types'] = {
    NPC = {
        record = function() return {name='Торговец', race='dark elf', isMale=true} end,
        objectIsInstance = function(actor) return actor == npc end
    },
    Actor = {
        stats = {dynamic={health=function() return {current=1,base=1} end}},
        isDead = function() return false end
    }
}
package.loaded['openmw.core'] = {getRealTime=os.clock,sound={say=function(path, actor)
    assert(actor == npc)
    table.insert(audio,path)
end}}
package.loaded['openmw.world'] = {activeActors={npc}}
package.loaded['openmw.util'] = {}
local content = 'session:ab12cd34\n'
package.loaded['openmw.vfs'] = {open=function(path)
    assert(path=='zdorpgai_to_mod.txt')
    return {read=function() return content end,close=function() end}
end}
local log = print
print = function(line)
    local body = line:match('^%[ZDORPG_MSG%](.+)')
    if body then table.insert(messages,json.decode(body)) end
    ack = tonumber(line:match('^%[ZDORPG_ACK%](%d+)')) or ack
end
local mod = require('scripts.zdorpgai.global')
local function poll()
    for _=1,5 do mod.engineHandlers.onUpdate(0.01) end
end
poll()
assert(messages[1].type=='StartSessionAck' and messages[1].data.sessionId=='ab12cd34')
mod.engineHandlers.onPlayerAdded(player)
mod.engineHandlers.onActorActive(npc)
poll()
mod.eventHandlers.ZdorpgTargetChanged({playerId='player',npcId=npc.recordId})
if arg[1]=='--live' then
    -- Recreate the game with an already loaded player and append to an actual log.
    local file=assert(io.open(arg[3],'a'))
    print=function(line)
        file:write(line,'\n')
        file:flush()
    end
    local function await(pattern)
        local deadline=os.time()+8
        repeat
            local f=assert(io.open(arg[2],'r'))
            content=f:read('*a')
            f:close()
            local before=mod.engineHandlers.onSave().currentSessionId
            poll()
            if before~=mod.engineHandlers.onSave().currentSessionId then
                local session = mod.engineHandlers.onSave().currentSessionId
                mod.eventHandlers.ZdorpgTargetChanged({
                    playerId='player', npcId=npc.recordId,
                    sessionId=session:sub(1,3)=='h1-' and session or nil,
                })
            end
            if content:find(pattern,1,true) then return end
            os.execute('sleep 0.03')
        until os.time()>=deadline
        error('probe timeout')
    end
    await('GetCharactersWhoHear')
    await('SayMp3File')
    assert(#audio==1 and #subtitles==1)
    file:close()
    log('Live file handshake OK')
    return
end
local commands = {}
for line in io.lines(arg[1] or 'tests/fixtures/zdorpgai_to_mod.txt') do
    if line:sub(1,1)=='{' then table.insert(commands,line) end
end
content=content..commands[1]..'\n'..commands[2]..'\n'
poll()
assert(ack==2 and #audio==0)
assert(messages[5].responseTo==1 and messages[5].data.objectId==npc.recordId)
assert(messages[6].responseTo==2 and messages[6].data.characters[1].distanceMeters==2.5)
content=content..commands[3]..'\n'
poll()
poll()
assert(ack==3 and #audio==1 and audio[1]=='Sound/zdorpgai_mp3/voice_001.mp3')
assert(#subtitles==1 and subtitles[1]=='Да, я здесь. Что тебе нужно?')
local invalid=json.decode(commands[3])
invalid.id=4
invalid.data.mp3Name='../bad.mp3'
content=content..json.encode(invalid)..'\n'
poll()
assert(ack==4 and #audio==1)
npc.cell={}
invalid.id=5
invalid.data.mp3Name='voice_002.mp3'
content=content..json.encode(invalid)..'\n'
poll()
assert(ack==5 and #audio==1 and #subtitles==1)
log('Lua bridge OK')
