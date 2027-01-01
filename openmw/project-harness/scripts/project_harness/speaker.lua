-- Scene context and an optional journal owned by the current save.
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local storage = require('openmw.storage')
local section = storage.playerSection('ProjectHarnessSpeaker')
section:setLifeTime(storage.LIFE_TIME.GameSession)
local actor, cell, suspended, sink
local book=require('scripts.project_harness.journal').new()
local options=storage.playerSection('SettingsProjectHarnessDialogue')
local function remember() return options:get('remember')==true end
local records=require('scripts.project_harness.observations').new()
local lastHit, loaded, lastTheft = {}, 0, nil
local function witnessing()
    return options:get('enabled')==true and options:get('witnesses')==true
end

local checks = require('scripts.project_harness.checks')
local core, async = require('openmw.core'), require('openmw.async')
local widgets = require('openmw.ui')
local history = storage.playerSection('ProjectHarnessResultIds')
history:setLifeTime(storage.LIFE_TIME.GameSession)
local scene, widget, context, sequence = nil, nil, nil, 0
-- A successful engine contact is not proof of damage, a kill or an
-- unprovoked attack. Ignore notifications crossing a load or a cell change.
local function contact(e)
    if not witnessing() or type(e)~='table' or type(e.at)~='number' or not e.target
        or type(e.muted)~='boolean' or e.at<=loaded then return end
    local npc,now=e.target,core.getRealTime()
    if not (now>=e.at and now-e.at<=0.4) or not npc:isValid() or not npc.enabled
        or npc==self.object or not self.cell or npc.cell~=self.cell or not types.NPC.objectIsInstance(npc)
        or (npc.position-self.position):length()>360 then return end
    if lastHit[npc.id] and lastHit[npc.id]>=e.at then return end
    for id,time in pairs(lastHit) do if now-time>1 then lastHit[id]=nil end end
    lastHit[npc.id]=e.at
    local perception=require('scripts.project_harness.perception')
    local rows=perception.snapshot(self.object,npc,'hit')
    if e.muted then
        for i=#rows,1,-1 do if rows[i].sense=='heard' then table.remove(rows,i) end end
    end
    if not types.Actor.isDead(npc) then
        rows[#rows+1]={actor=npc,sense=perception.identifies(npc,self.object) and 'victim' or 'hurt'}
    end
    local n=records:record('hit',rows)
    print('[HARNESS_OBSERVATION] hit listeners='..n)
end

local function pickup(e)
    if not witnessing() or type(e)~='table' or e.status~='taken' or e.executed~=true
        or e.inventoryDelta~=1 or e.removed~=true or e.activationRequested~=true
        or type(e.id)~='string' or not history:get(e.id) or e.id==lastTheft
        or type(e.observers)~='table' then return end
    lastTheft=e.id
    local n=records:record('take',e.observers)
    print('[HARNESS_OBSERVATION] take listeners='..n)
end

local function report(result, status)
    print('[HARNESS_CHECK] id='..result.id..' verb='..result.verb..' status='..status)
end

local function clear()
    if sink then sink:destroy(); sink=nil end
    if widget then widget:destroy(); widget=nil end
    if context then context:destroy(); context=nil end
    scene=nil
    actor, cell, suspended = nil, nil, nil
    section:set('current', nil)
end

local function integer(read, fallback)
    local ok, value = pcall(read)
    if ok and type(value)=='number' and value >= -32768 and value <= 32767 then
        return (math.modf(value))
    end
    return fallback
end

local function route()
    -- ESM3 exterior IDs are serialized from the destination grid, not a localized name.
    for _, dest in ipairs(types.NPC.record(actor).travelDestinations) do
        if dest.cellId == 'Esm3ExteriorCell:-3:-3' then return true end
    end
    return false
end

local function valid()
    return actor and actor:isValid() and actor.enabled and types.NPC.objectIsInstance(actor)
        and not types.Actor.isDead(actor) and actor ~= self.object
        and cell and self.cell == cell and actor.cell == cell
end

local function eligible()
    return valid() and checks.pair(actor,self.object,256)
        and storage.playerSection('SettingsProjectHarnessDialogue'):get('enabled')==true
end

local function receive(view, text)
    local r = checks.parse(text)
    if not r or history:get(r.id) then return end
    history:set(r.id,true)
    if view~=scene or ui.getMode()~='Dialogue' or not eligible() then return report(r,'stale') end
    local now = core.getRealTime()
    local n = #view.items
    if n>=8 or (n>=4 and now-view.items[n-3].time<1) then return report(r,'limited') end
    view.items[n+1]={text=text,time=now}
    report(r,'pending_close')
end

local function publish(text)
    if not scene or not scene.serial then return end
    local encoded=text:gsub('.',function(c) return string.format('%02x',c:byte()) end)
    if context then context:destroy(); context=nil end
    context=widgets.create{
        type=widgets.TYPE.Widget,layer='Windows',
        name=string.format('OMWSE_Dialogue_Context_v1_%d_%d_',scene.serial,scene.line)..encoded,
        props={visible=false,ignorePointerEvents=true},
    }
end

-- Use only the exact INFO selected by the engine for this actor. Keep the
-- original history and its executable links entirely under OpenMW control.
local function response(d)
    if not scene or not scene.serial or ui.getMode()~='Dialogue' or not eligible()
        or d.actor~=actor or d.type~='topic'
        or storage.playerSection('SettingsProjectHarnessDialogue'):get('rewrite')~=true then return end
    local record=core.dialogue.topic.records[d.recordId]
    if not record then return end
    for _,info in ipairs(record.infos) do
        if info.id==d.infoId then
            local line=info.text
            if type(line)=='string' and #line<=2048 and line:find('%S')
                and not line:find('[%c%%#@{}]') then
                scene.line=scene.line+1
                publish(line)
            end
            return
        end
    end
end

local function open()
    if not eligible() then return end
    sequence=sequence+1
    local snap=section:getCopy('current')
    local view={token=sequence,items={},serial=snap and snap.conversation and snap.conversation.serial,line=0}
    scene=view
    widget=widgets.create{
        type=widgets.TYPE.TextEdit,name='OMWSE_Dialogue_Result_v1',layer='Windows',
        props={visible=false,ignorePointerEvents=true},
        events={textChanged=async:callback(function(text) receive(view,text) end)},
    }
    if view.serial and snap.backlog and remember() then
        local instance,record=snap.conversation.instance,actor.recordId
        sink=widgets.create{
            type=widgets.TYPE.TextEdit,layer='Windows',
            name=string.format('OMWSE_Dialogue_Journal_v1_%d',view.serial),
            props={visible=false,ignorePointerEvents=true},
            events={textChanged=async:callback(function(text)
                if view==scene and ui.getMode()=='Dialogue' and remember() and eligible()
                    and actor.id==instance and actor.recordId==record then
                    book:append(actor,text)
                end
            end)},
        }
    end
    publish('')
    actor:sendEvent('ProjectHarnessProbe',{player=self.object,token=view.token})
end

-- Only currently equipped, visible gear and bounded public scene data
-- are passed on. Unknown equipment is different from an empty outfit.
local function visibleScene(player)
    local rec=types.NPC.record(actor)
    local sceneData={location=cell.name,profession=rec.class,race=rec.race}
    local ok,outfit=pcall(function()
        return require('scripts.project_harness.outfit').snapshot(player,actor)
    end)
    if ok then sceneData.outfit=outfit end
    local count=0
    for _,obj in ipairs(require('openmw.nearby').items) do
        if obj:isValid() and obj.enabled and obj.cell==cell and not obj.parentContainer
            and (obj.position-player.position):length()<=150 and types.Weapon.objectIsInstance(obj) then
            local t=types.Weapon.record(obj).type
            if t==types.Weapon.TYPE.AxeOneHand or t==types.Weapon.TYPE.AxeTwoHand then
                count=math.min(2,count+1)
            end
        end
    end
    sceneData.axes=count
    return sceneData
end

local function availability(data)
    if not scene or data.actor~=actor or data.token~=scene.token or not eligible() then return end
    local snapshot=section:getCopy('current')
    local ok, facts=pcall(checks.facts,actor,self.object,data.busy)
    if ok and snapshot then
        snapshot.facts=facts
        local observed,details=pcall(visibleScene,self.object)
        if observed then snapshot.details=details end
        section:set('current',snapshot)
    end
end

-- Topic changes keep the same dialogue. Submenus, reloads or changed targets discard work.
local function commit()
    if not eligible() or ui.getMode() then return end
    for _,item in ipairs(scene.items) do
        local r=checks.parse(item.text)
        if core.getRealTime()-item.time>90 then
            report(r,'expired')
        else
            r.actor=actor
            self.object:sendEvent('ProjectHarnessCheck',r)
            if r.verb~='theft' and r.verb~='strike' then
                actor:sendEvent('ProjectHarnessApply',{player=self.object,token=scene.token,
                    text=item.text, issued=core.getRealTime()})
            end
        end
    end
end

-- Saved scripts can be reinstated in any order. Keep the serial out of
-- save data and never use a display name as an object identifier.
local function conversation()
    local id = actor.id
    if type(id)~='string' or not id:find('%S') or #id>128 or id:find('%c') then return end
    local last = section:get('serial') or 0
    if type(last)~='number' or last%1~=0 or last<0 or last>=2147483647 then return end
    section:set('serial',last+1)
    return {serial=last+1,instance=id}
end

local function changed(data)
    if scene and data.oldMode=='Dialogue' and not data.newMode then commit() end
    local previous, oldCell, travel = actor, cell, suspended
    clear()
    if data.newMode == 'Travel' and data.oldMode == 'Dialogue' and previous
        and data.arg == previous and ui.modes[#ui.modes-1] == 'Dialogue' then
        actor, cell, suspended = previous, oldCell, true
        return
    end
    if data.newMode ~= 'Dialogue' or ui.getMode() ~= 'Dialogue' then return end
    actor, cell = data.arg, self.cell
    if not actor and data.oldMode == 'Travel' and travel then actor, cell = previous, oldCell end
    if not valid() then return clear() end
    local player = self.object
    local ok, balmora = pcall(route)
    -- Freeze the export for the lifetime of this dialogue. A new answer
    -- must never make MENU invalidate a follow-up that is already in flight.
    local identity=conversation()
    local backlog
    if identity and remember() and eligible() then backlog=book:export(actor,identity.serial) end
    section:set('current', {
        conversation=identity,backlog=backlog,
        observations=identity and witnessing() and records:export(actor,identity.serial) or nil,
        speech=integer(function() return types.NPC.stats.skills.speechcraft(player).modified end),
        personality=integer(function() return types.Actor.stats.attributes.personality(player).modified end),
        reputation=integer(function() return types.NPC.stats.reputation(player).current end, 0),
        disposition=integer(function() return types.NPC.getDisposition(actor,player) end, 50),
        balmora=ok and balmora or false,
    })
    pcall(open)
end

-- Always report the observed outcome, including a partial pickup or a miss.
local function outcome(event,action)
    if type(event)~='table' or type(event.id)~='string' or not history:get(event.id) then return end
    local status=event.status
    local key='interrupted'
    if action=='theft' then
        if status=='taken' and event.executed and event.removed and event.inventoryDelta==1 then key='taken'
        elseif status=='missing' then key='empty'
        elseif status=='ambiguous' then key='ambiguous'
        elseif event.activationRequested then key='uncertain' end
    else
        if status=='hit' or status=='contact' or status=='miss' then key=status
        elseif event.attempted then key='uncertain'
        elseif event.picked then key='held'
        elseif status=='missing' or status=='not_visible' then key='empty'
        elseif status=='unsafe_reach' then key='crowded' end
    end
    widgets.showMessage(core.l10n('ProjectHarness')('outcome_'..key))
end

clear()
return {
    eventHandlers={
        ProjectHarnessContact=function(e) pcall(contact,e) end,
        ProjectHarnessTheftResult=function(e) pcall(pickup,e); outcome(e,'theft') end,
        ProjectHarnessStrikeResult=function(e) outcome(e,'strike') end,
        DialogueResponse=function(d) pcall(response,d) end, ProjectHarnessAvailability=availability, UiModeChanged=function(data)
        if not pcall(changed, data) then clear() end
    end},
    engineHandlers={onLoad=function(data)
        clear()
        lastHit,loaded,lastTheft={},core.getRealTime(),nil
        local saved=remember() and type(data)=='table' and data or nil
        local pair=saved and saved[1]==2 and saved or nil
        book:load(pair and pair[2] or saved)
        records:load(pair and options:get('witnesses')==true and pair[3] or nil)
    end, onSave=function()
        if remember() then
            if options:get('witnesses')==true then return {2,book:save(),records:save()} end
            return book:save()
        end
    end, onFrame=function()
        if sink and not remember() then sink:destroy(); sink=nil end
        if actor and not suspended and ui.getMode() == 'Dialogue' and not valid() then clear() end
    end},
}
