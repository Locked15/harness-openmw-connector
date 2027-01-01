-- Measure real poses and static occlusion independently of the connector.
local v = require('openmw.util').vector3
local nearby = require('openmw.nearby')
local wall = { collisionType = nearby.COLLISION_TYPE.World + nearby.COLLISION_TYPE.Door }
local function measure(observer, subject)
    local eye = observer.position + v(0,0,100)
    local goal = subject.position + v(0,0,90)
    local los = not nearby.castRay(eye, goal, wall).hit
    local offset = subject.position - observer.position
    local facing = observer.rotation:apply(v(0,1,0))
    return (subject.position-observer.position):length(), facing:dot(offset:normalize()), los
end

return function(stage, data)
    local valid = true
    for _, role in ipairs({'front','back'}) do
        local observer = data[role]
        for _, name in ipairs({'player','target'}) do
            local subject = data[name]
            local distance, cosine, los = measure(observer, subject)
            print(('[TAVERN] stage=%s role=%s observer=%s subject=%s units=%.2f cos=%.3f los=%s')
                :format(stage,role,observer.id,subject.id,distance,cosine,tostring(los)))
            local facing = role == 'front' and cosine > 0.80 or role == 'back' and cosine < -0.80
            if not (distance > 120 and distance < 440 and facing and los) then valid = false end
        end
    end
    return valid
end
