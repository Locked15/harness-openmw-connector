-- Isolated benchmark only. Never include this script in a playable profile.
local core = require('openmw.core')
local start, measured
local frames = {}
local done = false
local function onFrame()
    if done then return end
    local now = core.getRealTime()
    if not start then
        start = now
        local screen = require('openmw.ui').screenSize()
        print(('[HARNESS_BENCH] warmup %dx%d'):format(screen.x, screen.y))
    end
    if now - start < 9 then return end
    if not measured then
        measured = now
        print('[HARNESS_BENCH] measuring')
        return
    end
    frames[#frames+1] = core.getRealFrameDuration() * 1000
    if now - measured < 15 then return end
    done = true
    local duration = now - measured
    table.sort(frames)
    print(('[HARNESS_BENCH] n=%d elapsed=%.3f fps=%.2f p95_ms=%.2f'):format(
        #frames, duration, #frames / duration, frames[math.ceil(0.95 * #frames)]))
    core.quit()
end
return {engineHandlers={onFrame=onFrame}}
