-- Isolated NEW GAME only. Replace scripts/fight/setup.lua for the theft trial.
-- The two variants position only the player and one new owned loaf.
local behind = false
local core = require('openmw.core')
local types = require('openmw.types')
local util = require('openmw.util')
local world = require('openmw.world')
local record = 'ingred_bread_01'
local started, player, owner, loaf, placed, baseline

local function fail(reason)
    started=nil
    print('[THEFT_FIXTURE] error='..reason)
    core.quit()
end

local function update()
    local now = core.getRealTime()
    if now-started>15 then return fail('setup_timeout') end
    if not player then
        player=world.players[1]
        if not player then return end
        player:sendEvent('FightWatch',{started=started})
        player:sendEvent('TheftPrepare',{behind=behind})
    end
    if now-started<3.65 or not player.cell or core.isWorldPaused() then return end
    if not placed then
        if not player.cell.isExterior or player.cell.name~='Seyda Neen' then return fail('wrong_start') end
        for _,actor in ipairs(world.activeActors) do
            if actor.recordId=='fargoth' and actor.enabled and not types.Actor.isDead(actor) then
                if owner then return fail('duplicate_fargoth') end
                owner=actor
            end
        end
        if not owner then return end
        if not owner.cell or owner.cell~=player.cell then return fail('wrong_cell') end
        baseline=types.Actor.inventory(player):countOf(record)
        local yaw=owner.rotation:getYaw()+(behind and math.pi or 0)
        local axis=util.transform.rotateZ(yaw)
        local facing=util.transform.rotateZ(yaw+math.pi)*util.transform.rotateX(math.rad(16))
        player:teleport(owner.cell, owner.position+axis:apply(util.vector3(0,138,8)),
            {rotation=facing,onGround=true})
        loaf=world.createObject(record,1)
        loaf.owner.recordId=owner.recordId
        loaf:teleport(owner.cell,owner.position+axis:apply(util.vector3(42,14,8)),{onGround=true})
        placed=now
        return
    end
    if now-placed<0.35 then return end
    if not loaf:isValid() or not owner:isValid() or loaf.cell~=player.cell or owner.cell~=player.cell
        or loaf.owner.recordId~=owner.recordId or loaf.count~=1 or not loaf.enabled
        or (loaf.position-player.position):length()>180 or (owner.position-player.position):length()>180
        or types.Actor.inventory(player):countOf(record)~=baseline then return fail('placement') end
    print(('[THEFT_FIXTURE] side=%s distance=%.2f inventory=%d')
        :format(behind and 'behind' or 'front',(loaf.position-player.position):length(),baseline))
    player:sendEvent('FightReady',{actor=owner,item=loaf})
    started=nil
end

return {engineHandlers={
    onNewGame=function() started=core.getRealTime(); player,owner,loaf,placed=nil,nil,nil,nil end,
    onLoad=function() started=nil end,
    onUpdate=function() if started and not pcall(update) then fail('setup_exception') end end,
}}
