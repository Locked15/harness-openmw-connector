-- New-game acceptance fixture only. Never load this into an existing save.
local core, world = require('openmw.core'), require('openmw.world')
local types, util = require('openmw.types'), require('openmw.util')
local player, phase, after, plan, index, door, target, started, seen, route
local function log(s) print('[BALMORA] '..s) end
local function fail(s) phase=nil; log('error '..s); core.quit() end
local function later(action,delay)
    phase=action
    after=core.getRealTime()+delay
end
local function choose(list)
    assert(#list>0,'empty candidate list')
    return table.remove(list,math.random(1,#list))
end
local function accessible(o)
    return o.enabled and types.Door.isTeleport(o) and not types.Lockable.isLocked(o)
        and not types.Lockable.getTrapSpell(o)
end
local function discover()
    local homes, inns, guilds, cells, entrances={},{},{},{},{}
    for _,obj in ipairs(world.activeActors) do
        if obj.cell and obj.cell.name=='Balmora' and obj.cell.isExterior then
            cells[obj.cell.id]=obj.cell
        end
    end
    for _,c in pairs(cells) do
        for _,o in ipairs(c:getAll(types.Door)) do
            if accessible(o) then
                local dest=types.Door.destCell(o)
                if dest and not dest.isExterior and #dest:getAll(types.NPC)>0 then
                    local name=dest.name
                    if not entrances[name] or entrances[name].position.z>o.position.z then entrances[name]=o end
                end
            end
        end
    end
    for name,o in pairs(entrances) do
        if name:match(' House$') then homes[#homes+1]=o
        elseif name:find('Eight Plates') or name:find('South Wall Cornerclub') or name:find('Lucky Lockup') then
            inns[#inns+1]=o
        elseif name:find('Guild of ') then guilds[#guilds+1]=o end
    end
    return {'street',choose(homes),choose(inns),'street',choose(homes),choose(guilds),choose(guilds)}
end
local function place(o,n)
    local axis=util.transform.rotateZ(o.rotation:getYaw())
    player:teleport(o.cell,o.position+axis:apply(util.vector3(0,n,8)),
        {onGround=true,rotation=util.transform.rotateZ(o.rotation:getYaw()+math.pi)})
end
local function approachDoor(o)
    -- Start at the matching arrival marker, on the accessible side of the door.
    local back,dist=nil,math.huge
    for _,other in ipairs(types.Door.destCell(o):getAll(types.Door)) do
        if types.Door.isTeleport(other) and types.Door.destCell(other)==o.cell then
            local d=(types.Door.destPosition(other)-o.position):length()
            if d<dist then back,dist=other,d end
        end
    end
    if back then
        local pos=types.Door.destPosition(back)
        local axis=o.position-pos
        local factor=math.max(0,1-90/math.max(1,axis:length()))
        player:teleport(o.cell,pos+axis*factor+util.vector3(0,0,8),
            {rotation=types.Door.destRotation(back),onGround=true})
    else
        place(o,-75)
    end
end
local function findActor()
    local actors={}
    for _,a in ipairs(world.activeActors) do
        if a~=player and a.enabled and a.cell and not seen[a.id] and types.NPC.objectIsInstance(a)
            and not types.Actor.isDead(a)
            and (a.cell==player.cell or (player.cell.isExterior and a.cell.isExterior and a.cell.name=='Balmora'))
            and not a.recordId:find('chargen') then
            actors[#actors+1]=a
        end
    end
    if #actors==0 then return fail('no residents') end
    target=choose(actors)
    seen[target.id]=true
    log(('pick=%d cell=%s candidates=%d actor=%s'):format(index,target.cell.name,#actors+1,types.NPC.record(target).name))
    place(target,100)
    later('activate',0.45)
end
local function tick()
    local now=core.getRealTime()
    if now<after or core.isWorldPaused() then return end
    if now-started>175 then return fail('timeout '..phase) end
    if phase=='init' then
        player=world.players[1]
        if not player or not player.cell then return end
        assert(player.cell.isExterior and player.cell.name=='Balmora')
        plan=discover()
        index=0
        -- Begin on the main street. The stock exterior spawn is on the hillside.
        player:teleport(world.getExteriorCell(-3,-2),util.vector3(-22250,-14250,780),{onGround=true})
        later('next',0.5)
    elseif phase=='next' then
        index=index+1
        if index>#plan then
            log('done conversations='..(index-1))
            phase=nil
            core.quit()
            return
        end
        assert(player.cell.isExterior)
        player:sendEvent('WalkStreet',{step=index})
        later('walk',1.8)
    elseif phase=='walk' then
        if plan[index]=='street' then return findActor() end
        door=plan[index]
        route=types.Door.destCell(door).name
        log('entrance='..route)
        approachDoor(door)
        later('door',0.35)
    elseif phase=='door' then
        assert(door:isValid() and accessible(door) and door.cell==player.cell)
        log('door range='..(door.position-player.position):length()); assert((door.position-player.position):length()<210,'door distance')
        door:activateBy(player)
        later('transition',0.85)
    elseif phase=='transition' then
        if route=='street' then
            assert(player.cell.isExterior and player.cell.name=='Balmora','exit failed')
            later('next',0.1)
        else
            assert(player.cell.name==route,'entry failed')
            findActor()
        end
    elseif phase=='activate' then
        assert(target:isValid() and target.enabled and target.cell==player.cell)
        local range=(player.position-target.position):length()
        assert(range<200,'actor distance')
        log(('activate=%d range=%.2f'):format(index,range))
        player:sendEvent('WalkDialogue',{actor=target,step=index})
        phase='talk'
    elseif phase=='exit' then
        local exits={}
        for _,o in ipairs(player.cell:getAll(types.Door)) do
            if accessible(o) then
                local out=types.Door.destCell(o)
                if out and out.isExterior and out.name=='Balmora' then exits[#exits+1]=o end
            end
        end
        door=choose(exits)
        route='street'
        approachDoor(door)
        later('door',0.35)
    end
end
return {
    eventHandlers={WalkFinished=function(data)
        if phase=='talk' and data.step==index and data.actor==target then
            later(player.cell.isExterior and 'next' or 'exit',0.25)
        end
    end},
    engineHandlers={
        onNewGame=function() started=core.getRealTime(); seen={}; later('init',3) end,
        onLoad=function() phase=nil end,
        onUpdate=function()
            if phase then
                local ok,err=pcall(tick)
                if not ok then fail(phase..' '..tostring(err)) end
            end
        end,
    },
}
