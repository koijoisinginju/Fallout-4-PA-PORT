"""Stock moving-brace guides for a Courier exit preview.

All target transforms come from the installed furniture opening animation.
The phase envelope is an authored pause/release, not an oracle delta.
"""
from mathutils import Quaternion, Vector


def _ease(t):
    t=max(0.,min(1.,t))
    return t**3*(10.+t*(-15.+6.*t))


def release_weight(sample):
    # Sample zero is scene frame 460. Keep both handoff endpoints untouched.
    return _ease(sample/6.)*_ease((34.-sample)/6.)


def guide(stock, opening, rest, furniture):
    """Return a solve_arms callback preserving wrist rotation, height and grip.

    Along the withdrawal axis follow the moving guard rather than entering it;
    across the sleeve follow the slower inner forearm rail. Recompute both from
    the original assets for each sample instead of storing fitted world positions.
    """
    if not stock or len(stock)!=len(opening):
        raise ValueError("The human and furniture exit clocks do not match")
    lateral=rest["Bip01 L Thigh"].translation-rest["Bip01 R Thigh"].translation
    lateral.z=0.
    if lateral.length<1.e-6:
        raise ValueError("No horizontal rest pelvis axis")
    lateral.normalize()
    longitudinal=Vector((0.,0.,1.)).cross(lateral).normalized()

    anchors={}
    names={n.casefold() for n in furniture["skin_to_bone"]}
    for side in ("L","R"):
        prefix=side.lower()+"arm_forearm"
        rail=prefix+"1"
        # The left wrist follows the inner sleeve rail on both axes.
        # Its outer guard opens away earlier than the right guard and made
        # the left slide rearward when the right-side strategy was mirrored.
        guard=prefix+"_armor" if side=="R" else rail
        if not {rail,guard}<=names or any(
                n not in row for row in opening for n in (rail,guard)):
            raise ValueError(f"Stock opening lacks a skin-bound {side} forearm guide")
        wrist=stock[0]["Bip01 "+side+" Hand"].translation
        anchors[side]=(rail,guard,opening[0][rail].inverted()@wrist,
                       opening[0][guard].inverted()@wrist)

    def preferred(side,sample,donor):
        w=release_weight(sample)
        if not w or side not in anchors:
            return donor, Quaternion()
        wrist=stock[sample]["Bip01 "+side+" Hand"].translation
        rail,guard,rail_point,guard_point=anchors[side]
        anim=opening[sample]
        advance=(anim[guard]@guard_point-wrist).dot(longitudinal)
        follow=(anim[rail]@rail_point-wrist).dot(lateral)
        if side!="R" or not 30.<sample<33.:
            # Preserve exact accumulation outside the rail crossing, and on
            # the separate left withdrawal path.
            return wrist+w*(longitudinal*advance+lateral*follow), Quaternion()
        # Release the outer guard normally. The right wrist follows the
        # inner rail only while its rotating edge is closest to the hand.
        contact=_ease(sample-30.)*_ease(33.-sample)
        across=w+contact*(_ease((34.-sample)/12.)-w)
        return wrist+w*longitudinal*advance+across*lateral*follow, Quaternion()

    return preferred

