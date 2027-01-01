-- Only the visible subset of equipped items crosses the dialogue boundary.
local types = require('openmw.types')
local actor = types.Actor
local M = {}

local function hex(s)
    assert(type(s)=='string' and #s<=512 and s:find('%S') and not s:find('%c'))
    return (s:gsub('.',function(c) return string.format('%02x',c:byte()) end))
end

local function stat(n)
    assert(type(n)=='number' and n%1==0 and n<=4294967295)
    return math.max(0,n)
end

local function wear(item, maximum)
    if stat(maximum)==0 then return 100 end
    local current = types.Item.itemData(item).condition
    assert(type(current)=='number' and math.abs(current)<math.huge)
    return math.max(0,math.min(100,math.floor(100*current/maximum)))
end

-- Map the public named slots to the connector's InventoryStore wire numbers.
local slots = {
    [0]='Helmet','Cuirass','Greaves','LeftPauldron','RightPauldron',
    'LeftGauntlet','RightGauntlet','Boots','Shirt','Pants','Skirt','Robe',
    [16]='CarriedRight',[17]='CarriedLeft',
}

local function collect(player,npc)
    assert(player:isValid() and npc:isValid() and player~=npc and player.cell and player.cell==npc.cell)
    assert(types.Player.objectIsInstance(player) and types.NPC.objectIsInstance(npc))
    assert(not actor.isDead(player) and not actor.isDead(npc) and not types.NPC.isWerewolf(player))
    local effects = actor.activeEffects(player)
    assert(effects:getEffect('invisibility').magnitude<=0 and effects:getEffect('chameleon').magnitude<100)
    local faction = types.NPC.record(npc).primaryFaction
    local fields = {'-'}
    if faction~=nil and faction~='' then fields[1]=hex(faction) end

    local eq = actor.getEquipment(player)
    assert(type(eq)=='table')
    for key in pairs(eq) do
        assert(type(key)=='number' and key%1==0 and key>=0 and key<=18)
    end
    local visible = {}
    for slot,name in pairs(slots) do
        local key=actor.EQUIPMENT_SLOT[name]
        assert(type(key)=='number')
        visible[slot]=eq[key]
    end
    -- Match appearance::visible before reading any record or condition.
    if visible[11] then
        for _,i in ipairs({1,2,3,4,8,9,10}) do visible[i]=nil end
    end
    if visible[10] then visible[2]=nil end
    if visible[1] then visible[8]=nil end
    if visible[2] or visible[10] then visible[9]=nil end

    if visible[16] or visible[17] then
        local stance, st = actor.getStance(player),actor.STANCE
        assert(stance==st.Nothing or stance==st.Spell or stance==st.Weapon)
        if stance~=st.Weapon then visible[16],visible[17]=nil,nil end
        -- Fists and two-handed weapons do not show the off hand.
        if not visible[16] then visible[17]=nil end
    end

    for slot=0,17 do
        local item=visible[slot]
        if item~=nil then
            assert(item:isValid())
            local kind=item.type
            local record=kind.record(item)
            local power,condition=0,100
            if kind==types.Armor then
                assert(slot<=7 or slot==17)
                power=stat(record.baseArmor)
                condition=wear(item,record.health)
            elseif kind==types.Weapon then
                local t,w=record.type,types.Weapon.TYPE
                assert(slot==16 and type(t)=='number')
                if t~=w.ShortBladeOneHand and t~=w.LongBladeOneHand and t~=w.BluntOneHand
                    and t~=w.AxeOneHand and t~=w.MarksmanThrown then visible[17]=nil end
                power=math.max(stat(record.chopMaxDamage),stat(record.slashMaxDamage),stat(record.thrustMaxDamage))
                if t~=w.MarksmanThrown then condition=wear(item,record.health) end
            elseif kind==types.Lockpick or kind==types.Probe then
                assert(slot==16)
                condition=wear(item,record.maxCondition)
            elseif kind==types.Light then
                assert(slot==17 and record.isCarriable)
            else
                assert(kind==types.Clothing and slot>=5 and slot<=11)
            end
            fields[#fields+1]=string.format('%d %d %d %d %s',slot,stat(record.value),power,condition,hex(item.recordId))
        end
    end
    local wire=table.concat(fields,';')
    if #wire<=1250 then return wire end
end

-- A failed read must not be interpreted as the player wearing nothing.
function M.snapshot(player,npc)
    local ok,wire=pcall(collect,player,npc)
    if ok then return wire end
    return nil
end

return M
