-- Shared strict decoding. No caller-supplied stat, object handle or Lua expression.
local types = require('openmw.types')
local M = {}
local verbs = {admire=true, taunt=true, follow=true, stop=true, theft=true,strike=true}
function M.parse(s)
    if type(s) ~= 'string' or #s > 110 then return end
    local id, verb, grade, chance, roll, tail =
        s:match('^(%d+) ([a-z]+) (%-?%d) (%d+) (%d+)(.*)$')
    if not id or #id > 20 or not verbs[verb] then return end
    local record
    if verb == 'theft' or verb=='strike' then
        record = tail:match('^ ([a-z0-9_]+)$')
        if not record or #record > 64 or (verb=='strike' and record~='axe') then return end
    elseif tail ~= '' then return end
    if #chance > 3 or #roll > 3 then return end
    grade, chance, roll = tonumber(grade), tonumber(chance), tonumber(roll)
    if math.abs(grade)>5 or chance>100 or roll<1 or roll>100 then return end
    return {id=id, verb=verb, grade=grade, chance=chance, roll=roll,
        success=roll<=chance, recordId=record}
end

function M.pair(npc, player, range)
    if not npc or not npc:isValid() or not player:isValid() or not player.cell
        or player.cell~=npc.cell or npc==player or not types.Player.objectIsInstance(player)
        or not types.NPC.objectIsInstance(npc) then return false end
    for _,obj in ipairs({npc,player}) do
        if not obj.enabled or types.Actor.isDead(obj) then return false end
    end
    return (npc.position-player.position):length() <= range
end

local posts = {guard=true, ordinator=true, merchant=true, trader=true, smith=true,
    publican=true, caravaner=true, gondolier=true, shipmaster=true, apothecary=true,
    drillmaster=true, ['guild guide']=true, ['master-at-arms']=true}

local function int(n)
    assert(type(n)=='number' and n>=-32768 and n<=32767)
    return (math.modf(n))
end

function M.facts(npc, player, busy)
    local base = types.NPC.record(npc)
    local class = base.class:lower()
    assert(class~='' and type(busy)=='boolean')
    local duty = posts[class] or class:match(' guard$')~=nil or class:match(' service$')~=nil
    for _,k in ipairs({'Travel','Barter','Spells','Spellmaking','Enchanting','Training','Repair'}) do
        local service = base.servicesOffered[k]
        assert(type(service)=='boolean')
        duty = duty or service
    end
    local theft = npc.recordId=='fargoth'
    local favor = false
    if theft then
        local q = types.Player.quests(player)['ms_fargothring']
        assert(type(q.started)=='boolean' and type(q.stage)=='number')
        favor = q.started and q.stage==100
    end
    local skills = types.NPC.stats.skills
    local extra = skills.axe and types.Actor.stats.attributes.strength
    return {axe=extra and int(skills.axe(player).modified),smith=class=='smith',
        strength=extra and int(types.Actor.stats.attributes.strength(player).modified),
        record=npc.recordId, busy=busy, duty=duty, favor=favor, theft=theft,
        intelligence=int(types.Actor.stats.attributes.intelligence(player).modified),
        resistance=int(skills.speechcraft(npc).modified), sneak=int(skills.sneak(player).modified)}
end

return M
