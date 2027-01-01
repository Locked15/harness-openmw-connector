-- Project Harness, 2026-12-31: refresh aim on handshake and use global audio only.
-- Project Harness, 2026-12-31: gate push-to-talk and HUD by session.
-- ZDORPG Player Script
-- Handles raycasting for NPC target detection, voice playback, HUD speech

local camera = require('openmw.camera')
local core = require('openmw.core')
local input = require('openmw.input')
local interfaces = require('openmw.interfaces')
local nearby = require('openmw.nearby')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.ui')
local util = require('openmw.util')
local async = require('openmw.async')
local voice = require('openmw.storage').playerSection('SettingsHarnessVoice')

local L = core.l10n('zdorpgai')

-- State
local TARGET_CHECK_FRAMES = 10
local frameCounter = 0
local lastTargetId = nil
local speechHideTime = nil
local listeningHideTime = nil
local session = nil
local armed = false
local lastPulse, heldCell

-- Typewriter animation state
local DEFAULT_CHARS_PER_SEC = 18
local speechAnimPrefix = nil
local speechAnimText = nil
local speechAnimCharOffsets = nil  -- byte offset of end of each UTF-8 char
local speechAnimStart = nil
local speechAnimRevealed = 0
local speechAnimCharsPerSec = DEFAULT_CHARS_PER_SEC
local speechAnimHoldDuration = nil  -- how long text stays after fully revealed

--- Build table of byte offsets marking the end of each UTF-8 character.
local function utf8CharOffsets(s)
    local offsets = {}
    local i = 1
    while i <= #s do
        local b = string.byte(s, i)
        local charLen
        if b < 0x80 then charLen = 1
        elseif b < 0xE0 then charLen = 2
        elseif b < 0xF0 then charLen = 3
        else charLen = 4 end
        i = i + charLen
        offsets[#offsets + 1] = i - 1
    end
    return offsets
end

-------------------------------------------------------------------------------
-- Target detection (raycast)
-------------------------------------------------------------------------------

local function checkTarget()
    local ok, pos = pcall(camera.getPosition)
    if not ok or not pos then return end

    local okDir, viewTransform = pcall(camera.getViewTransform)
    if not okDir or not viewTransform then return end

    local invView = viewTransform:inverse()
    local forward = invView:apply(util.vector3(0, 0, -1))
    local dir = (forward - pos):normalize()
    local to = pos + dir * 2000

    local okRay, result = pcall(nearby.castRenderingRay, pos, to)
    if not okRay then return end

    local targetId = nil
    if result and result.hitObject and result.hitObject ~= self.object then
        local okCheck, isNpc = pcall(types.NPC.objectIsInstance, result.hitObject)
        if okCheck and isNpc then
            targetId = result.hitObject.recordId
        end
    end

    if targetId ~= lastTargetId then
        lastTargetId = targetId
        print('[ZDORPG_DEBUG] Target changed: ' .. tostring(targetId))
        core.sendGlobalEvent('ZdorpgTargetChanged', {
            playerId = self.object.recordId,
            npcId = targetId,
            sessionId = session,
        })
    end
    return targetId, targetId and result.hitObject.id
end

-------------------------------------------------------------------------------
-- UI elements — destroyed and recreated on every text change for robustness
-------------------------------------------------------------------------------

local speechElement = nil
local listeningElement = nil

local SPEECH_PADDING = 80

local function destroyElements()
    if speechElement then
        speechElement:destroy()
        speechElement = nil
    end
    if listeningElement then
        listeningElement:destroy()
        listeningElement = nil
    end
end

local function setSpeechText(text)
    if speechElement then
        speechElement:destroy()
    end
    local screenWidth = ui.screenSize().x
    local maxWidth = screenWidth - SPEECH_PADDING * 2
    speechElement = ui.create {
        layer = 'HUD',
        type = ui.TYPE.Text,
        props = {
            relativePosition = util.vector2(0.5, 1),
            anchor = util.vector2(0.5, 1),
            position = util.vector2(0, -80),
            -- size = util.vector2(maxWidth, 300),
            size = util.vector2(800, 300),
            autoSize = false,
            text = text,
            textSize = 16,
            textColor = util.color.rgb(0.871, 0.867, 0.667),
            wordWrap = true,
            textAlignH = ui.ALIGNMENT.Center,
            textAlignV = ui.ALIGNMENT.End,
        },
    }
end

local function setListeningText(text)
    if listeningElement then
        listeningElement:destroy()
    end
    local screenWidth = ui.screenSize().x
    listeningElement = ui.create {
        layer = 'HUD',
        type = ui.TYPE.Text,
        props = {
            relativePosition = util.vector2(1, 1),
            anchor = util.vector2(1, 1),
            position = util.vector2(-20, -200),
            -- size = util.vector2(screenWidth * 0.3, 300),
            size = util.vector2(800, 300),
            autoSize = false,
            text = text,
            textSize = 16,
            textColor = util.color.rgb(0.871, 0.867, 0.667),
            wordWrap = true,
            textAlignH = ui.ALIGNMENT.End,
            textAlignV = ui.ALIGNMENT.End,
        },
    }
end

-------------------------------------------------------------------------------
-- Speech bubble
-------------------------------------------------------------------------------

local function stopSpeechAnim()
    speechAnimPrefix = nil
    speechAnimText = nil
    speechAnimCharOffsets = nil
    speechAnimStart = nil
    speechAnimRevealed = 0
    speechAnimCharsPerSec = DEFAULT_CHARS_PER_SEC
    speechAnimHoldDuration = nil
end

local function showSpeech(npcName, text, animate, duration)
    stopSpeechAnim()
    speechHideTime = nil

    local prefix = npcName .. ': '

    if not duration then
        duration = math.max(2, #(prefix .. text) / 30)
    end

    if animate then
        speechAnimPrefix = prefix
        speechAnimText = text
        speechAnimCharOffsets = utf8CharOffsets(text)
        speechAnimStart = core.getRealTime()
        speechAnimRevealed = 0

        local numChars = #speechAnimCharOffsets
        if numChars > 0 and duration > 0 then
            -- Reveal all characters over the full audio duration, then hold 3s extra
            speechAnimCharsPerSec = numChars / duration
            speechAnimHoldDuration = 3
        else
            speechAnimCharsPerSec = DEFAULT_CHARS_PER_SEC
            speechAnimHoldDuration = 3
        end

        setSpeechText(prefix)
    else
        setSpeechText(prefix .. text)
        speechHideTime = core.getRealTime() + duration
    end
end

local function hideSpeech()
    stopSpeechAnim()
    speechHideTime = nil
    setSpeechText('')
end

-------------------------------------------------------------------------------
-- Listening indicator
-------------------------------------------------------------------------------

local function showListening(text)
    setListeningText(text or L('listening'))
    listeningHideTime = core.getRealTime() + 4
end

local function hideListening()
    listeningHideTime = nil
    setListeningText('')
end

local function clearHud()
    destroyElements()
    stopSpeechAnim()
    speechHideTime = nil
    listeningHideTime = nil
end

local function sendInput(kind, target, instanceId)
    core.sendGlobalEvent('HarnessInput', {
        sessionId = session,
        kind = kind,
        playerId = self.object.recordId,
        npcId = target,
        instanceId = instanceId,
    })
end

local function cancelInput()
    if lastPulse then
        sendInput('HarnessCancel')
        hideListening()
    end
    lastPulse, heldCell, armed = nil, nil, false
end

local function updateInput()
    if not session then return end
    local now = core.getRealTime()
    -- OpenMW has no window focus getter. A stalled frame stream must not
    -- turn into a delayed release after the native capture timeout.
    if core.isWorldPaused() or not self:isActive() or not interfaces.UI
        or interfaces.UI.getMode() or types.Actor.isDead(self.object)
        or input.isAltPressed() or input.isSuperPressed() or input.isCtrlPressed()
        or (lastPulse and (heldCell ~= self.object.cell or now - lastPulse >= 1.2)) then
        cancelInput()
        return
    end
    if not input.isKeyPressed(input.KEY.V) then
        if lastPulse then sendInput('HarnessRelease') end
        lastPulse, heldCell, armed = nil, nil, true
    elseif armed then
        armed = false
        local ok, target, instanceId = pcall(checkTarget)
        if not ok then return end
        lastPulse, heldCell = now, self.object.cell
        sendInput('HarnessPress', target, instanceId)
    elseif lastPulse and now - lastPulse >= 0.25 then
        lastPulse = now
        sendInput('HarnessHeld')
    end
end

-------------------------------------------------------------------------------
-- Engine handlers
-------------------------------------------------------------------------------

local free = require('scripts.zdorpgai.free')
free.init(function(text, npc, item, confirmed)
    if not session then return end
    -- Log transport is reversible, as for the original Zdo IPC.
    local encoded = text:gsub('.',function(c) return string.format('%02x',c:byte()) end)
    core.sendGlobalEvent('HarnessFreeLine', {
        hex=encoded, player=self.object, sessionId=session, npcId=npc and npc.recordId,
        instanceId=npc and npc.id,
    })
end)

local function openBarter(data)
    local target = data.target
    if not session or data.sessionId~=session or interfaces.UI.getMode() or core.isWorldPaused()
        or not self:isActive() or self.controls.sneak or types.Actor.isDead(self.object)
        or types.Actor.getStance(self.object)~=types.Actor.STANCE.Nothing
        or not target or not target:isValid() or not target.enabled or target.cell~=self.cell
        or not types.NPC.objectIsInstance(target) or types.Actor.isDead(target)
        or not types.NPC.record(target).servicesOffered.Barter then return end
    local hit=camera.getFocusRay()
    if not hit or hit.hitObject~=target then return end
    if type(data.ticket)~='string' or not data.ticket:match('^%d+$') or #data.ticket>40
        or not target.harnessBarterTicket then return end
    target:harnessBarterTicket(data.ticket)
    target:activateBy(self)
end

local function onFrame(dt)
    free.onFrame()
    updateInput()
    -- Typewriter animation (UTF-8 aware)
    if speechAnimText then
        local numChars = #speechAnimCharOffsets
        local elapsed = core.getRealTime() - speechAnimStart
        local target = math.min(math.floor(elapsed * speechAnimCharsPerSec) + 1, numChars)
        if target ~= speechAnimRevealed then
            speechAnimRevealed = target
            local byteEnd = speechAnimCharOffsets[target]
            setSpeechText(speechAnimPrefix .. string.sub(speechAnimText, 1, byteEnd))
        end
        if target >= numChars then
            speechHideTime = core.getRealTime() + speechAnimHoldDuration
            stopSpeechAnim()
        end
    end

    if speechHideTime and core.getRealTime() >= speechHideTime then
        hideSpeech()
    end

    if listeningHideTime and core.getRealTime() >= listeningHideTime then
        hideListening()
    end

    frameCounter = frameCounter + 1
    if frameCounter % TARGET_CHECK_FRAMES ~= 0 then return end
    pcall(checkTarget)
end

-------------------------------------------------------------------------------
-- Event handlers (from global script)
-------------------------------------------------------------------------------

local function onShowSpeech(data)
    if data.sessionId ~= session then return end
    local duration = data.durationSec or (data.persistent and 9999 or nil)
    -- An already queued animation may arrive after the checkbox was cleared.
    local animate = data.animate and (not session or voice:get('speechEnabled') ~= false)
    showSpeech(data.npcName or '???', data.text or '', animate, duration)
end

local function onHideSpeech(data)
    hideSpeech()
end

local function onShowListening(data)
    showListening(data.text)
end

local function syncSpeechSetting()
    if not session then return end
    local enabled = voice:get('speechEnabled')
    if enabled == nil then enabled = true end
    if type(enabled) ~= 'boolean' then return end
    if not enabled and speechAnimText then
        -- Finish the current subtitle without dismissing it or cancelling input.
        local text = speechAnimPrefix .. speechAnimText
        stopSpeechAnim()
        setSpeechText(text)
        speechHideTime = core.getRealTime() + 3
    end
    core.sendGlobalEvent('HarnessSpeechSetting', {
        sessionId = session, playerId = self.object.recordId, player = self.object, enabled = enabled,
    })
end

voice:subscribe(async:callback(function(_, key)
    if not key or key == 'speechEnabled' then syncSpeechSetting() end
end))

local function refreshSession(data)
    free.close()
    session = data.sessionId
    lastPulse, heldCell, armed = nil, nil, false
    lastTargetId = nil
    clearHud()
    syncSpeechSetting()
end

local function onStatus(data)
    if not session or data.sessionId ~= session then return end
    if data.text == '' then
        hideListening()
    else
        setListeningText(data.text)
        -- Avoid a permanent indicator if the native process disappears.
        listeningHideTime = core.getRealTime() + 35
    end
end

local function onHideListening(data)
    hideListening()
end

local function onNotify(data)
    ui.showMessage(data.text or '')
end

-------------------------------------------------------------------------------
-- Save / Load
-------------------------------------------------------------------------------

local function onSave()
    clearHud()
    return {
        lastTargetId = lastTargetId,
    }
end

local function onLoad(data)
    refreshSession({})
    if data then
        lastTargetId = data.lastTargetId
    end
end

-------------------------------------------------------------------------------
-- Script interface
-------------------------------------------------------------------------------

print('[ZDORPG] Player script loaded')

return {
    engineHandlers = {
        onKeyPress = function(key)
            if session and not lastPulse then free.onKeyPress(key) end
        end,
        onFrame = onFrame,
        onSave = onSave,
        onLoad = onLoad,
    },
    eventHandlers = {
        HarnessBarter = openBarter,
        HarnessRefreshTarget = refreshSession,
        HarnessStatus = onStatus,
        HarnessInterrupt = function(data)
            if session and data.sessionId == session then clearHud() end
        end,
        ZdorpgShowSpeech = onShowSpeech,
        ZdorpgHideSpeech = onHideSpeech,
        ZdorpgShowListening = onShowListening,
        ZdorpgHideListening = onHideListening,
        ZdorpgNotify = onNotify,
    },
}
