-- Exercise the actor controller, pathfinder and collisions in one session.
local mode = require('scripts.harness_tavern.mode')
if mode ~= 'route' then return {} end
local core,types,self=require('openmw.core'),require('openmw.types'),require('openmw.self')
local nearby,debug,ui,cam=require('openmw.nearby'),require('openmw.debug'),require('openmw.interfaces').UI,require('openmw.camera')
local v=require('openmw.util').vector3
local progress=require('scripts.harness_tavern.progress')
local task,shot
local function log(s) print('[ROUTE] '..s) end
local function still()
    self.controls.movement,self.controls.sideMovement=0,0
end
local function done(reason)
    still()
    log(('reached=%s role=%s walked=%.1f status=%s'):format(task.verb,task.role,task.walked,reason or 'ok'))
    core.sendGlobalEvent('TavernReached',{serial=task.serial,goal=task.goal,skipped=reason})
    task=nil
end
local function frame()
    if not task then return end
    local now=core.getRealTime()
    local goal,verb=task.goal,task.verb
    if task.asking then
        if ui.getMode()=='Dialogue' then
            task.opened=true
            if now-shot>0.38 then debug.takeScreenshot(); shot=now end
            if now-task.asking>17 and not task.closing then
                task.closing=true
                log('dialogue_timeout='..task.role)
                ui.removeMode('Dialogue')
            end
        elseif task.opened and not ui.getMode() then
            return done(task.closing and 'dialogue_timeout' or nil)
        elseif now-task.asking>3 then return done('declined') end
        return
    end
    if now-task.since>44 then return done('stuck') end
    if core.isWorldPaused() or ui.getMode() then return end
    if not goal:isValid() or not goal.enabled then return done('unavailable') end
    if cam.getMode()==cam.MODE.Vanity then cam.setMode(cam.MODE.FirstPerson) end
    local pos=self.position
    task.walked=task.walked+(pos-task.last):length()
    task.last=pos
    local dist=(pos-goal.position):length()
    local focus=cam.getFocusRay()
    local door=focus and focus.hitObject
    if verb~='ask' and door and types.Door.objectIsInstance(door) and types.Door.isTeleport(door)
        and types.Door.destCell(door)==types.Door.destCell(goal) and (pos-door.position):length()<215 then
        task.goal,goal,dist=door,door,(pos-door.position):length()
    end
    local close=verb=='ask' and dist<142
    if close then
        local hit=nearby.castRay(pos+v(0,0,85),goal.position+v(0,0,85),{ignore=self})
        close=not hit.hit or hit.hitObject==goal
    end
    if close or (verb~='ask' and (dist<175 or (door==goal and dist<215))) then
        still()
        local delta=goal.position-pos
        cam.setYaw(math.atan2(delta.x,delta.y))
        debug.takeScreenshot()
        if verb=='ask' then
            task.asking,shot=now,now
            log(('activate=%s role=%s range=%.1f'):format(goal.id,task.role,dist))
            goal:activateBy(self)
        else done() end
        return
    end
    if now>=task.refresh then
        local _,path=nearby.findPath(pos,goal.position,{
            agentBounds=types.Actor.getPathfindingAgentBounds(self),destinationTolerance=verb=='ask' and 70 or 150,
            includeFlags=nearby.NAVIGATOR_FLAGS.Walk})
        task.path,task.idx,task.refresh=path or {},1,now+0.45
    end
    local path=task.path
    while task.idx<=#path and (path[task.idx]-pos):length()<58 do task.idx=task.idx+1 end
    local delta=(path[task.idx] or goal.position)-pos
    local turn=(math.atan2(delta.x,delta.y)-self.rotation:getYaw()+math.pi)%(2*math.pi)-math.pi
    self.controls.yawChange=math.max(-0.15,math.min(0.15,turn))
    self.controls.movement=math.abs(turn)<0.6 and 1 or 0
    self.controls.run=true
    local escape=task.progress(now,pos)
    self.controls.sideMovement=escape or 0
    if escape then
        self.controls.movement=-0.35
        task.refresh=0
    end
    if now-task.report>2 then
        log(('walking=%s distance=%.1f moved=%.1f'):format(verb,dist,task.walked))
        task.report=now
        debug.takeScreenshot()
    end
end
return {
    eventHandlers={TavernWalk=function(e)
        -- Event payloads can be read-only. Keep progress in a local table.
        task={serial=e.serial,goal=e.goal,verb=e.verb,role=e.role,since=core.getRealTime(),
            report=core.getRealTime(),progress=progress(),last=self.position,walked=0,refresh=0}
    end},
    engineHandlers={
        onLoad=function() task=nil end,
        onFrame=function()
            if not task then return end
            local ok,err=pcall(frame)
            if not ok then log('error='..tostring(err)); still(); task=nil; core.quit() end
        end,
    },
}
