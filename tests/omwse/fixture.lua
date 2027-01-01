-- Only staged into an isolated copy. The host and the game binary are unmodified.
local update, receive = frame, result
local started, ready, sent, delivered
local function trial()
    local t=core.getRealTime()
    started=started or t
    if t-started>38 then print('[EXT_TEST] timeout') core.quit() return end
    update()
    if not active then return end
    if active.target.recordId~='arrille' or I.UI.getMode()~='Dialogue' then
        print('[EXT_TEST] wrong_actor')
        core.quit()
        return
    end
    ready=ready or t
    if not sent and t-ready>0.5 then
        active.text='Как тебя зовут?'
        active.submit=true
        sent=t
        print('[EXT_TEST] inside')
    end
    if delivered and t-delivered>0.7 then
        print('[EXT_TEST] displayed')
        core.quit()
    end
end
local function capture(data)
    receive(data)
    if active and sent and not active.id and data.ok and data.text and #data.text>0
        and active.line.props.text==data.text and I.UI.getMode()=='Dialogue' then
        delivered=core.getRealTime()
        print('[EXT_TEST] received')
    end
end
return {engineHandlers={onFrame=trial,onLoad=close},eventHandlers={OmwseResult=capture}}
