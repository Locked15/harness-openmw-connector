-- Appended only to the fixture copy of the editor. Exercise real H / Enter / Y handlers.
local step, when, mode
local update = editor.onFrame
function editor.test(data)
    if step then return end
    mode,step,when=data.mode,1,core.getRealTime()+0.2
end
function editor.onFrame()
    update()
    local now=core.getRealTime()
    if not step or now<when then return end
    if step==1 then
        editor.onKeyPress({code=input.KEY.H})
        assert(current and current.panel,'editor did not open')
        print('[HARNESS_FREE] opened')
    elseif step==2 then
        assert(I.UI.getMode()=='Interface' and current,'editor closed')
        current.text=mode=='pickup' and '[беру стакан]' or 'Аррилл, продай мне вяленое мясо скриба.'
        editor.onKeyPress({code=input.KEY.Enter})
        print('[HARNESS_FREE] submitted')
    elseif step==3 and mode=='pickup' then
        assert(current and current.confirming and current.pickup,'missing confirmation')
        editor.onKeyPress({code=input.KEY.Y})
        print('[HARNESS_FREE] confirmed')
    end
    step,when=step+1,now+0.35
end
return editor
