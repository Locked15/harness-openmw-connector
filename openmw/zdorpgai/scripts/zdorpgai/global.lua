-- Project Harness, 2026-12-31: restrict dispatch and refresh actors before use.
-- ZDORPG Global Script
-- Handles IPC polling, command dispatch, world state tracking

local core = require('openmw.core')
local types = require('openmw.types')
local util = require('openmw.util')
local vfs = require('openmw.vfs')
local world = require('openmw.world')

local ipc = require('scripts.zdorpgai.ipc')

-- State
local POLL_INTERVAL_FRAMES = 5
local frameCounter = 0
local lastSeenClientMsgId = 0
local modMsgCounter = 0
local lastCellName = nil
local playerObject = nil
local activeNpcs = {}
local clientConnected = false
local currentSessionId = nil

-------------------------------------------------------------------------------
-- Outgoing helpers
-------------------------------------------------------------------------------

local function publish(msgType, data)
    modMsgCounter = ipc.sendMessage(msgType, data, nil, modMsgCounter)
end

local function respond(msgType, responseTo, data)
    modMsgCounter = ipc.sendMessage(msgType, data, responseTo, modMsgCounter)
end

-------------------------------------------------------------------------------
-- Character info gathering
-------------------------------------------------------------------------------

local function getCharacterInfo(gameObject)
    local ok, record = pcall(types.NPC.record, gameObject)
    if not ok or not record then return nil end

    local health = types.Actor.stats.dynamic.health(gameObject)

    return {
        objectId = gameObject.recordId,
        name = record.name,
        race = record.race,
        sex = record.isMale and 'male' or 'female',
        isDead = types.Actor.isDead(gameObject),
        healthCurrent = health.current,
        healthMax = health.base,
    }
end

-------------------------------------------------------------------------------
-- Incoming message handlers
-------------------------------------------------------------------------------

local function handleGetPlayerInfo(msg)
    if not playerObject then
        respond('GetPlayerInfo', msg.id, { error = 'no_player' })
        return
    end
    local info = getCharacterInfo(playerObject)
    if not info then
        respond('GetPlayerInfo', msg.id, { error = 'info_failed' })
        return
    end
    respond('GetPlayerInfo', msg.id, {
        objectId = info.objectId,
        name = info.name,
        race = info.race,
        sex = info.sex,
    })
end

local function handleGetNpcInfo(msg)
    local data = msg.data or {}
    if not data.npcId then
        respond('GetNpcInfo', msg.id, { error = 'missing_npcId' })
        return
    end
    local npc = activeNpcs[data.npcId]
    if not npc then
        respond('GetNpcInfo', msg.id, { error = 'not_found' })
        return
    end
    local info = getCharacterInfo(npc)
    if not info then
        respond('GetNpcInfo', msg.id, { error = 'info_failed' })
        return
    end
    respond('GetNpcInfo', msg.id, {
        objectId = info.objectId,
        name = info.name,
        race = info.race,
        sex = info.sex,
    })
end

local function handleSayMp3File(msg)
    local data = msg.data or {}
    local number = type(data.mp3Name) == 'string' and data.mp3Name:match('^voice_(%d%d%d)%.mp3$')
    if not number or tonumber(number) < 1 or tonumber(number) > 10 then return end
    if type(data.text) ~= 'string' or #data.text > 2048 then return end
    if type(data.durationSec) ~= 'number' or not (data.durationSec > 0 and data.durationSec <= 60) then return end
    local npc = activeNpcs[data.npcId]
    if not npc then
        print('[ZDORPG] SayMp3File: NPC not found in activeNpcs: ' .. tostring(data.npcId))
        return
    end
    if not playerObject or npc.cell ~= playerObject.cell or types.Actor.isDead(npc) then return end
    local a, b = npc.position, playerObject.position
    if (a.x-b.x)^2 + (a.y-b.y)^2 + (a.z-b.z)^2 >= (15*70)^2 then return end
    print('[ZDORPG] SayMp3File: playing ' .. tostring(data.mp3Name) .. ' for ' .. tostring(data.npcId))
    local okSay, err = pcall(core.sound.say, 'Sound/zdorpgai_mp3/' .. data.mp3Name, npc, '')
    if not okSay then
        print('[ZDORPG] Error playing voice: ' .. tostring(err))
    end
    if playerObject and data.text and data.text ~= '' then
        local npcName = data.npcId or '???'
        local okRec, record = pcall(types.NPC.record, npc)
        if okRec and record then
            npcName = record.name
        end
        playerObject:sendEvent('ZdorpgShowSpeech', {
            npcName = npcName,
            text = data.text,
            animate = true,
            durationSec = data.durationSec,
        })
    end
end

local function handleSpeechRecognitionInProgress(msg)
    if not playerObject then return end
    local data = msg.data or {}
    playerObject:sendEvent('ZdorpgShowListening', {
        text = data.text or '',
    })
end

local function handleSpeechRecognitionComplete(msg)
    if not playerObject then return end
    local data = msg.data or {}
    playerObject:sendEvent('ZdorpgShowListening', {
        text = data.text or '',
    })
end

local function handlePlayerStartSpeak(msg)
    if playerObject then
        playerObject:sendEvent('ZdorpgShowListening', {})
    end
end

local function handlePlayerStopSpeak(msg)
    -- Don't hide listening here; let SpeechRecognitionComplete or the
    -- 4-second auto-hide timer handle it instead.
end

local function showConnectedIndicator()
    if playerObject then
        playerObject:sendEvent('ZdorpgNotify', { text = 'ZdoRPG connected' })
    end
end

local function handleGetCharactersWhoHear(msg)
    local data = msg.data or {}
    local characterId = data.characterId
    if not characterId then
        respond('GetCharactersWhoHear', msg.id, { characters = {} })
        return
    end

    -- Find the speaking character
    local speaker = nil
    if playerObject and playerObject.recordId == characterId then
        speaker = playerObject
    else
        speaker = activeNpcs[characterId]
    end

    if not speaker then
        respond('GetCharactersWhoHear', msg.id, { characters = {} })
        return
    end

    local okPos, speakerPos = pcall(function() return speaker.position end)
    if not okPos or not speakerPos then
        respond('GetCharactersWhoHear', msg.id, { characters = {} })
        return
    end

    local maxDistMeters = data.maxDistanceMeters or (2000 / 70)
    local maxDistUnits = maxDistMeters * 70
    local hearingRangeSq = maxDistUnits * maxDistUnits
    local characters = {}
    for id, npc in pairs(activeNpcs) do
        if id ~= characterId and npc.cell == speaker.cell then
            local okDead, isDead = pcall(types.Actor.isDead, npc)
            if okDead and not isDead then
                local okNpc, npcPos = pcall(function() return npc.position end)
                if okNpc and npcPos then
                    local dx = npcPos.x - speakerPos.x
                    local dy = npcPos.y - speakerPos.y
                    local dz = npcPos.z - speakerPos.z
                    local distSq = dx*dx + dy*dy + dz*dz
                    if distSq < hearingRangeSq then
                        characters[#characters + 1] = { characterId = id, distanceMeters = math.sqrt(distSq) / 70 }
                    end
                end
            end
        end
    end

    table.sort(characters, function(a, b) return a.distanceMeters < b.distanceMeters end)
    respond('GetCharactersWhoHear', msg.id, { characters = characters })
end

-- Message dispatch
-------------------------------------------------------------------------------

local function processIncomingMessage(msg)
    print('[ZDORPG:DEBUG] Processing message: ' .. tostring(msg.type))

    if msg.type == 'GetPlayerInfo' then
        handleGetPlayerInfo(msg)
    elseif msg.type == 'GetNpcInfo' then
        handleGetNpcInfo(msg)
    elseif msg.type == 'SayMp3File' then
        handleSayMp3File(msg)
    elseif msg.type == 'SpeechRecognitionInProgress' then
        handleSpeechRecognitionInProgress(msg)
    elseif msg.type == 'SpeechRecognitionComplete' then
        handleSpeechRecognitionComplete(msg)
    elseif msg.type == 'PlayerStartSpeak' then
        handlePlayerStartSpeak(msg)
    elseif msg.type == 'PlayerStopSpeak' then
        handlePlayerStopSpeak(msg)
    elseif msg.type == 'GetCharactersWhoHear' then
        handleGetCharactersWhoHear(msg)
    else
        print('[ZDORPG:ERROR] Unknown message type: ' .. tostring(msg.type))
    end
end

-------------------------------------------------------------------------------
-- Cell change detection
-------------------------------------------------------------------------------

local function checkCellChange()
    if not playerObject then return end
    local ok, cell = pcall(function() return playerObject.cell end)
    if not ok or not cell then return end
    local cellName = cell.name or cell.id
    if cellName ~= lastCellName then
        lastCellName = cellName
        publish('CellChange', {
            playerId = playerObject.recordId,
            cellName = cellName,
        })
    end
end

-------------------------------------------------------------------------------
-- Engine handlers
-------------------------------------------------------------------------------

-- A record ID alone cannot distinguish multiple instances of a guard.
local function refreshActors()
    activeNpcs = {}
    local seen = {}
    for _, actor in ipairs(world.activeActors) do
        if types.NPC.objectIsInstance(actor) then
            local id = actor.recordId
            if seen[id] then activeNpcs[id] = nil else activeNpcs[id] = actor end
            seen[id] = true
        end
    end
end

local function onUpdate(dt)
    frameCounter = frameCounter + 1
    if frameCounter % POLL_INTERVAL_FRAMES ~= 0 then return end

    local messages, newLastId, sessionId, sessionChanged =
        ipc.readIncoming(vfs, lastSeenClientMsgId, currentSessionId)

    if sessionChanged then
        print('[ZDORPG] Session changed: ' .. tostring(currentSessionId) .. ' -> ' .. tostring(sessionId))
        currentSessionId = sessionId
        lastSeenClientMsgId = newLastId or 0
        modMsgCounter = 0
        clientConnected = true
        publish('StartSessionAck', { sessionId = sessionId })
        showConnectedIndicator()
        if playerObject then
            publish('PlayerAdded', { playerId = playerObject.recordId })
            playerObject:sendEvent('HarnessRefreshTarget', {})
        end
    end

    if messages and #messages > 0 then
        refreshActors()
        lastSeenClientMsgId = newLastId
        for _, msg in ipairs(messages) do
            local ok, err = pcall(processIncomingMessage, msg)
            if not ok then
                print('[ZDORPG] Error processing message: ' .. tostring(err))
            end
        end
        ipc.sendAck(lastSeenClientMsgId)
    end

    checkCellChange()
end

local function onPlayerAdded(player)
    playerObject = player
    print('[ZDORPG] Player added: ' .. tostring(player.recordId))
    publish('PlayerAdded', {
        playerId = player.recordId,
    })
    if clientConnected then
        showConnectedIndicator()
    end
end

local function onActorActive(actor)
    if types.NPC.objectIsInstance(actor) then
        activeNpcs[actor.recordId] = actor
    end
end

local function onObjectActive(object)
end

-------------------------------------------------------------------------------
-- Event handlers (from player script)
-------------------------------------------------------------------------------

local function onTargetChanged(data)
    publish('TargetChanged', {
        playerId = data.playerId,
        npcId = data.npcId,
    })
end

-------------------------------------------------------------------------------
-- Save / Load
-------------------------------------------------------------------------------

local function onSave()
    return {
        lastSeenClientMsgId = lastSeenClientMsgId,
        lastCellName = lastCellName,
        modMsgCounter = modMsgCounter,
        currentSessionId = currentSessionId,
    }
end

local function onLoad(data)
    if data then
        lastSeenClientMsgId = data.lastSeenClientMsgId or 0
        lastCellName = data.lastCellName
        modMsgCounter = data.modMsgCounter or 0
        currentSessionId = data.currentSessionId
    end
    refreshActors()
    -- Try to restore playerObject (onPlayerAdded may not fire after reloadlua)
    for _, actor in ipairs(world.activeActors) do
        if types.Player.objectIsInstance(actor) then
            playerObject = actor
            break
        end
    end
    publish('GameSaveLoad', {})
end

-------------------------------------------------------------------------------
-- Script interface
-------------------------------------------------------------------------------

print('[ZDORPG] Global script loaded')

return {
    engineHandlers = {
        onUpdate = onUpdate,
        onSave = onSave,
        onLoad = onLoad,
        onPlayerAdded = onPlayerAdded,
        onActorActive = onActorActive,
        onObjectActive = onObjectActive,
    },
    eventHandlers = {
        ZdorpgTargetChanged = onTargetChanged,
    },
}
