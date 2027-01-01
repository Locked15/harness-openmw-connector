-- New disposable English GOTY scene: --skip-menu --start "Balmora, Meldor: Armorer".
-- No attributes, disposition, ownership, combat outcome or inventory is set here.
local world=require('openmw.world')
local types=require('openmw.types')
local core=require('openmw.core')
local util=require('openmw.util')
local mode=require('scripts.strike_stage.mode')
local started, player, placed, smith, item
local record='iron war axe'

local function fail(reason)
    started=nil
    print('[HARNESS_STRIKE_TEST] error='..reason)
    core.quit()
end

local function setup()
    local now=core.getRealTime()
    if now-started>18 then return fail('setup_timeout') end
    if not player then
        local p=world.players[1]
        if not p or not p:isValid() or not p.cell then return end
        if p.cell.isExterior or p.cell.name~='Balmora, Meldor: Armorer' then return fail('start_cell') end
        player=p
        player:sendEvent('StrikeWatch',{deadline=started+55})
    end
    if not placed then
        for _,actor in ipairs(world.activeActors) do
            if actor.cell==player.cell and actor~=player and actor.recordId=='meldor'
                and actor.enabled and not types.Actor.isDead(actor) then
                if smith then return fail('ambiguous_actor') end
                smith=actor
            end
        end
        if not smith then return end
        if types.Actor.inventory(player):countOf(record)~=0 then return fail('existing_axe') end
        local position=smith.position+util.vector3(0,94,8)
        for _,obj in ipairs(player.cell:getAll()) do
            if obj.enabled and types.Weapon.objectIsInstance(obj) and (obj.position-position):length()<=150 then
                local t=types.Weapon.record(obj).type
                if t==types.Weapon.TYPE.AxeOneHand or t==types.Weapon.TYPE.AxeTwoHand then
                    return fail('existing_world_axe')
                end
            end
        end
        player:teleport(smith.cell,position,{rotation=util.transform.rotateZ(math.pi),onGround=true})
        if mode=='strike' then
            item=world.createObject(record,1)
            item:teleport(smith.cell,smith.position+util.vector3(-43,-13,8),{onGround=true})
        end
        placed=now
        return
    end
    if now-placed<1.6 or core.isWorldPaused() then return end
    if not smith:isValid() or smith.cell~=player.cell then return fail('lost_actor') end
    if item and (not item:isValid() or not item.enabled or item.cell~=player.cell or item.count~=1
        or item.owner.recordId or item.owner.factionId) then return fail('item_placement') end
    player:sendEvent('StrikePlaced',{actor=smith,item=item})
    started=nil
end

return {engineHandlers={
    onNewGame=function()
        if mode~='strike' and mode~='missing' then return fail('mode') end
        print('[HARNESS_STRIKE_TEST] stage=start mode='..mode)
        started,player,placed,smith,item=core.getRealTime(),nil,nil,nil,nil
    end,
    onLoad=function() started=nil end,
    onUpdate=function()
        if started and not pcall(setup) then fail('setup_exception') end
    end,
}}
