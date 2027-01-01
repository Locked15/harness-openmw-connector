-- Disposable fixture positions surveyed with the stock Eight Plates collision map.
local core = require('openmw.core')
local types = require('openmw.types')
local util = require('openmw.util')
local v = util.vector3
local function pose(actor, x, y, yaw)
    actor:teleport(actor.cell, v(x,y,-242), {onGround=true,rotation=util.transform.rotateZ(yaw)})
end
local function alive(a)
    return a and a:isValid() and a.enabled and not types.Actor.isDead(a)
end
local function stage(p, actors, absent, mode)
    assert(alive(absent) and absent.cell ~= p.cell,'absent_unavailable')
    local byId = {}
    for _,a in ipairs(actors) do byId[a.recordId:gsub(' ', '_')] = a end
    local scene = {
        player=p, target=byId.alvis_teri, front=byId.traven_marvos, back=byId.meril_hlaano,
        blocked=byId.itermerel, walk=mode == 'route', deadline=core.getRealTime()+170,
    }
    for _,role in ipairs({'target','front','back','blocked'}) do
        local a = scene[role]
        assert(alive(a),'missing_'..role)
        print(('[TAVERN] role=%s id=%s record=%s'):format(role,a.id,a.recordId:gsub(' ', '_')))
    end
    -- The player stays at the engine spawn. Only place the test NPCs.
    local pos=p.position
    assert((pos-v(-91.8,-289.7,-250)):length()<42,'spawn_changed')
    pose(scene.target,pos.x,pos.y+80,math.pi)
    pose(scene.front,pos.x+226,pos.y+78,-math.pi/2)
    pose(scene.back,pos.x+137,pos.y+3,math.pi/2)
    pose(scene.blocked,389,175,math.pi)
    p:sendEvent('TavernScene',scene)
    for _,a in ipairs(actors) do a:sendEvent('TavernPrepare',scene) end
    return {scene=scene, initial=types.Player.getCrimeLevel(p), absent=absent, actors=actors, phase='strike', step=0}
end

local function receipt(state, data)
    local s, absent = state.scene, state.absent
    assert(state.phase=='strike' and data.target==s.target and data.player==s.player,'bad_receipt')
    assert(alive(absent) and absent.cell~=s.player.cell,'absent_moved')
    print(('[TAVERN] stage=absent id=%s other_cell=true'):format(absent.id))
    if not s.walk then
        print('[TAVERN] stage=done talks=0')
        return core.quit()
    end
    local actual=types.Player.getCrimeLevel(s.player)
    print(('[TAVERN] verified=%s initial=%d actual=%d'):format(tostring(data.verified),state.initial,actual))
    if state.initial==0 and data.verified then state.bounty=actual end
    -- Cancel only combat against this test player after recording the result.
    for _,a in ipairs(state.actors) do a:sendEvent('TavernInterview',{}) end
    print('[TAVERN] stage=interview_reset')
    state.phase,state.when='settle',core.getRealTime()+1.3
end

local function tick(state)
    if state.phase=='strike' and core.getRealTime()>state.scene.deadline then
        state.phase='failed'
        print('[TAVERN] error=no_receipt')
        core.quit()
        return
    end
    if state.phase~='settle' or core.getRealTime()<state.when then return end
    state.phase='walking'
    local s=state.scene
    core.sendGlobalEvent('TavernReady',{target=s.target,front=s.front,back=s.back,blocked=s.blocked,absent=state.absent,bounty=state.bounty})
end
return {stage=stage,tick=tick,receipt=receipt}
