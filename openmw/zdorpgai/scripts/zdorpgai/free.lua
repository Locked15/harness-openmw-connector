-- Project Harness. Player-side editor only. The caller validates and executes requests.
local camera = require('openmw.camera')
local core = require('openmw.core')
local input = require('openmw.input')
local I = require('openmw.interfaces')
local nearby = require('openmw.nearby')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.ui')
local util = require('openmw.util')
local take = require('scripts.zdorpgai.freeitem')

local L = core.l10n('harnessfree')
local v2 = util.vector2
local gold = util.color.rgb(0.95, 0.79, 0.52)
local white = util.color.rgb(1, 0.96, 0.85)
local editor = {}
local deliver, current

-- Only sample the crosshair on a deliberate open. Never search the cell for
-- a replacement. A render ray also covers NPCs beyond activation range.
local function aim()
    local focus = camera.getFocusRay and camera.getFocusRay()
    local from = camera.getPosition()
    local direction = camera.viewportToWorldVector(v2(0.5, 0.5))
    local ray = nearby.castRenderingRay(from, from + direction * 2000, {ignore=self.object})
    local hit = ray and ray.hitObject
    if not hit or hit == self.object or not hit:isValid() then return end
    if focus and focus.hitObject and focus.hitObject ~= hit then return end
    if types.NPC.objectIsInstance(hit) and not types.Actor.isDead(hit) then return hit end
    if types.Item.objectIsInstance(hit) then return nil, hit end
end

function editor.isOpen()
    return current ~= nil
end

function editor.close()
    take.cancel()
    local state = current
    if not state then return end
    current = nil
    if state.panel then state.panel:destroy() end
    -- Do not reset unrelated menus or change any player's control switches.
    I.UI.removeMode('Interface')
end

function editor.init(callback)
    assert(type(callback) == 'function')
    editor.close()
    deliver = callback
end

local function valid(state)
    local target = state.npc or state.item
    return self:isActive() and self.cell == state.cell and not types.Actor.isDead(self.object)
        and (not target or (target:isValid() and target.enabled and target.cell == state.cell
            and (not state.npc or not types.Actor.isDead(target))))
end

local function send(state)
    if current ~= state or I.UI.getMode() ~= 'Interface' then return end
    editor.close()
    if not valid(state) then return ui.showMessage(L('lost')) end
    if state.pickup then return take.confirm(state.pickup) end
    deliver(state.text, state.npc, state.item, state.confirming)
end

local function label(y, width, text, color, height)
    return {
        type = ui.TYPE.Text,
        props = {
            position = v2(14, y), size = v2(width, height or 24), text = text,
            textSize = 17, textColor = color, autoSize = false, multiline = true, wordWrap = true,
        },
    }
end

local function draw(state)
    local async = require('openmw.async')
    if state.panel then state.panel:destroy() end
    local width = math.min(730, ui.screenSize().x - 60)
    local height = state.confirming and math.min(270, ui.screenSize().y - 145) or 34
    local field
    if state.confirming then
        field = label(44, width, state.text, white, height)
    else
        field = {
            type = ui.TYPE.TextEdit,
            props = {
                position = v2(14, 44), size = v2(width, height), textSize = 19,
                textColor = white, multiline = false, harnessFocus = true,
            },
            events = {
                textChanged = async:callback(function(text)
                    if current == state and not state.confirming then state.text = text end
                end),
                keyPress = async:callback(function(key)
                    if current == state and not state.confirming then
                        if key.code == input.KEY.Escape then editor.close()
                        elseif key.code == input.KEY.Enter or key.code == input.KEY.NP_Enter then
                            state.submit = true
                        end
                    end
                end),
            },
        }
    end
    state.panel = ui.create {
        layer = 'Windows',
        template = I.MWUI.templates.boxSolid,
        props = {relativePosition = v2(0.5, 0.87), anchor = v2(0.5, 1)},
        content = ui.content {{
            type = ui.TYPE.Widget,
            props = {size = v2(width + 28, height + 91)},
            content = ui.content {
                label(11, width, L('hint'), gold),
                field,
                label(height + 53, width, state.pickup and state.pickup.question
                    or L(state.confirming and 'confirm' or 'keys'), gold, 34),
            },
        }},
    }
end

local function submit(state)
    local text = state.text:match('^%s*(.-)%s*$')
    if text == '' then return end
    local body = text:match('^%[([^%[%]]+)%]$')
    if #text > 1024 or select(2, text:gsub('[^\128-\191]', '')) > 384
        or text:find('[%c#]') or text:find('%[%s*%]') or (not body and text:find('[%[%]]')) then
        return ui.showMessage(L('invalid'))
    end
    state.text = text
    if not body then return send(state) end
    if not state.npc then
        local ok, pickup, reason = pcall(take.preview, body, state.item)
        if not ok or reason then return ui.showMessage(L(reason or 'unsafe')) end
        state.pickup = pickup
    end
    -- Freeze the exact submitted text. Require a release before a fresh Y.
    state.confirming = true
    draw(state)
end

function editor.onKeyPress(key)
    if current then
        if key.code == input.KEY.Escape then editor.close()
        elseif current.confirming then
            if key.code == input.KEY.Y and current.armed then send(current) end
        elseif key.code == input.KEY.Enter or key.code == input.KEY.NP_Enter then
            current.submit = true
        end
        return
    end
    if key.code ~= input.KEY.H or not deliver or take.busy() or key.withAlt or key.withSuper or key.withCtrl
        or key.withShift or I.UI.getMode() or core.isWorldPaused() or not self:isActive()
        or not self.cell or types.Actor.isDead(self.object) then return end
    local ok, npc, item = pcall(aim)
    if not ok then return ui.showMessage(L('lost')) end
    local state = {npc=npc, item=item, cell=self.cell, text='', confirming=false}
    -- A temporary empty Interface captures controls and enables the text cursor.
    I.UI.addMode('Interface', {windows={}})
    current = state
    local created, err = pcall(draw, state)
    if not created then
        editor.close()
        error(err)
    end
end

function editor.onFrame()
    take.onFrame()
    local state = current
    if not state then return end
    if I.UI.getMode() ~= 'Interface' or not valid(state) or input.isKeyPressed(input.KEY.Escape) then
        return editor.close()
    end
    if state.confirming then
        if not input.isKeyPressed(input.KEY.Y) then state.armed = true
        elseif state.armed then send(state) end
    elseif state.submit then
        state.submit = false
        submit(state)
    end
end

return editor
