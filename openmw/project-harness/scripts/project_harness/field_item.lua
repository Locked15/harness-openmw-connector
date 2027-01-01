-- Only ordinary, unowned cups and bread. Never search for a different object.
local core = require('openmw.core')
local types = require('openmw.types')
local self = require('openmw.self')
local nearby = require('openmw.nearby')
local camera = require('openmw.camera')
local ui = require('openmw.ui')
local I = require('openmw.interfaces')
local L = core.l10n('ProjectHarness')
local pickup = {}
local pending
local allowed = {
    misc_com_wood_cup_01='field_cups', misc_com_wood_cup_02='field_cups',
    misc_com_metal_cup_01='field_cups', misc_com_metal_cup_02='field_cups',
    ingred_bread_01='field_bread',
}

-- LuaJIT's string.lower handles only single-byte characters.
local lower = {['Ё']='ё'}
for i=0,15 do
    lower[string.char(208,144+i)]=string.char(208,176+i)
    lower[string.char(208,160+i)]=string.char(209,128+i)
end

local function normalize(value)
    return value:lower():gsub('\208[\129\144-\175]',lower):gsub('%s+',' '):match('^%s*(.-)%s*$')
end

local function strip(text,key)
    for word in L(key):gmatch('[^|]+') do
        if text:sub(1,#word+1)==word..' ' then return text:sub(#word+2) end
    end
end

local function matches(body,noun,name)
    local text=normalize(body):gsub('[.!]$','')
    local rest=strip(strip(text,'field_subjects') or text,'field_take_verbs')
    if not rest then return false end
    local object=strip(rest,'field_articles') or rest
    if object==normalize(name) then return true end
    for alias in L(noun):gmatch('[^|]+') do
        if object==alias then return true end
    end
    return false
end

function pickup.inspect(item,body)
    if not item:isValid() or not item.enabled or not self.cell or item.cell~=self.cell
        or item.count~=1 or item.parentContainer or item.globalVariable
        or not types.Item.objectIsInstance(item) or (self.position-item.position):length()>160
        then return nil,'field_unsafe' end
    local noun=allowed[item.recordId]
    if not noun then return nil,'field_unsafe' end
    local kind=noun=='field_cups' and types.Miscellaneous or types.Ingredient
    if not kind.objectIsInstance(item) then return nil,'field_unsafe' end
    local record=kind.record(item)
    if not record or (record.mwscript and record.mwscript~='')
        or (kind==types.Miscellaneous and record.isKey) or not record.name
        or not record.name:find('%S') or record.name:find('[%c#]') or #record.name>100
        or not matches(body,noun,record.name) then return nil,'field_unsafe' end
    local owner=item.owner
    if owner.factionId or (owner.recordId and owner.recordId~=self.object.recordId) then
        return nil,'field_owned'
    end
    return {item=item,id=item.id,record=item.recordId,cell=self.cell,name=record.name,
        owner=owner.recordId,body=body}
end

local function count(p)
    return types.Actor.inventory(self.object):countOf(p.record)
end

-- Called once on an unpaused gameplay frame, after explicit confirmation.
function pickup.activate(p)
    local focus=camera.getFocusRay()
    local current=pickup.inspect(p.item,p.body)
    if pending or core.isWorldPaused() or I.UI.getMode() or not focus or focus.hitObject~=p.item
        or not current or current.id~=p.id or current.record~=p.record or current.name~=p.name
        or current.owner~=p.owner or current.cell~=p.cell or not self:isActive()
        or types.Actor.isDead(self.object) or not types.Actor.canMove(self.object)
        or types.Actor.getKnockedDown(self.object) or types.NPC.isWerewolf(self.object)
        or not types.Player.getControlSwitch(self.object,types.Player.CONTROL_SWITCH.Controls)
        then return ui.showMessage(L('field_unsafe')) end
    p.before=count(p)
    p.expires=core.getRealTime()+2
    pending=p
    -- Let the engine and other mods veto the activation. Never retry.
    p.item:activateBy(self)
end

function pickup.cancel() pending=nil end
function pickup.busy() return pending~=nil end

local function verify(p)
    if self.cell~=p.cell or not self:isActive() or core.getRealTime()>=p.expires then
        return 'field_unverified'
    end
    if count(p)~=p.before+1 then return end
    if p.item:isValid() and p.item.count~=0 and p.item.parentContainer~=self.object then return end
    for _,other in ipairs(nearby.items) do
        if other:isValid() and other.id==p.id and other.cell and other.count>0 then return end
    end
    return 'field_taken'
end

function pickup.onFrame()
    if not pending then return end
    local ok,key=pcall(verify,pending)
    if not ok then key='field_unverified' end
    if key then
        local name=pending.name
        pending=nil
        if not I.UI.getMode() and not ui.getCursorVisible() then
            ui.showMessage(L(key,{name=name}))
        end
    end
end

return pickup
