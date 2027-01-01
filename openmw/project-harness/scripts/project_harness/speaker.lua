-- Scene context and an optional journal owned by the current save.
local self = require('openmw.self')
local types = require('openmw.types')
local ui = require('openmw.interfaces').UI
local storage = require('openmw.storage')
local section = storage.playerSection('ProjectHarnessSpeaker')
section:setLifeTime(storage.LIFE_TIME.GameSession)
local actor, cell, suspended, sink
local journal=require('scripts.project_harness.journal')
local book=journal.new()
local transcript,shown,style,styleKey
local channel=require('scripts.project_harness.field_channel')
local recent=journal.new()
local editor,pending,launch,permit,last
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
    if style then style:destroy(); style,styleKey=nil,nil end
    if transcript then transcript:destroy(); transcript=nil end
    if shown then shown:destroy(); shown=nil end
    if pending then pending=nil; section:set('fieldReply',nil) end
    if permit then permit.widget:destroy(); permit=nil end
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

-- 0.52 sends IDs, not the rendered dialogue. Look up only the engine-selected
-- INFO. On a disposition refusal executeTopic keeps the original topic ID.
local function selectedInfo(topic,id)
    if not topic then return end
    for _,info in ipairs(topic.infos) do
        if info.id==id then return info end
    end
end

-- Only resolve requested public fields. Never evaluate arbitrary globals,
-- action bindings, scripts, or substitutions inside a replacement value.
local function define(key,info)
    if key=='cell' then return self.cell.name end
    local who=key:sub(1,2)=='pc' and self.object or actor
    if key=='name' or key=='pcname' then return types.NPC.record(who).name end
    if key=='race' or key=='pcrace' then return types.NPC.races.records[types.NPC.record(who).race].name end
    if key=='class' or key=='pcclass' then return types.NPC.classes.records[types.NPC.record(who).class].name end
    if key=='faction' then return core.factions.records[types.NPC.record(actor).primaryFaction].name end
    -- Result scripts can change rank or bounty before the event reaches Lua.
    if info.resultScript and info.resultScript~='' then return end
    if key=='pccrimelevel' then return string.format('%d',types.Player.getCrimeLevel(self.object)) end
    if key=='rank' or key=='pcrank' or key=='pcnextrank' or key=='nextpcrank' then
        local faction=types.NPC.record(actor).primaryFaction
        local rank=types.NPC.getFactionRank(key=='rank' and actor or self.object,faction)
        -- Lua ranks start at one. Both player forms use rank one for a nonmember.
        if key=='pcrank' then rank=math.max(1,rank)
        elseif key~='rank' then rank=math.min(10,rank+1) end
        return core.factions.records[faction].ranks[rank].name
    end
end

local function reference(d)
    if type(d.recordId)~='string' or d.recordId=='' or type(d.infoId)~='string' or d.infoId=='' then return end
    local topics=core.dialogue.topic.records
    local topic=topics[d.recordId]
    if not topic then return end
    local info=selectedInfo(topic,d.infoId) or selectedInfo(topics['info refusal'],d.infoId)
    if not info or type(info.text)~='string' or #info.text>8192 then return end
    local safe=true
    local line=info.text:gsub('[%%%^]([a-zA-Z0-9_]+)',function(word)
        local value=define(word:lower(),info)
        if type(value)~='string' or #value>512 or not value:find('%S') or value:find('[%c%%%^@#{}]') then
            safe=false
            return ''
        end
        return value
    end)
    -- Keep literal percentages, but not unresolved or malformed defines.
    if not safe or (line..' '):gsub('%d%%([%s.,;:!?)%-])','%1'):find('[%%%^]') then return end
    -- Match KeywordSearch::getDisplayName: discard only trailing DEL markers
    -- inside explicit links. The actual clickable spans stay with the engine.
    line=line:gsub('@([^@#]*)#',function(label)
        label=label:gsub('\127+$','')
        if not label:find('%S') then safe=false end
        return label
    end):gsub('[\t\r\n]+',' ')
    if safe and #line<=2048 and line:find('%S') and not line:find('[%c@#{}]')
        and not line:find('\194[\128-\159]') then return line end
end

local function response(d)
    if not scene or scene.field or not scene.serial or ui.getMode()~='Dialogue' or not eligible()
        or d.actor~=actor or d.type~='topic' or options:get('rewrite')~=true then return end
    local ok,line=pcall(reference,d)
    -- An empty update retires the pending reference without requesting a rewrite.
    scene.line=scene.line+1
    publish(ok and line or '')
end

-- OMWSE only transports text. OpenMW owns the scrollback, links, choices
-- and window lifetime. Never fall back to a HUD message after a late reply.
local function activeView(view)
    return view==scene and ui.getMode()=='Dialogue' and eligible()
        and actor.id==view.instance and actor.recordId==view.record
end

-- Presentation flags never enter the prompt, save history, or action wire.
local function syncStyle(view)
    local key
    if view and view.serial and not view.field and activeView(view) then
        local show=options:get('explicit_topic')==true
        local italic=options:get('italic_player')==true
        key=string.format('OMWSE_Style_v1_%d_%d%d',view.serial,show and 1 or 0,italic and 1 or 0)
    end
    if key==styleKey then return end
    if style then style:destroy(); style=nil end
    styleKey=nil
    if key then
        style=widgets.create{
            type=widgets.TYPE.Widget,layer='Windows',name=key,
            props={visible=false,ignorePointerEvents=true},
        }
        styleKey=key
    end
end

local function enqueueLine(view,wire)
    if not activeView(view) or view.queued then return end
    local entry=journal.line(wire,view.question,view.latest)
    if not entry then return end
    if entry.role=='r' and (not options:get('rewrite') or view.line<=view.question.line) then return end
    entry.line=view.line
    entry.received=core.getRealTime()
    view.queued=entry
end

local function displayLine(view)
    local entry=view.queued
    view.queued=nil
    if not activeView(view) or core.getRealTime()-entry.received>=1 or entry.line~=view.line then return end
    if entry.role=='r' and options:get('rewrite')~=true then return end
    local player=entry.role=='q'
    -- The speaker is already in the caption of the conversation window.
    -- WindowManager::messageBox expands MyGUI tags even in dialogue mode.
    local caption=entry.text:gsub('#','')
    if not caption:find('%S') then return end
    widgets.showMessage(caption,{showInDialogue=true})
    if player then
        view.question=entry
    else
        if remember() then book:append(actor,entry.id..' '..view.question.hex..' '..entry.hex) end
        view.question=nil
    end
    view.latest=entry.id
    if shown then shown:destroy() end
    shown=widgets.create{
        type=widgets.TYPE.Widget,layer='Windows',
        name=string.format('OMWSE_Shown_v1_%d_%s_%s',view.serial,entry.id,entry.role),
        props={visible=false,ignorePointerEvents=true},
    }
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
    if view.serial then
        view.instance,view.record=snap.conversation.instance,actor.recordId
        syncStyle(view)
        transcript=widgets.create{
            type=widgets.TYPE.TextEdit,layer='Windows',
            name=string.format('OMWSE_History_v1_%d',view.serial),
            props={visible=false,ignorePointerEvents=true},
            events={textChanged=async:callback(function(text) enqueueLine(view,text) end)},
        }
    end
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
        if scene.field then
            if not pending or pending.ready or ui.getMode() or pending.actor~=actor then return end
            local name=types.NPC.record(actor).name
            if type(name)~='string' or not name:find('%S') or name:find('[%c#]') or #name>512 then return end
            pending.name,pending.ready=name,true
            snapshot.field={actor=name,query=pending.query}
        end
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
            if scene.field then r.fieldSerial=scene.serial end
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

local function describe(identity,field)
    local player = self.object
    local ok, balmora = pcall(route)
    -- Freeze the export for the lifetime of this dialogue. A new answer
    -- must never make MENU invalidate a follow-up that is already in flight.
    local backlog
    if identity and remember() and eligible() then backlog=book:export(actor,identity.serial) end
    if field and not remember() then backlog=recent:export(actor,identity.serial) end
    section:set('current', {
        conversation=identity,backlog=backlog,
        observations=identity and witnessing() and records:export(actor,identity.serial) or nil,
        speech=integer(function() return types.NPC.stats.skills.speechcraft(player).modified end),
        personality=integer(function() return types.Actor.stats.attributes.personality(player).modified end),
        reputation=integer(function() return types.NPC.stats.reputation(player).current end, 0),
        disposition=integer(function() return types.NPC.getDisposition(actor,player) end, 50),
        balmora=ok and balmora or false,
    })
end

local function enabled()
    return options:get('enabled')==true and options:get('field_enabled')==true
end

local function notice(key)
    widgets.showMessage(core.l10n('ProjectHarness')(key))
end

local function aiming(npc)
    local ray=require('openmw.camera').getFocusRay()
    return not ui.getMode() and not core.isWorldPaused() and self:isActive()
        and checks.pair(npc,self.object,220) and ray and ray.hitObject==npc
end

local function deliver(text,npc)
    if not enabled() or pending or launch or scene or not aiming(npc) then return end
    actor,cell=npc,self.cell
    local id=conversation()
    if not id then clear(); return notice('field_unavailable') end
    local now=core.getRealTime()
    if not last or last.actor~=actor or last.cell~=cell or last.untilTime<=now or remember() then
        recent:load(nil)
        last=nil
    end
    sequence=sequence+1
    scene={token=sequence,items={},serial=id.serial,field=true}
    pending={actor=actor,cell=cell,instance=id.instance,record=actor.recordId,query=text,
        serial=id.serial,deadline=now+7.5,action=text:sub(1,1)=='[',save=remember()}
    section:set('fieldReply',nil)
    describe(id,true)
    if pending.action then
        self.object:sendEvent('ProjectHarnessFieldBind',{actor=actor,serial=id.serial,issued=now})
    end
    actor:sendEvent('ProjectHarnessProbe',{player=self.object,token=scene.token})
end

local function canOffer(p,kind)
    local npc=p.actor
    if not enabled() or not aiming(npc) or self.cell~=p.cell or npc.id~=p.instance
        or npc.recordId~=p.record or self.controls.sneak or not types.Actor.canMove(self.object)
        or types.Actor.getStance(self.object)~=types.Actor.STANCE.Nothing then return false end
    local services=types.NPC.record(npc).servicesOffered
    return (kind=='barter' and services.Barter) or (kind=='travel' and services.Travel)
end

local function confirm(p,r)
    local deadline=core.getRealTime()+15
    local function yes()
        if core.getRealTime()>=deadline or scene or launch or not canOffer(p,r.offer) then
            return notice('field_unavailable')
        end
        launch={actor=p.actor,cell=p.cell,instance=p.instance,record=p.record,
            id=r.id,kind=r.offer,deadline=core.getRealTime()+2}
        p.actor:activateBy(self)
    end
    if p.action or not canOffer(p,r.offer) or not editor.confirm(p.actor,r.text,yes) then
        notice('field_unavailable')
    end
end

local function updateField()
    local p,now=pending,core.getRealTime()
    if now>=p.deadline then clear(); return notice('field_timeout') end
    if not enabled() or not eligible() or not aiming(p.actor) or actor~=p.actor
        or cell~=p.cell or actor.id~=p.instance or actor.recordId~=p.record or p.save~=remember() then
        clear(); return notice('field_lost')
    end
    if not p.ready then return end
    local frame=section:getCopy('fieldReply')
    if not frame then return end
    local r=channel.reply(frame,p.serial,p.instance)
    if not r or history:get(r.id) then clear(); return notice('field_unavailable') end
    history:set(r.id,true)
    if r.offer then clear(); return confirm(p,r) end
    if r.payload~='' then
        local check=checks.parse(r.payload)
        if not check or check.id~=r.id or p.action~=(check.verb=='strike' or check.verb=='theft') then
            clear(); return notice('field_unavailable')
        end
        scene.items[1]={text=r.payload,time=now}
    end
    widgets.showMessage(p.action and r.text or (p.name..' — '..r.text))
    if r.payload=='' and not p.action then
        local target=p.save and book or recent
        target:append(actor,channel.journal(p.query,r))
        if not p.save then last={actor=actor,cell=cell,untilTime=now+60} end
    end
    commit()
    clear()
end

local function keyPress(key)
    local keys=require('openmw.input').KEY
    if pending or launch then
        if key.code==keys.Escape then launch=nil; clear()
        elseif key.code==keys.H then notice('field_pending') end
        return
    end
    if not enabled() or (key.code~=keys.H and not (editor and editor.isOpen())) then return end
    if not editor then
        editor=require('scripts.project_harness.field_editor')
        editor.init(deliver)
    end
    editor.onKeyPress(key)
end

local function fieldFrame()
    if editor and editor.isOpen() then
        editor.onFrame(not enabled())
    end
    if last and (last.untilTime<=core.getRealTime() or self.cell~=last.cell or not enabled()) then
        recent:load(nil); last=nil
    end
    if launch and (not enabled() or core.getRealTime()>=launch.deadline or self.cell~=launch.cell) then
        launch=nil; notice('field_unavailable')
    end
    if permit and (not enabled() or core.getRealTime()>=permit.deadline) then
        permit.widget:destroy(); permit=nil
    end
    if pending then updateField() end
end

local function abortField()
    launch=nil
    if pending then clear() end
    if editor then editor.close() end
    notice('field_unavailable')
end

local function changed(data)
    if editor and editor.isOpen() then editor.onModeChanged(data) end
    local intent=launch
    launch=nil
    if scene and not scene.field and data.oldMode=='Dialogue' and not data.newMode then commit() end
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
    recent:load(nil); last=nil
    local id=conversation()
    describe(id,false)
    if not pcall(open) or not scene then return end
    if intent and id and not data.oldMode and core.getRealTime()<intent.deadline and enabled()
        and actor==intent.actor and cell==intent.cell and actor.id==intent.instance
        and actor.recordId==intent.record then
        permit={deadline=intent.deadline,widget=widgets.create{
            type=widgets.TYPE.Widget,layer='Windows',
            name=string.format('OMWSE_Permit_v1_%s_%d_%s',intent.id,id.serial,intent.kind),
            props={visible=false,ignorePointerEvents=true},
        }}
    end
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
    engineHandlers={onKeyPress=function(key)
        if not pcall(keyPress,key) then abortField() end
    end, onLoad=function(data)
        launch,last=nil,nil
        recent:load(nil)
        if editor then editor.onLoad() end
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
        if (editor or pending or launch or permit) and not pcall(fieldFrame) then abortField() end
        if style or transcript then syncStyle(scene) end
        if scene and scene.queued then pcall(displayLine,scene) end
        if sink and not remember() then sink:destroy(); sink=nil end
        if actor and not suspended and ui.getMode() == 'Dialogue' and not valid() then clear() end
    end},
}
