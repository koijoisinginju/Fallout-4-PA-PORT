//! Dormant owner-side source presentation adapter. This never queues visuals or alters furniture.
use super::{f4paport_head_ecs::{Clock,ReadPhase},
    f4paport_source_presenter_rules::{self as guard,Owner,Slot},
    f4paport_source_worn_dynamic::{NativeReadback,Presentation},
    f4paport_worn_clock_rules::{Identity,Joint,WIDTH}};
use bevy::{camera::visibility::RenderLayers,math::{Affine3A,Mat4},prelude::*};
use fnv_install::fo4_port::source_contract::Candidate;
use nvf_assets::NifMaterial;

struct Scope {
    cohort:[u8;32],
    basis:Affine3A,
    enabled:bool,
    presenter_registered:bool,
}
impl Scope {
    fn id(s:&str)->Option<[u8;32]>{
        if s.len()!=64 || !s.is_ascii(){return None;}
        let mut a=[0;32];
        for (i,b) in a.iter_mut().enumerate(){*b=u8::from_str_radix(s.get(i*2..i*2+2)?,16).ok()?;}
        (a!=[0;32]).then_some(a)
    }
}
pub(super) struct SourcePresenter(Scope);
impl SourcePresenter {
    /// Accepted parser Candidate already includes current selected request,
    /// source-only schema, and same-cohort hashes; no legacy/loose lookups.
    /// This factory creates no active guard and offers no environment override.
    pub(super) fn preflight(a:&Candidate,basis:Affine3A)->Result<Self,String>{
        let cohort=Scope::id(&a.manifest_digest).ok_or("missing current source cohort")?;
        if a.fitted_spawn_inputs().input_cohort!=a.manifest_digest || !Mat4::from(basis).is_finite()
            || (basis.matrix3.determinant()-1.).abs()>2e-5 {
            return Err("source presenter has inconsistent manifest or carrier basis".into());
        }
        Ok(Self(Scope{cohort,basis,enabled:false,presenter_registered:false}))
    }

    // Runs only at the source candidate's post-propagation/readback seam. A
    // compiled disabled candidate has no presenter registered and cannot get
    // through this gate, even with an already populated PreparedOnScreen.
    #[allow(dead_code,clippy::too_many_arguments)]
    pub(super) fn observe_after_propagate(&self, observer:&mut ReadPhase, staged:&PreparedOnScreen,
        player_root:Entity, uses:&crate::furniture::PlayerUse,
        frames:&Query<(Entity,&crate::object_anims::GroupRig,&GlobalTransform)>,
        visible:&Query<(&Visibility,Option<&RenderLayers>)>, meshes:&Assets<Mesh>) -> Result<(), &'static str> {
        let fail=|observer:&mut ReadPhase,why:&'static str| {observer.invalidate(why);Err(why)};
        let tick=observer.tick();
        let epoch=u64::from(tick)+1;
        if !guard::genuine_scope(self.0.enabled,self.0.presenter_registered,self.0.cohort,staged.cohort,staged.epoch,epoch)
            || player_root!=staged.actor || staged.actual_frame_id==0 {
            return fail(observer,"inactive/stale/different source presenter");
        }
        observer.watch(Some(player_root));
        let mut possible=frames.iter().filter(|(_,g,_)|
            g.form_id==staged.actual_frame_id && crate::fo4_port::is_t45_frame(g.source()));
        let Some((carrier,_,mechanical))=possible.next() else{return fail(observer,"no real mechanical source frame");};
        if carrier!=staged.carrier || possible.next().is_some(){
            return fail(observer,"missing unique matching mechanical source frame");
        }
        let visible_here=|e|visible.get(e).is_ok_and(|(v,l)|super::f4paport_head_ecs::camera_draws(v,l));
        let hidden=|e|visible.get(e).map_or(true,|(v,_)|*v==Visibility::Hidden);
        let phase=if staged.native.is_some(){Owner::Worn}else{Owner::Exit};
        if !guard::complete_group(phase,staged.split_pipboy_left,staged.body.iter().map(|d|(d.slot,d.entity.to_bits()))) ||
            staged.body.iter().any(|d|!visible_here(d.entity) || meshes.get(&d.mesh).is_none()
                || !observer.source_body_is_exact(player_root,d.entity,&d.mesh,&d.material,&hidden)) {
            return fail(observer,"incomplete, hidden, duplicate or mismatched source draw group");
        }
        let identity=|serial|Identity{cohort:staged.cohort,ref_id:staged.actual_frame_id,actor:staged.actor.to_bits(),
            carrier:staged.carrier.to_bits(),tick:staged.epoch,serial};
        let qualified = if let Some(native)=&staged.native {
            let Some((serial,before,after))=uses.f4pa_observed_native_settle(staged.actual_frame_id,tick) else {
                return fail(observer,"source owner has no real settled furniture clock");
            };
            if serial!=staged.serial ||
                !guard::distinct64(&native.joints.map(Entity::to_bits),&staged.body.iter().map(|x|x.entity.to_bits()).collect::<Vec<_>>()) {
                return fail(observer,"stale source native owner or invalid joint roster");
            }
            let to_model=(mechanical.affine()*self.0.basis).inverse();
            if !Mat4::from(to_model).is_finite(){return fail(observer,"bad current physical carrier transform");}
            let posed=native.joints.iter().map(|&e|observer.source_node_in_actor(player_root,e)
                .map(|g|Mat4::from(to_model*g))).collect::<Option<Vec<_>>>().and_then(|a|a.try_into().ok());
            let Some(presented):Option<[Mat4;WIDTH]>=posed else{return fail(observer,"unpropagated or foreign source skeleton");};
            let input=Presentation::Worn{read:NativeReadback{identity:identity(serial),source_native:true,
                    chosen:&native.selected,presented:&presented},before,after};
            observer.observe(player_root,carrier,staged.actual_frame_id,mechanical,self.0.basis,
                Some(Clock::Worn{serial,before,after}),false,Some(&input),visible_here,hidden)
        } else {
            let Some((serial,elapsed))=uses.f4pa_observed_exit_clock(staged.actual_frame_id,tick) else {
                return fail(observer,"source exit has no actual GettingOff presentation");
            };
            if serial!=staged.serial || elapsed.to_bits()!=0.0f32.to_bits(){
                return fail(observer,"source first GettingOff frame not actually presented");
            }
            let input=Presentation::Exit{identity:identity(serial),source_transition:true,elapsed};
            observer.observe(player_root,carrier,staged.actual_frame_id,mechanical,self.0.basis,
                Some(Clock::GettingOff{serial,elapsed}),false,Some(&input),visible_here,hidden)
        };
        qualified.then_some(()).ok_or("source face clock/owner proof was rejected")
    }
}

/// The source-only rendering transaction would hand these actual ECS IDs and
/// chosen dynamic scene-space joints to post-propagation readback. The earlier
/// hidden f253 witness cannot make this marked source presentation.
#[allow(dead_code)]
pub(super) struct PreparedOnScreen {
    pub cohort:[u8;32],
    pub epoch:u64,
    pub actual_frame_id:u32,
    pub carrier:Entity,
    pub actor:Entity,
    pub serial:u32,
    pub body:Vec<PinnedBody>,
    // Derived from the validated actual left-hand spread on the transition rig.
    // A split Pip-Boy glove is still only one logical hand.
    pub split_pipboy_left:bool,
    pub native:Option<ChosenNative>,
}
pub(super) struct PinnedBody{
    pub slot:Slot,
    pub entity:Entity,
    pub mesh:Handle<Mesh>,
    pub material:Handle<NifMaterial>,
}
pub(super) struct ChosenNative{
    pub joints:[Entity;WIDTH],
    pub selected:[Joint;WIDTH],
}
