-- This VFS file is staged before startup. The test driver replaces it atomically.
local vfs = require('openmw.vfs')
return function()
    local file = vfs.open('branch-step.txt')
    if not file then return '' end
    local cmd = file:read('*a')
    file:close()
    return cmd
end
