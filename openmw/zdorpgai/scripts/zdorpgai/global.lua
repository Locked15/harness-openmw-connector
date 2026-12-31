-- Project Harness, 2026-12-31: verify opt-in NPC movement against a fresh snapshot.
-- Project Harness, 2026-12-31: restrict dispatch and refresh actors before use.
-- Project Harness, 2026-12-31: session-scoped input, interruption and subtitles.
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
local harnessSession = nil
local checkpoint = nil
local snapshot, follower
local speaking, speechEnds, speechEnabled
local inputHeld = false

local function isHarness(id)
    return type(id) == 'string' and id:sub(1, 3) == 'h1-'
end

local function stopVoice()
    if speaking and core.getRealTime() < speechEnds then
        pcall(core.sound.stopSay, speaking)
    end
    speaking, speechEnds = nil, nil
end

local function interrupt()
    stopVoice()
    if playerObject and harnessSession then
        playerObject:sendEvent('HarnessInterrupt', {sessionId = harnessSession})
    end
end

local function refreshSession()
    playerObject:sendEvent('HarnessRefreshTarget', {sessionId = harnessSession})
end

-------------------------------------------------------------------------------
-- Outgoing helpers
-------------------------------------------------------------------------------

local function publish(msgType, data)
    modMsgCounter = ipc.sendMessage(msgType, data, nil, modMsgCounter)
end

local function respond(msgType, responseTo, data)
    modMsgCounter = ipc.sendMessage(msgType, data, responseTo, modMsgCounter)
end

local function onSpeechSetting(data)
    if not harnessSession or type(data) ~= 'table' or data.sessionId ~= harnessSession
        or not playerObject or data.player ~= playerObject or data.playerId ~= playerObject.recordId
        or type(data.enabled) ~= 'boolean' or data.enabled == speechEnabled then return end
    speechEnabled = data.enabled
    if not speechEnabled then stopVoice() end
    publish('HarnessSpeechSetting', {enabled = speechEnabled, sessionId = currentSessionId})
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
    if not npc or (harnessSession and data.instanceId ~= nil and data.instanceId ~= npc.id) then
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
        instanceId = harnessSession and npc.id or nil,
        name = info.name,
        race = info.race,
        sex = info.sex,
    })
end

local function handleSpeech(msg)
    local data = msg.data or {}
    local withAudio = msg.type == 'SayMp3File'
    if withAudio then
        local number = type(data.mp3Name) == 'string' and data.mp3Name:match('^voice_(%d%d%d)%.mp3$')
        if not number or tonumber(number) < 1 or tonumber(number) > 10 then return end
    end
    if type(data.text) ~= 'string' or #data.text > 2048 then return end
    if type(data.durationSec) ~= 'number' or not (data.durationSec > 0 and data.durationSec <= 60) then return end
    local npc = activeNpcs[data.npcId]
    if not npc or (harnessSession and (data.instanceId ~= npc.id or npc.enabled == false)) then return end
    if not playerObject or npc.cell ~= playerObject.cell or types.Actor.isDead(npc) then return end
    local a, b = npc.position, playerObject.position
    if (a.x-b.x)^2 + (a.y-b.y)^2 + (a.z-b.z)^2 >= (15*70)^2 then return end
    local okSay = false
    -- Older player scripts never publish this preference and retain audio.
    if withAudio and speechEnabled ~= false then
        okSay = pcall(core.sound.say, 'Sound/zdorpgai_mp3/' .. data.mp3Name, npc, '')
        if okSay and harnessSession then
            speaking, speechEnds = npc, core.getRealTime() + data.durationSec
        elseif not okSay then
            print('[ZDORPG] Voice playback request failed')
        end
    end
    if playerObject and data.text and data.text ~= '' then
        local npcName = data.npcId or '???'
        local okRec, record = pcall(types.NPC.record, npc)
        if okRec and record then
            npcName = record.name
        end
        playerObject:sendEvent('ZdorpgShowSpeech', {
            npcName = npcName,
            instanceId = harnessSession and npc.id or nil,
            text = data.text,
            animate = okSay,
            durationSec = data.durationSec,
            sessionId = harnessSession,
        })
        if harnessSession then
            -- Dispatch receipt only. OpenMW does not confirm audible output here.
            respond('HarnessReceipt', msg.id, {npcId = data.npcId, instanceId = npc.id, audio = okSay})
        end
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

local function actionResult(id, npcId, err, moving, displacement, evidence, instanceId)
    respond('HarnessActionResult', id, {
        npcId = npcId, instanceId = instanceId, sessionId = harnessSession, error = err,
        followsPlayer = moving or false, displacementMeters = displacement, stopEvidence = evidence,
    })
end

local function eligible(npc, cell)
    local player = playerObject
    if not player or not npc or npc == player or not cell or not npc:isValid()
        or not player:isValid() or player.cell ~= cell or npc.cell ~= cell
        or activeNpcs[npc.recordId] ~= npc or core.isWorldPaused() then return false end
    for _, actor in ipairs({npc, player}) do
        if not actor.enabled or types.Actor.isDead(actor)
            or types.Actor.getStance(actor) ~= types.Actor.STANCE.Nothing then return false end
    end
    local a, b = npc.position, player.position
    return (a.x-b.x)^2 + (a.y-b.y)^2 + (a.z-b.z)^2 < (15*70)^2
end

local function clearFollower(reason, displacement)
    local f = follower
    follower = nil
    if not f then return end
    if f.pending and reason then actionResult(f.pending, f.npcId, reason, false, displacement, nil, f.instanceId) end
    if f.npc:isValid() then
        f.npc:sendEvent('HarnessEndFollow', {sessionId = harnessSession, owner = f.owner})
    end
end

-- Query only the chosen actor. A shop, guard post or transport service
-- takes priority over an optional request to leave the current location.
local dutyClasses = {
    guard=true, ordinator=true, merchant=true, trader=true, smith=true,
    publican=true, caravaner=true, gondolier=true, shipmaster=true,
    apothecary=true, drillmaster=true, ['guild guide']=true, ['master-at-arms']=true,
}

local function onDuty(npc)
    local record = types.NPC.record(npc)
    local class = record.class:lower()
    if class == '' then error('missing NPC class') end
    if dutyClasses[class] or class:match(' guard$') or class:match(' service$') then return true end
    -- Barter is the engine's aggregate of all item service bits.
    local services = record.servicesOffered
    for _, key in ipairs({'Barter','Travel','Spells','Spellmaking','Enchanting','Training','Repair'}) do
        local offered = services[key]
        if type(offered) ~= 'boolean' then error('missing NPC service') end
        if offered then return true end
    end
    return false
end

local function integer(value)
    if type(value) ~= 'number' or not (value >= -32768 and value <= 32767) then
        error('invalid stat')
    end
    return (math.modf(value))
end

local function readFacts(npc, busy)
    local player = playerObject
    local motive = false
    if npc.recordId == 'fargoth' then
        local quest = types.Player.quests(player)['ms_fargothring']
        if not quest or type(quest.started) ~= 'boolean' or type(quest.stage) ~= 'number' then return nil end
        motive = quest.started and quest.stage == 100
    end
    return {
        disposition = integer(types.NPC.getDisposition(npc, player)),
        speech = integer(types.NPC.stats.skills.speechcraft(player).modified),
        personality = integer(types.Actor.stats.attributes.personality(player).modified),
        intelligence = integer(types.Actor.stats.attributes.intelligence(player).modified),
        reputation = integer(types.NPC.stats.reputation(player).current),
        resistance = integer(types.NPC.stats.skills.speechcraft(npc).modified),
        busy = busy, duty = onDuty(npc), hasMotive = motive,
        -- His personal history comes from the ring topic, not a claim by the player.
        repeatedTheft = npc.recordId == 'fargoth',
    }
end

-- Mirror the Rust willingness floor. No score, skill, quest or authority
-- supplied by the requester can replace the current engine facts.
local function willing(f, reason)
    if f.busy or f.duty then return false end
    local function cap(x) return math.max(0, math.min(100, x)) end
    local score = integer((3*cap(f.speech) + cap(f.personality) + cap(f.intelligence))/5)
        + integer((cap(f.disposition)-50)/2) - integer((cap(f.resistance)-50)/2)
        + integer(math.max(-50, math.min(50, f.reputation))/5)
    return (reason == 'known_theft' and f.repeatedTheft and f.disposition >= 40 and score >= 25)
        or (reason == 'inspect' and f.disposition >= 60 and score >= 40)
        or (reason == 'favor' and f.hasMotive and f.disposition >= 40 and score >= 35)
        or (reason == 'brief_help' and f.disposition >= 80 and score >= 45)
end

local function onAvailability(data)
    local view = snapshot
    if not view or not view.waiting or data.sessionId ~= harnessSession
        or data.snapshotId ~= view.id or data.npc ~= view.actors[view.followId] then return end
    if core.getRealTime() < view.untilTime and type(data.busy) == 'boolean' then
        local ok, facts = pcall(readFacts, data.npc, data.busy)
        if ok and facts then
            view.facts = facts
            view.entry.followFacts = facts
        end
    end
    respond('HarnessSnapshot', view.id, {characters = view.waiting})
    view.waiting, view.entry = nil, nil
end

local function handleAction(msg)
    local data = type(msg.data) == 'table' and msg.data or {}
    local id = type(data.npcId) == 'string' and data.npcId or ''
    local function reject(reason)
        local actor = activeNpcs[id]
        actionResult(msg.id, id, reason, false, nil, nil, actor and actor.id)
    end
    if data.sessionId ~= harnessSession then return reject('wrong_session') end
    local view = snapshot
    local now = core.getRealTime()
    if not view or view.id ~= data.snapshotId or now >= view.untilTime then
        return reject('stale_snapshot')
    end
    snapshot = nil
    local npc = view.actors[id]
    if not eligible(npc, view.cell) or (data.instanceId ~= nil and data.instanceId ~= npc.id) then
        return reject('unavailable')
    end
    if not npc:hasScript('scripts/zdorpgai/follow.lua') then return reject('disabled') end
    local stop = msg.type == 'HarnessStop'
    if stop then
        if not follower or follower.npc ~= npc then return reject('not_owned') end
        if follower.pending then return reject('busy') end
    else
        if follower then return reject('busy') end
        local agreement = data.agreement
        if view.followId ~= id or not view.facts or type(agreement) ~= 'table'
            or agreement.sessionId ~= harnessSession or agreement.snapshotId ~= view.id
            or agreement.npcId ~= id or (agreement.reason ~= 'favor' and agreement.reason ~= 'brief_help'
                and agreement.reason ~= 'known_theft' and agreement.reason ~= 'inspect') then
            return reject('no_agreement')
        end
        local ok, facts = pcall(readFacts, npc, view.facts.busy)
        if not ok or not facts then return reject('facts_changed') end
        for key, value in pairs(view.facts) do
            if facts[key] ~= value then return reject('facts_changed') end
        end
        if not willing(facts, agreement.reason) then return reject('unwilling') end
        follower = {npc = npc, npcId = id, instanceId = npc.id, owner = msg.id, cell = view.cell}
    end
    follower.pending, follower.stop, follower.deadline = msg.id, stop, now + 4
    npc:sendEvent('HarnessMove', {
        sessionId = harnessSession, id = msg.id, owner = follower.owner,
        stop = stop, player = playerObject, validUntil = view.untilTime, deadline = follower.deadline,
        snapshotId = view.id, reason = not stop and data.agreement.reason or nil,
    })
end

local function onMovement(data)
    local f = follower
    if not f or data.sessionId ~= harnessSession or data.npc ~= f.npc
        or data.owner ~= f.owner then return end
    if data.ended and not f.pending then follower = nil return end
    if not f.pending or data.id ~= f.pending then return end
    refreshActors()
    if core.getRealTime() >= f.deadline then return clearFollower('timeout') end
    if not eligible(f.npc, f.cell) then return clearFollower('unavailable') end
    local meters = data.displacementMeters
    if data.error then return clearFollower(data.error, meters) end
    if type(meters) ~= 'number' or not (meters >= 0 and meters < 30) then
        return clearFollower('unconfirmed')
    end
    if f.stop then
        local proof = data.stopEvidence
        if data.followsPlayer ~= false or type(proof) ~= 'table' or proof.previousPackage ~= 'Follow'
            or proof.resumePackage ~= f.resumePackage or proof.activePackage ~= f.resumePackage
            or proof.followAbsent ~= true or type(proof.observedSeconds) ~= 'number'
            or not (proof.observedSeconds >= 0.4 and proof.observedSeconds < 4)
            or (f.resumePackage == 'Idle' and meters > 0.02) then
            return clearFollower('unconfirmed', meters)
        end
    else
        if data.followsPlayer ~= true or meters <= 0.1
            or (data.resumePackage ~= 'Idle' and data.resumePackage ~= 'Wander') then
            return clearFollower('unconfirmed', meters)
        end
        f.resumePackage = data.resumePackage
    end
    actionResult(f.pending, f.npcId, nil, data.followsPlayer, meters, data.stopEvidence, f.instanceId)
    f.pending, f.deadline = nil, core.getRealTime() + 30
    if f.stop then follower = nil end
end

local function handleGetCharactersWhoHear(msg)
    snapshot = nil
    local data = msg.data or {}
    local characterId = data.characterId
    if not characterId then
        respond(msg.type, msg.id, { characters = {} })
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
        respond(msg.type, msg.id, { characters = {} })
        return
    end

    local okPos, speakerPos = pcall(function() return speaker.position end)
    if not okPos or not speakerPos then
        respond(msg.type, msg.id, { characters = {} })
        return
    end

    local maxDistMeters = data.maxDistanceMeters or (2000 / 70)
    local maxDistUnits = maxDistMeters * 70
    local hearingRangeSq = maxDistUnits * maxDistUnits
    if harnessSession and speaker == playerObject then
        snapshot = {id = msg.id, cell = speaker.cell, untilTime = core.getRealTime() + 2, actors = {}}
    end
    local characters = {}
    for id, npc in pairs(activeNpcs) do
        if id ~= characterId and npc.cell == speaker.cell and (not harnessSession or npc.enabled ~= false) then
            local okDead, isDead = pcall(types.Actor.isDead, npc)
            if okDead and not isDead then
                local okNpc, npcPos = pcall(function() return npc.position end)
                if okNpc and npcPos then
                    local dx = npcPos.x - speakerPos.x
                    local dy = npcPos.y - speakerPos.y
                    local dz = npcPos.z - speakerPos.z
                    local distSq = dx*dx + dy*dy + dz*dz
                    if distSq < hearingRangeSq then
                        local entry = {characterId = id, distanceMeters = math.sqrt(distSq) / 70}
                        if harnessSession then
                            entry.instanceId = npc.id
                            local ok, record = pcall(types.NPC.record, npc)
                            if ok and record then entry.name = record.name end
                        end
                        if snapshot then snapshot.actors[id] = npc end
                        characters[#characters + 1] = entry
                    end
                end
            end
        end
    end

    table.sort(characters, function(a, b) return a.distanceMeters < b.distanceMeters end)
    if msg.type == 'HarnessSnapshot' and snapshot and type(data.followNpcId) == 'string' then
        local npc = snapshot.actors[data.followNpcId]
        if npc and (data.instanceId == nil or data.instanceId == npc.id)
            and npc:hasScript('scripts/zdorpgai/follow.lua') then
            for _, entry in ipairs(characters) do
                if entry.characterId == data.followNpcId and entry.distanceMeters < 15 then
                    -- Only the actor-local script can inspect its live package stack.
                    snapshot.followId, snapshot.entry, snapshot.waiting = entry.characterId, entry, characters
                    npc:sendEvent('HarnessConsult', {
                        sessionId = harnessSession, snapshotId = msg.id,
                        player = playerObject, validUntil = snapshot.untilTime,
                    })
                    return
                end
            end
        end
    end
    respond(msg.type, msg.id, { characters = characters })
end

-- Message dispatch
-------------------------------------------------------------------------------

local function processIncomingMessage(msg)
    print('[ZDORPG:DEBUG] Processing message: ' .. tostring(msg.type))

    if msg.type == 'GetPlayerInfo' then
        handleGetPlayerInfo(msg)
    elseif msg.type == 'GetNpcInfo' then
        handleGetNpcInfo(msg)
    elseif msg.type == 'SayMp3File' or (harnessSession and msg.type == 'HarnessSubtitle') then
        handleSpeech(msg)
    elseif harnessSession and (msg.type == 'HarnessFollow' or msg.type == 'HarnessStop') then
        handleAction(msg)
    elseif harnessSession and msg.type == 'HarnessBarter' then
        local data=msg.data or {}
        local npc = activeNpcs[data.npcId]
        for _, other in ipairs(world.activeActors) do
            if other ~= npc and other.recordId == data.npcId then return end
        end
        if data.sessionId==harnessSession and playerObject and npc and npc:isValid() and data.instanceId == npc.id
            and npc.enabled and playerObject.cell==npc.cell and not types.Actor.isDead(npc)
            and not types.Actor.isDead(playerObject) and not core.isWorldPaused()
            and (npc.position-playerObject.position):length()<220
            and types.NPC.record(npc).servicesOffered.Barter then
            playerObject:sendEvent('HarnessBarter',{sessionId=harnessSession, target=npc,
                instanceId=npc.id, ticket=data.ticket})
        end
    elseif harnessSession and msg.type == 'HarnessStatus' then
        local text = msg.data and msg.data.text
        if playerObject and type(text) == 'string' and #text <= 256 then
            playerObject:sendEvent('HarnessStatus', {sessionId = harnessSession, text = text})
        end
    elseif harnessSession and msg.type == 'HarnessInterrupt' then
        interrupt()
    elseif msg.type == 'SpeechRecognitionInProgress' then
        handleSpeechRecognitionInProgress(msg)
    elseif msg.type == 'SpeechRecognitionComplete' then
        handleSpeechRecognitionComplete(msg)
    elseif msg.type == 'PlayerStartSpeak' then
        handlePlayerStartSpeak(msg)
    elseif msg.type == 'PlayerStopSpeak' then
        handlePlayerStopSpeak(msg)
    elseif msg.type == 'GetCharactersWhoHear' or (harnessSession and msg.type == 'HarnessSnapshot') then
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

local function onUpdate(dt)
    frameCounter = frameCounter + 1
    if frameCounter % POLL_INTERVAL_FRAMES ~= 0 then return end

    local messages, newLastId, sessionId, sessionChanged =
        ipc.readIncoming(vfs, lastSeenClientMsgId, currentSessionId)

    if sessionChanged then
        snapshot = nil
        clearFollower()
        if harnessSession then interrupt() end
        harnessSession = isHarness(sessionId) and sessionId or nil
        speechEnabled = nil
        inputHeld = false
        print('[ZDORPG] Session changed: ' .. tostring(currentSessionId) .. ' -> ' .. tostring(sessionId))
        currentSessionId = sessionId
        lastSeenClientMsgId = newLastId or 0
        modMsgCounter = 0
        clientConnected = true
        publish('StartSessionAck', { sessionId = sessionId, checkpoint = harnessSession and checkpoint or nil })
        showConnectedIndicator()
        if playerObject then
            publish('PlayerAdded', { playerId = playerObject.recordId })
            refreshSession()
        end
    end

    if snapshot and snapshot.waiting and core.getRealTime() >= snapshot.untilTime then
        respond('HarnessSnapshot', snapshot.id, {characters = snapshot.waiting})
        snapshot = nil
    end
    if follower then
        refreshActors()
        if not eligible(follower.npc, follower.cell) then
            clearFollower('unavailable')
        elseif core.getRealTime() >= follower.deadline then
            clearFollower('timeout')
        end
    end

    -- An h1 client must wait for StartSessionAck. Commands already in the
    -- file at handshake may belong to a client that exited before startup.
    if messages and #messages > 0 and clientConnected and not (sessionChanged and harnessSession) then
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
        refreshSession()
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
    if data.sessionId ~= harnessSession then return end
    publish('TargetChanged', {
        playerId = data.playerId,
        npcId = data.npcId,
    })
end

local function onInput(data)
    if not harnessSession or data.sessionId ~= harnessSession or not playerObject
        or data.playerId ~= playerObject.recordId then return end
    if data.kind == 'HarnessPress' and not inputHeld then
        if core.isWorldPaused() or types.Actor.isDead(playerObject) then return end
        refreshActors()
        local target = activeNpcs[data.npcId]
        if data.npcId and not target then return end
        if data.instanceId ~= nil and (not target or data.instanceId ~= target.id) then return end
        inputHeld = true
        publish('HarnessPress', {npcId = data.npcId, playerId = data.playerId, instanceId = target and target.id})
    elseif inputHeld and data.kind == 'HarnessHeld' then
        publish('HarnessHeld', {playerId = data.playerId})
    elseif inputHeld and (data.kind == 'HarnessRelease' or data.kind == 'HarnessCancel') then
        inputHeld = false
        publish(data.kind, {playerId = data.playerId})
    end
end

-------------------------------------------------------------------------------
-- Save / Load
-------------------------------------------------------------------------------

local function onSave()
    -- Supply only an opaque position. The local client owns all dialogue.
    if harnessSession then
        checkpoint = harnessSession .. '-' .. tostring(modMsgCounter + 1)
        publish('HarnessSave', {checkpoint = checkpoint})
    end
    return {
        checkpoint = checkpoint,
        lastSeenClientMsgId = lastSeenClientMsgId,
        lastCellName = lastCellName,
        modMsgCounter = modMsgCounter,
        currentSessionId = currentSessionId,
    }
end

local function onLoad(data)
    snapshot, follower = nil, nil
    checkpoint = data and data.checkpoint or nil
    harnessSession, inputHeld = nil, false
    speechEnabled = nil
    speaking, speechEnds = nil, nil
    playerObject = nil
    if data then
        lastSeenClientMsgId = data.lastSeenClientMsgId or 0
        lastCellName = data.lastCellName
        modMsgCounter = data.modMsgCounter or 0
        currentSessionId = data.currentSessionId
    end
    -- Saved counters can lag the file by many turns. Retire the session
    -- visible at load and wait for a fresh handshake after GameSaveLoad.
    local ok, _, _, fileSession = pcall(ipc.readIncoming, vfs, 0, nil)
    if ok and isHarness(fileSession) then currentSessionId = fileSession end
    clientConnected = currentSessionId ~= nil and not isHarness(currentSessionId)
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
        onNewGame = function()
            checkpoint = nil
            publish('HarnessNewGame', {})
        end,
        onSave = onSave,
        onLoad = onLoad,
        onPlayerAdded = onPlayerAdded,
        onActorActive = onActorActive,
        onObjectActive = onObjectActive,
    },
    eventHandlers = {
        ZdorpgTargetChanged = onTargetChanged,
        HarnessFreeLine = function(data)
            if harnessSession and data.sessionId==harnessSession and playerObject
                and data.player==playerObject and type(data.hex)=='string'
                and #data.hex<=2048 and data.hex:match('^%x+$') and not inputHeld then
                refreshActors()
                local npc = activeNpcs[data.npcId]
                if data.npcId and (not npc or npc.cell ~= playerObject.cell or types.Actor.isDead(npc)) then return end
                if data.instanceId ~= (npc and npc.id) then return end
                publish('HarnessFreeLine',{sessionId=harnessSession,hex=data.hex,npcId=data.npcId,
                    instanceId=npc and npc.id})
            end
        end,
        HarnessInput = onInput,
        HarnessSpeechSetting = onSpeechSetting,
        HarnessMovement = onMovement,
        HarnessAvailability = onAvailability,
    },
}
