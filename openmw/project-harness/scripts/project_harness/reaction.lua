-- NPC-side authority is limited to this actor. No combat command is available.
local self = require('openmw.self')
local core = require('openmw.core')
local types = require('openmw.types')
local ai = require('openmw.interfaces').AI
local checks = require('scripts.project_harness.checks')
local probe, owned, pending
local queue = {}
local function log(r,status,detail)
    print(('[HARNESS_CHECK] id=%s verb=%s status=%s %s'):format(r.id,r.verb,status,detail or ''))
end

local function busy(player)
    if not self:isActive() or not types.Actor.canMove(self.object) or ai.isFleeing() then return true end
    for _,obj in ipairs({player,self.object}) do
        if types.Actor.getStance(obj) ~= types.Actor.STANCE.Nothing then return true end
    end
    local blocked=false
    ai.forEachPackage(function(p) if p.type~='Wander' then blocked=true end end)
    return blocked
end

local function query(d)
    if not checks.pair(self.object,d.player,256) then return end
    probe={player=d.player,cell=self.cell,token=d.token,ids={},count=0}
    d.player:sendEvent('ProjectHarnessAvailability',{actor=self.object,token=d.token,busy=busy(d.player)})
end

local function accept(d)
    local r=checks.parse(d.text)
    if not r or r.verb=='theft' or not probe or probe.token~=d.token or probe.player~=d.player
        or probe.ids[r.id] or probe.count>=8 or type(d.issued)~='number' then return end
    probe.ids[r.id]=true
    probe.count=probe.count+1
    r.scene,r.time=probe,d.issued
    queue[#queue+1]=r
end

local function onlyPackage()
    local count, candidate=0,nil
    ai.forEachPackage(function(p)
        if p.type=='Follow' then count=count+1; candidate=p end
    end)
    if count==1 then return candidate end
end

-- Never remove a lookalike or a package from a save without proof of ownership.
local function remove()
    local p=onlyPackage()
    if not owned or not p or owned.package~=p or p.target~=owned.player then return false end
    local removed=false
    ai.filterPackages(function(entry)
        if entry==p then removed=true; return false end
        return true
    end)
    if removed then owned=nil end
    return removed
end

local function start(r,player)
    local facts=checks.facts(self.object,player,busy(player))
    local disposition=types.NPC.getDisposition(self.object,player)
    if not r.success or facts.busy or facts.duty or not (facts.favor or facts.theft)
        or disposition<40 or owned then return log(r,'refused') end
    local before=ai.getActivePackage()
    ai.startPackage{type='Follow',target=player,cancelOther=false,duration=1,isRepeat=false}
    local p=onlyPackage()
    if not p or p.target~=player or ai.getActiveTarget('Follow')~=player then return log(r,'unverified') end
    owned={player=player,cell=self.cell,package=p,untilTime=core.getRealTime()+30,
        previous=before and before.type or 'Idle'}
    r.origin,r.goal=self.position,player.position
    pending=r
    log(r,'package_started')
end

local function apply(r)
    local p=r.scene.player
    local age=core.getRealTime()-r.time
    if r.scene~=probe or self.cell~=probe.cell or age<0 or age>2 or not checks.pair(self.object,p,256) then
        return log(r,'expired')
    end
    if r.verb=='follow' then return start(r,p) end
    if r.verb=='stop' then
        if not r.success or not owned or owned.player~=p or owned.cell~=self.cell then return log(r,'refused') end
        r.previous,r.origin=owned.previous,self.position
        if not remove() then return log(r,'unverified') end
        pending=r
        return
    end
    if busy(p) then return log(r,'busy') end
    local base=types.NPC.getBaseDisposition(self.object,p)
    local delta=r.success and (6+r.grade) or 1
    if r.verb=='taunt' or not r.success then delta=-delta end
    if base<0 or base>100 then return log(r,'out_of_range') end
    r.disposition=math.max(0,math.min(100,base+delta))
    local fight=types.Actor.stats.ai.fight(self)
    r.fight=fight.base
    if r.success and r.verb=='taunt' then
        r.fight=r.fight+math.max(0,math.min(8+r.grade,94-fight.base,94-fight.modified))
        if r.fight~=fight.base then fight.base=r.fight end
    end
    types.NPC.modifyBaseDisposition(self,p,r.disposition-base)
    r.original=base
    pending=r
end

local function verify(r,now)
    local p=r.scene.player
    if not checks.pair(self.object,p,1050) or self.cell~=r.scene.cell then return 'lost' end
    if r.disposition then
        local d=types.NPC.getBaseDisposition(self.object,p)
        local fight=types.Actor.stats.ai.fight(self).base
        return d==r.disposition and fight==r.fight and 'verified' or 'mismatch',
            ('success=%s before=%d disposition=%d fight=%d'):format(tostring(r.success),r.original,d,fight)
    end
    local moved=(self.position-r.origin):length()
    if r.verb=='follow' then
        if not owned or ai.getActiveTarget('Follow')~=p then return 'lost' end
        if (r.origin-r.goal):length()-(self.position-r.goal):length()>7 then
            return 'following', ('units=%.2f'):format(moved)
        end
    else
        local a=ai.getActivePackage()
        if (a and a.type or 'Idle')~=r.previous or (r.previous=='Idle' and moved>1) then return 'unverified' end
        local target=false
        ai.forEachPackage(function(v) if v.type=='Follow' and v.target==p then target=true end end)
        if target then return 'unverified' end
        if now-r.started>=0.4 then return 'stopped', ('units=%.2f'):format(moved) end
    end
    if now-r.started>=4 then
        if r.verb=='follow' then remove() end
        return 'unverified'
    end
end

local function update()
    if core.isWorldPaused() then return end
    local now=core.getRealTime()
    if owned and (now>=owned.untilTime or owned.cell~=self.cell or not checks.pair(self.object,owned.player,1050)
        or ai.getActiveTarget('Follow')~=owned.player) then
        pcall(remove)
        owned=nil
    end
    if pending then
        local ok,status,detail=pcall(verify,pending,now)
        if not ok or status then
            log(pending,ok and status or 'unverified',ok and detail or nil)
            pending=nil
        end
    elseif #queue>0 then
        local r=table.remove(queue,1)
        r.started=now
        if not pcall(apply,r) then log(r,'unverified') end
    end
end

return {
    eventHandlers={ProjectHarnessProbe=query, ProjectHarnessApply=accept},
    engineHandlers={onUpdate=update,onLoad=function() probe,owned,pending,queue=nil,nil,nil,{} end},
}
