-- Accumulated path length includes jitter against a wall or another actor.
-- Judge progress over a window by net displacement instead.
return function()
    local since,reference,untilTime
    local away=1
    return function(now,pos)
        if untilTime and now<untilTime then return away end
        if not reference or untilTime then
            since,reference,untilTime=now,pos,nil
        elseif now-since>=2 then
            if (pos-reference):length()<65 then
                away,untilTime=-away,now+0.65
                return away
            end
            since,reference=now,pos
        end
    end
end
