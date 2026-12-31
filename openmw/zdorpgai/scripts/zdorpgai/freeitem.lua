-- Project Harness. One explicit, single-item activation, then observe the engine.
local core = require('openmw.core')
local camera = require('openmw.camera')
local nearby = require('openmw.nearby')
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.ui')
local I = require('openmw.interfaces')
local L = core.l10n('harnessfree')
local take = {}
local pending

-- A small set of regular base records only. Never activate arbitrary quest
-- objects, keys, containers, enchanted gear, scripted objects or stacks.
local items = {
    ['iron war axe'] = {types.Weapon, 'axeNames'},
    ['iron battle axe'] = {types.Weapon, 'axeNames'},
    ['ingred_bread_01'] = {types.Ingredient, 'breadNames'},
    ['misc_com_wood_cup_01'] = {types.Miscellaneous, 'cupNames'},
    ['misc_com_wood_cup_02'] = {types.Miscellaneous, 'cupNames'},
    ['misc_com_metal_cup_01'] = {types.Miscellaneous, 'cupNames'},
    ['misc_com_metal_cup_02'] = {types.Miscellaneous, 'cupNames'},
}

local lower = {['Ё']='ё'}
for i = 0, 15 do
    lower[string.char(208,144+i)] = string.char(208,176+i)
    lower[string.char(208,160+i)] = string.char(209,128+i)
end

local function normalize(value)
    return value:lower():gsub('\208[\129\144-\175]', lower):gsub('%s+', ' '):match('^%s*(.-)%s*$')
end

local function matches(key, value)
    for word in L(key):gmatch('[^|]+') do
        if word == value then return true end
    end
    return false
end

local function parse(body)
    local text = normalize(body):gsub('[.!]$', '')
    for word in L('firstPerson'):gmatch('[^|]+') do
        if text:sub(1, #word + 1) == word .. ' ' then
            text = text:sub(#word + 2)
            break
        end
    end
    for _, key in ipairs({'takeVerbs', 'stealVerbs'}) do
        for word in L(key):gmatch('[^|]+') do
            if text == word or text:sub(1, #word + 1) == word .. ' ' then
                local name=text:sub(#word + 2)
                for prefix in L('articles'):gmatch('[^|]+') do
                    if name:sub(1, #prefix + 1) == prefix .. ' ' then
                        name=name:sub(#prefix + 2)
                        break
                    end
                end
                return name, key == 'stealVerbs'
            end
        end
    end
end

local function inspect(item, name, steal)
    if not item or not item:isValid() or not item.enabled or not self.cell or item.cell ~= self.cell
        or item.count ~= 1 or item.parentContainer or item.globalVariable
        or not types.Item.objectIsInstance(item) or (self.position - item.position):length() > 160 then
        return nil, 'unsafe'
    end
    local entry = items[item.recordId]
    if not entry or not entry[1].objectIsInstance(item) then return nil, 'unsafe' end
    local record = entry[1].record(item)
    if not record or record.mwscript or (entry[1] == types.Miscellaneous and record.isKey)
        or (entry[1] == types.Weapon and record.enchant) or not record.name
        or record.name:find('[%c#]') or #record.name > 100 then return nil, 'unsafe' end
    if not matches('itemNames', name) and not matches(entry[2], name)
        and name ~= item.recordId and name ~= normalize(record.name) then return nil, 'unsafe' end
    local owner = item.owner
    local owned = owner.factionId or (owner.recordId and owner.recordId ~= self.object.recordId)
    if owned and not steal then return nil, 'owned' end
    return {
        item=item, id=item.id, record=item.recordId, label=record.name, name=name, steal=steal,
        owner=owner.recordId, faction=owner.factionId, cell=self.cell,
        question=L(owned and 'stealConfirm' or 'takeConfirm', {name=record.name}),
    }
end

-- nil alone means another action. Never forward a rejected take to another handler.
function take.preview(body, item)
    local name, steal = parse(body)
    if not name then return end
    return inspect(item, name, steal)
end

function take.confirm(request)
    request.expires = core.getRealTime() + 2
    request.start = core.getSimulationTime()
    pending = request
end

function take.cancel() pending = nil end
function take.busy() return pending ~= nil end

local function count(p)
    return types.Actor.inventory(self.object):countOf(p.record)
end

local function step(p)
    if not self:isActive() or self.cell ~= p.cell or types.Actor.isDead(self.object)
        or core.getRealTime() >= p.expires then return p.before and 'unverified' or 'unsafe' end
    if p.before then
        if count(p) ~= p.before + 1 then return end
        if p.item:isValid() and p.item.cell and p.item.enabled and p.item.count > 0 then return end
        for _, other in ipairs(nearby.items) do
            if other:isValid() and other.id == p.id and other.enabled and other.count > 0 then return end
        end
        return 'taken'
    end
    -- In GUI mode the engine's focus query follows the pointer. Wait for a
    -- fresh crosshair query in gameplay before committing even a confirmed take.
    if I.UI.getMode() then return 'unsafe' end
    if core.isWorldPaused() or core.getSimulationTime() <= p.start then return end
    local focus = camera.getFocusRay()
    local check = inspect(p.item, p.name, p.steal)
    if not check or not focus or focus.hitObject ~= p.item or check.id ~= p.id
        or check.record ~= p.record or check.owner ~= p.owner or check.faction ~= p.faction
        or not types.Actor.canMove(self.object)
        or not types.Player.getControlSwitch(self.object, types.Player.CONTROL_SWITCH.Controls) then
        return 'unsafe'
    end
    p.before = count(p)
    p.item:activateBy(self)
end

function take.onFrame()
    local p = pending
    if not p then return end
    local ok, result = pcall(step, p)
    if not ok then result = p.before and 'unverified' or 'unsafe' end
    if result then
        pending = nil
        ui.showMessage(L(result, {name=p.label}))
    end
end

return take
