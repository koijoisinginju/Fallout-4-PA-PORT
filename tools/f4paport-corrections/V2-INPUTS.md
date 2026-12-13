# Original pilot inputs and sample clocks

`v2_inputs.py` reads only the listed original NIF and texture entries from both
installed games and verifies the native Human and furniture HKX phase clocks.
It is a development input generator, not the player's Prepare command. It does
not create an installable mod, regenerate the final Courier body, or export the
hand-authored transitions. Its generated files are game assets and must stay
out of this repository and any release archive.

Use Blender 5.3, the staged PyNifly 30.3.0 converter and a built fnvtool:

```powershell
& $blender --background --factory-startup --disable-autoexec --python-exit-code 2 `
    --python tools/f4paport-corrections/v2_inputs.py -- `
    --importer tools/f4paport-import --fo4 $fo4Data --fnv $fnvData `
    --fnvtool $fnvtool --addon $pyNifly --output $newLocalOutput
```

Set those variables to your own paths. Point the game variables at the
respective Data directories, and output at a new path under an existing local
folder outside both games and all Git worktrees. The output includes a
component manifest and exact archive provenance, not a readiness marker.

At the reference's 30 fps, the 252 native Human entry samples map to scene
frames 1–252. The 106 native Human exit samples map to 460–565 and hold the
last sample through 580. The furniture exit supplies all 121 samples.
This mapping describes donor interpolation and hold only; it does not tell
the game when to switch rigs or apply the saved Courier animation.
