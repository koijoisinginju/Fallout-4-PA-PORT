# Procedural v2 Courier correction components

## Worn pilot elbows

The elbow adapter regenerates the elbow fillet in the approved worn-Courier animation. Only the correction algorithm is distributed; no mesh, animation, sampled transforms, or vertex table is an input bundled here. The source is the project-authored local mesh smoothing and contact guard. It must be run on the corresponding pilot and armor data regenerated on the player's machine.

### Inputs and output

- The original skinned worn-pilot body in normalized Fallout 4 rig units, with the original imported topology, linear skin weights, and pivots for both elbows.
- The regenerated worn motion and its frame mapping. The reference takes seven settled samples from frames 253–459.
- The original inner mechanical frame, left/right arm exterior pieces, and torso exterior on the same timeline. The default local guard uses quarter frames from 399 to 406; also run broader clearance verification on the regenerated clip and target runtime.
- The original bind and corresponding samples must already match the approved setup. This tool does not author entry/exit motion, rebuild the worn pilot, or fit a different rig.

The adapter welds duplicate bind positions for the local smoothing solve without welding or modifying the actual mesh. It selects elbows by rest-pose distance and original arm weights, smooths each posed sample with anchors, transforms the displacement back to bind space, takes the median, and attenuates only vertices that would introduce new collision pairs. Because the result is a bind-space delta, the engine or exporter must apply it before linear skinning with the same fade timing; a KF-only animation export does not carry it.

`blender_elbow.build_delta(scene, view_layer, body, armature, colliders)` returns the delta and compact diagnostics. Supply colliders as the ordered tuple (mechanical frame, left arm plate, right arm plate, torso plate). `install_shape_key(body, delta)` is a Blender-side adapter for a working copy, not a runtime exporter. Its defaults fade in at 252.5–259 and out at 453–459.5; map those frames to runtime clip time rather than using frame indices directly.

## Late-entry hands and exit head

`transition.py` includes two independent parts of the approved mesh correction:

- `entry_forearm_mask(arm_bind, mirrored_palm_bind, forearm_weights)` computes the wrist seam/taper from the player's regenerated FNV bind and original skin weights. Call separately for each side. `entry_palm_delta(frame, side, mask)` supplies the per-vertex forearm delta and rigid hand translation at frames 233–251. Sum the two forearm arrays before applying. This is the late entry offset for both hands; it does not replace finger poses or the other entry corrections.
- `exit_head_delta(frame, head, triangles, facial_parts)` computes the accepted rear collar clearance behavior around frames 486–498 and 507–517. Supply the evaluated, uncorrected head and all attached mouth, eye, teeth and tongue meshes in the same normalized space. The neck border is inferred from local topology and stays still. It is not the entry/worn/exit head exchange logic.

These functions use fixed project-authored fit parameters, no game meshes or sampled pose dumps. Their outputs are mesh changes; apply them to regenerated pose geometry before export or implement the equivalent runtime deformation. Derive real clip time from the asset timeline. Keep all generated arrays local. Do not substitute these partial corrections for a complete regenerated transition.

## Exit left shoulder

`shoulder.shoulder_delta(samples, body, metals)` evaluates the original two split torso/arm meshes, the left outer arm plate and mechanical frame in the normalized transition space. The caller supplies each scene sample (all visible pilot and armor objects) for integer and half frames 469–490. The geometric/visibility solver samples actual solid intersections and smooths any correction over mesh edges, seam matches and neighboring frames. It derives the local early clearance guard from new visibility witnesses, not a stored vertex index. It returns one correction stream per edited body mesh. Frames 477–478 are in the corrected interval. Stop when the body topology changes or the reported contact cannot be reproduced. Recheck the regenerated result against the actual armor before releasing.

## Tests

Run `python -B test_elbow.py` from this directory with NumPy installed, and run `python -B test_transition.py`, or use the Python/NumPy bundled with Blender 5.3. Run the shoulder tests using `blender --background --factory-startup --python-exit-code 2 --python test_shoulder.py`. All tests here use synthetic geometry only. This component alone does not make a complete Prepare package.
