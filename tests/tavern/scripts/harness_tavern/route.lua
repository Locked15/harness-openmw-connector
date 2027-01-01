-- New-game fixture. After combat the same player walks between interviews.
-- Ordinary door activations are the only way to change cells.
local world, types, core = require('openmw.world'), require('openmw.types'), require('openmw.core')
local mode = require('scripts.harness_tavern.mode')
if mode ~= 'route' then return {} end

local inn, city = 'Balmora, Eight Plates', 'Balmora'
local legs = {'Balmora, Guild of Fighters', 'Balmora, Guild of Mages', 'home', 'home', inn}
local people = {'target','front','back','blocked'}
local player, phase, after, scene, entry, start, task
local used, visited = {}, {}
local suspendedFine
local function restoreFine()
    if suspendedFine then
        local current=types.Player.getCrimeLevel(player)
        types.Player.setCrimeLevel(player,current+suspendedFine)
        print('[ROUTE] fixture restored_bounty='..types.Player.getCrimeLevel(player))
        suspendedFine=nil
    end
end
local member, leg, serial, count = 0, 0, 0, 0
local function log(s) print('[ROUTE] '..s) end
local function stop(reason)
    phase=nil
    restoreFine()
    log(reason and 'error='..reason or 'done conversations='..count)
    core.quit()
end
local function wait(k,delay)
    phase,after=k,core.getRealTime()+delay
end

local function accessible(o)
    return o and o:isValid() and o.enabled and types.Door.objectIsInstance(o)
        and types.Door.isTeleport(o) and not types.Lockable.isLocked(o) and not types.Lockable.getTrapSpell(o)
end
local function door(name)
    local result,cost=nil,math.huge
    local cells={[player.cell.id]=player.cell}
    if player.cell.isExterior then
        for _,n in ipairs(world.activeActors) do
            if n.cell and n.cell.isExterior and n.cell.name==city then cells[n.cell.id]=n.cell end
        end
    end
    for _,cell in pairs(cells) do
        for _,d in ipairs(cell:getAll(types.Door)) do
            if accessible(d) then
                local c=types.Door.destCell(d)
                if c and ((name=='home' and not c.isExterior and c.name:match(' House$')
                    and not visited[c.name] and #c:getAll(types.NPC)>0) or c.name==name) then
                    local score
                    if name==city then score=(d.position-entry):length()
                    elseif name=='home' then score=(d.position-player.position):length()
                    else score=d.position.z end
                    if score<cost then result,cost=d,score end
                end
            end
        end
    end
    return result
end
local function resident(n)
    return n and n:isValid() and n~=player and n.enabled and n.cell==player.cell
        and types.NPC.objectIsInstance(n) and not types.Actor.isDead(n)
end
local function nearest()
    local best,cost=nil,math.huge
    for _,npc in ipairs(world.activeActors) do
        if resident(npc) and not used[npc.id] then
            local d=(npc.position-player.position):length()
            if d<cost then best,cost=npc,d end
        end
    end
    return best
end
local function go(goal,verb,role)
    serial=serial+1
    task={goal=goal,verb=verb,role=role,serial=serial}
    log(('start=%d leg=%d cell=%s verb=%s role=%s target=%s distance=%.1f'):format(
        serial,leg,player.cell.name,verb,role,goal.id,(goal.position-player.position):length()))
    player:sendEvent('TavernWalk',task)
    wait('moving',0)
end

local function nextInterview()
    if leg==0 then wait('guests',1.45)
    elseif leg==#legs then stop()
    else wait('leave',1.45) end
end

local function reached(e)
    if phase~='moving' or task.serial~=e.serial then return end
    local o=e.goal
    if e.skipped then
        log('skipped='..task.role..' reason='..e.skipped)
        if task.verb=='ask' then return nextInterview() end
        if task.verb=='enter' then return wait('next',1) end
        return stop('no_exit')
    end
    if task.verb=='ask' then
        assert(resident(o) and o==task.goal,'wrong_actor')
        count=count+1
        used[o.id]=true
        log(('talked=%s id=%s role=%s'):format(types.NPC.record(o).name,o.id,task.role))
        return nextInterview()
    end
    assert(accessible(o) and types.Door.destCell(o)==types.Door.destCell(task.goal),'wrong_door')
    assert((player.position-o.position):length()<216,'distant_door')
    o:activateBy(player)
    wait(task.verb=='enter' and 'inside' or 'outside',1)
end

local function tick()
    local now=core.getRealTime()
    if now-start>540 then return stop('timeout') end
    if now<after or core.isWorldPaused() then return end
    if phase=='guests' then
        member=member+1
        local role=people[member]
        if not role then return wait('leave',0.4) end
        if resident(scene[role]) then return go(scene[role],'ask',role) end
        log('unavailable='..role)
    elseif phase=='leave' then
        -- Capture the original penalty first. In this disposable route only,
        -- suspend this assault's fine while crossing town to avoid a mandatory
        -- guard dialogue consuming a trial question. Never change a real save.
        if leg==0 and scene.bounty and scene.bounty>0 and types.Player.getCrimeLevel(player)==scene.bounty then
            suspendedFine=scene.bounty
            log('fixture suspended_bounty='..suspendedFine)
            types.Player.setCrimeLevel(player,0)
        end
        return go(assert(door(city),'no_exit'),'exit','exit')
    elseif phase=='outside' then
        assert(player.cell.isExterior and player.cell.name==city,'wrong_exit')
        return wait('next',0.6)
    elseif phase=='next' then
        leg=leg+1
        if leg>#legs then return stop() end
        local destination=door(legs[leg])
        if destination then
            legs[leg]=types.Door.destCell(destination).name
            visited[legs[leg]]=true
            return go(destination,'enter',legs[leg])
        end
        log('missing='..legs[leg])
    elseif phase=='inside' then
        assert(player.cell.name==legs[leg],'wrong_interior')
        if leg==#legs then restoreFine() end
        entry=player.position
        local npc,role
        if leg==1 then npc,role=scene.absent,'absent'
        elseif leg==#legs then npc,role=scene.front,'revisit' end
        if not resident(npc) then npc,role=nearest(),'resident' end
        if not npc then log('empty='..player.cell.name); return nextInterview() end
        go(npc,'ask',role)
    end
end

local function safe(f)
    return function(e)
        local ok,err=pcall(f,e)
        if not ok then stop(tostring(err)) end
    end
end

return {
    eventHandlers={TavernReady=safe(function(data)
        if not start or phase then return end
        player=world.players[1]
        assert(player.cell.name==inn,'wrong_start')
        scene,entry=data,player.position
        log('depart='..inn)
        wait('guests',1.5)
    end),TavernReached=safe(reached)},
    engineHandlers={
        onNewGame=function() start=core.getRealTime() end,
        onLoad=function() phase,start=nil,nil end,
        onUpdate=safe(function() if phase then tick() end end),
    }
}
