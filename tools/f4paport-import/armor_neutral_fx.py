"""Fail-closed inspection for optional neutral rendering of four effect donors.

This describes only authored plain geometry, not the visual effect, and only as
a separately reviewed option. It never returns an alternative armor model.
"""
from hashlib import sha256

FX = {
    "DLCNukaWorld.esm:00DC29": (
        "cc193d40bc7503fd31ac0d98254801c05d508b749167d53c8c90f73927ecf7b6",
        {"ScreenGlowEffect:0":(130,128), "ScreenGlowEffect:1":(48,16)},
    ),
    "DLCRobot.esm:00C576": (
        "9ced85561fceb0b7d600381a0b7340b2fce4bfa6ae609db8724cebe18460078d",
        {"Telsa_Left_ArmFX:0":(867,1350)},
    ),
    "DLCRobot.esm:00C57A": (
        "7bc02c9d1b175d9d9547fe95017f0792da5647b1ca548c1cea25b1124116ae01",
        {"Telsa_Right_ArmFX:0":(878,1354)},
    ),
    "DLCRobot.esm:00C57B": (
        "852b1d1e2565e87bab930f72fe1faf5fbb3bf83b1292b3a764714bfad0f3516b",
        {"Tesla_TorsoFX:0":(384,480)},
    ),
}


def inspect_local(key, source_path, nif):
    """Inspect a source NIF already extracted into the same private scratch job."""
    if key not in FX:
        raise ValueError("No verified optional neutral plan for this source")
    expected_digest, expected_shapes = FX[key]
    wire = source_path.read_bytes()
    if sha256(wire).hexdigest() != expected_digest:
        raise ValueError("Unexpected local source mesh for neutral plan")
    selected, omitted = [], {}
    names = set()
    with nif.NifFile(str(source_path)) as model:
        if model.game != "FO4":
            raise ValueError("Expected original Fallout 4 mesh")
        for shape in model.shapes:
            name = shape.name
            if name in names:
                raise ValueError("Duplicate source draw")
            names.add(name)
            shader = shape.shader.blockname
            if shader == "BSEffectShaderProperty":
                expected=expected_shapes.get(name)
                if not expected or (len(shape.verts),len(shape.tris)) != expected:
                    raise ValueError("Unverified source effect surface")
                omitted[name] = expected
            else:
                if name in expected_shapes or shader != "BSLightingShaderProperty" or not shape.bone_names:
                    raise ValueError("Unverified retained armor surface")
                selected.append(name)
    if omitted != expected_shapes or not selected:
        raise ValueError("An original plate or expected effect surface is missing")
    return dict(static_draws=selected,effect_draws_omitted=sorted(omitted),preflight_only=True)
