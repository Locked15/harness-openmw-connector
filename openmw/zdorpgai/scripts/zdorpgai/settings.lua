-- Project Harness. The checkbox belongs to the player profile, not to a save.
local settings = require('openmw.interfaces').Settings

settings.registerPage({
    key = 'Harness',
    l10n = 'zdorpgai',
    name = 'harnessPage',
    description = 'harnessDescription',
})

settings.registerGroup({
    key = 'SettingsHarnessVoice',
    page = 'Harness',
    l10n = 'zdorpgai',
    name = 'voiceGroup',
    permanentStorage = true,
    order = 0,
    settings = {
        {
            key = 'speechEnabled',
            renderer = 'checkbox',
            name = 'speechEnabled',
            description = 'speechEnabledDescription',
            default = true,
        },
    },
})
