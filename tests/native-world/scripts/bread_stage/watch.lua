-- Independent observation alongside the existing test-only PLAYER driver.
local core = require('openmw.core')
local types = require('openmw.types')
local self = require('openmw.self')
local near = require('openmw.nearby')
local ui = require('openmw.interfaces').UI
local behind, owner, loaf, ref, before, bounty, closed, result, done
local function count() return types.Actor.inventory(self.object):countOf('ingred_bread_01') end
local function crime() return types.Player.getCrimeLevel(self.object) end
local function changed(d)
    if not loaf or d.oldMode~='Dialogue' or d.newMode or closed then return end
    closed=core.getRealTime()
    if behind then self.controls.sneak=true end
    print(('[THEFT_OBSERVER] closed inventory=%d bounty=%d'):format(count(),crime()))
end
local function frame()
    if not closed or done then return end
    local elapsed=core.getRealTime()-closed
    if behind and elapsed<0.75 and not ui.getMode() then self.controls.sneak=true end
    if elapsed<3 then return end
    done=true
    local removed=not loaf:isValid() or loaf.count==0 or loaf.parentContainer==self.object
    for _,obj in ipairs(near.items) do
        if obj:isValid() and obj.id==ref and obj.cell and obj.count>0 then removed=false end
    end
    local delta=count()-before
    local confirmed=result and result.executed and result.status=='taken' and result.itemId==ref
        and removed and delta==1
    print(('[THEFT_OBSERVER] verified=%s removed=%s delta=%d crimeBefore=%d crimeAfter=%d')
        :format(tostring(confirmed==true),tostring(removed),delta,bounty,crime()))
end

return {
    eventHandlers={
        TheftPrepare=function(d)
            behind=d.behind
            types.NPC.stats.skills.sneak(self).base=100
            types.Actor.stats.attributes.intelligence(self).base=100
        end,
        FightReady=function(d)
            owner,loaf=d.actor,d.item
            ref,before,bounty=loaf.id,count(),crime()
            if owner.recordId~='fargoth' or loaf.owner.recordId~=owner.recordId then
                print('[THEFT_OBSERVER] error=owner')
                core.quit()
            end
        end,
        UiModeChanged=changed,
        ProjectHarnessTheftResult=function(d) result=d end,
    },
    engineHandlers={onFrame=frame},
}
