//! Normal (non-test) engine-side admission for the explicitly requested source mode.
//! The constructor verifies stock source identity and decodes the head track;
//! independent live face/pilot registration and collision acceptance are not installed.
use std::path::Path;
use bevy::{math::{Affine3A,Mat4,Vec3},prelude::{GlobalTransform,Quat}};
use super::f4paport_head_source_qa::AffineRows;

fn matrix(r:AffineRows)->Mat4{
    let [a,b,c]=r.0;
    Mat4::from_cols_array_2d(&[a,b,c,[0.,0.,0.,1.]]).transpose()
}
pub(super) fn xyz_quat(v:[f32;7])->Mat4{
    Mat4::from_rotation_translation(Quat::from_xyzw(v[3],v[4],v[5],v[6]).normalize(),Vec3::new(v[0],v[1],v[2]))
}
struct NativeHeadAttachment {
    local:Mat4, model_z:f32, relative_guides:[Mat4;5],
}
impl NativeHeadAttachment {
    fn head(&self,native:Mat4)->Option<Mat4>{
        if !native.is_finite() || (native.determinant()-1.).abs()>0.00002 {return None;}
        let mut out=native*self.local;
        out.w_axis.z+=self.model_z;
        out.is_finite().then_some(out)
    }
    // Every guide is derived from the exact same unblended source head:
    // preserve one head's native FaceGen/eye/oral layout, not baked proxy draws.
    fn targets(&self,native:Mat4)->Option<[Mat4;6]>{
        let face=self.head(native)?;
        let m=std::array::from_fn(|i|if i==0{face}else{face*self.relative_guides[i-1]});
        m.iter().all(|m|m.is_finite() && m.determinant()>1e-8).then_some(m)
    }
    fn verify(a:&Candidate,track:&InhibitedProxyTrack)->Result<Option<Self>,String>{
        let Some(recipe)=a.continuous_source_head() else{return Ok(None);};
        let f=track.row(259.,Owner::Worn).map_err(|_|"missing unblended source head anchor")?;
        let native=a.fitted_spawn_inputs().startup_pose(259).and_then(|mut p|p.nth(13)).map(xyz_quat)
            .ok_or("missing unblended f259 native Head")?;
        let target=matrix(f.rigid);
        let this=Self{local:matrix(AffineRows(recipe.local_rigid)),model_z:recipe.model_z,
            relative_guides:f.joints.map(|m|target.inverse()*matrix(m))};
        let reopened=this.head(native).ok_or("nonfinite continuous source Head")?;
        if reopened.to_cols_array().iter().zip(target.to_cols_array()).any(|(x,y)|(x-y).abs()>=0.00012) {
            return Err("continuous source Head fails exact authored f259 comparison".into());
        }
        Ok(Some(this))
    }
}
use fnv_install::fo4_port::source_contract::Candidate;
use super::{f4paport_head_source_qa::{InhibitedProxyTrack,Owner,Row,WireEvidence,JOINTS,STOCK_HEAD_NIF_SHA},
    f4paport_worn_native_exit_qa::{NativeCapture,NativeFace,ExitBridge,ExitEdge,Error}};
use super::f4paport_source_worn_dynamic::SourceWorn;
pub(super) struct SourcePhaseRuntime {
    pub(super) dynamic:SourceWorn,
    track:InhibitedProxyTrack,
    native:NativeCapture,
    head_mount:Option<NativeHeadAttachment>,
}
impl SourcePhaseRuntime {
    fn from_verified_package(a:&Candidate,fnv:&Path)->Result<Self,String>{
        // Restrict source proof to the named archive, not loose mods or any
        // generated/preset FaceGen. Preserves installed game content read-only.
        let stock=fnv_vfs::Vfs::open(fnv,&["Fallout - Meshes.bsa".into()])
            .map_err(|_|"source FNV mesh archive could not be opened".to_owned())?;
        let raw=stock.read_archived("meshes/characters/head/headhuman.nif")
            .and_then(Result::ok).filter(|x|x.len()<=384<<10)
            .ok_or_else(||"source original HeadMale NIF was not verified in FNV archive".to_owned())?;
        let sha=fnv_util::sha256::hex(&raw);
        if sha!=STOCK_HEAD_NIF_SHA || a.expected_stock_head!=sha{
            return Err("source original head identity differs; preserve player FaceGen".into());
        }
        let roles=["rigid_face",JOINTS[0],JOINTS[1],JOINTS[2],JOINTS[3],JOINTS[4]];
        let track=InhibitedProxyTrack::decode_source(&a.head_wire,&WireEvidence{
            actual_wire_digest:&a.head_wire_digest,expected_wire_digest:&a.head_wire_digest,
            actual_verified_proof_digest:&a.manifest_digest,expected_proof_digest:&a.manifest_digest,
            verified_stock_nif_digest:&sha,verified_slot_order:&roles,
        }).map_err(|e|format!("source weighted head format rejected: {e}"))?;
        // Reject mismatched Head guides rather than silently dropping an authored difference.
        // Check in model units before actor/world translation and before quaternion interpolation.
        if track.rows().iter().any(|r|matrix(r.rigid).to_cols_array().iter()
            .zip(matrix(r.joints[3]).to_cols_array()).any(|(&a,b)| !(a-b).abs().is_finite() || (a-b).abs()>0.0001)) {
            return Err("source head and rigid targets disagree".into());
        }
        let head_mount=NativeHeadAttachment::verify(a,&track)?;
        Ok(Self{track,native:NativeCapture::default(),dynamic:SourceWorn::from_verified_package(a)?,head_mount})
    }
    #[allow(dead_code)]
    pub(super) fn stage_selected_worn(&self,a:&Candidate,pose:&crate::t45_wear::PosePair,
        actor:&GlobalTransform,mechanical:&GlobalTransform,basis:Affine3A)->Option<([bevy::mesh::Mesh;2],[Mat4;6])> {
        let palette=self.dynamic.selected_owner_palette(pose).ok()?;
        let mesh=super::f4paport_source_raider_draw::closed_meshes(a,&palette,actor,mechanical,basis)?;
        let head=self.head_mount.as_ref()?.targets(palette[13]?)?;
        // Like the body, convert frame/model space into the actual actor's
        // local space exactly once. The phase renderer must not reapply it.
        let actor_world=actor.affine();
        if !actor_world.is_finite() || actor_world.matrix3.determinant()<=1e-7 {return None;}
        let from_model=Mat4::from(actor_world.inverse()*mechanical.affine()*basis);
        if !from_model.is_finite() || from_model.determinant()<=1e-7 {return None;}
        let head=head.map(|x|from_model*x);
        if head.iter().any(|x|!x.is_finite() || x.determinant()<=1e-7){return None;}
        Some((mesh,head))
    }
    pub(super) fn stage_close_anchor(&self,a:&Candidate,actor:&GlobalTransform,mechanical:&GlobalTransform,
        basis:Affine3A)->Option<([bevy::mesh::Mesh;2],[Mat4;6])>{
        let palette=a.fitted_spawn_inputs().startup_pose(253)?.map(xyz_quat).map(Some)
            .collect::<Vec<_>>().try_into().ok()?;
        let body=super::f4paport_source_raider_draw::closed_meshes(a,&palette,actor,mechanical,basis)?;
        let r=self.track.row(253.,Owner::Worn).ok()?;
        Some((body,std::array::from_fn(|i|if i==0{matrix(r.rigid)}else{matrix(r.joints[i-1])})))
    }
    pub(super) fn transition_targets(&self,f:f32)->Option<[Mat4;6]>{
        let owner=match f{ x if (247. ..253.).contains(&x)=>Owner::Entry,
            x if (460. ..=466.).contains(&x)=>Owner::Exit,_=>return None };
        let rows=self.track.rows();
        let hi=rows.partition_point(|row|row.f<f);
        let b=rows.get(hi)?;
        let a=if b.f==f{b}else{rows.get(hi.checked_sub(1)?)?};
        if a.owner!=owner || b.owner!=owner{return None;}
        let t=if a.f==b.f{0.}else{(f-a.f)/(b.f-a.f)};
        let ar=matrix(a.rigid);
        let br=matrix(b.rigid);
        let (_,rq,rt)=ar.to_scale_rotation_translation();
        let (_,sq,st)=br.to_scale_rotation_translation();
        let out=std::array::from_fn(|i|if i==0{Mat4::from_rotation_translation(rq.slerp(sq,t).normalize(),rt.lerp(st,t))}
            else{
                let x=matrix(a.joints[i-1]).to_cols_array();
                let y=matrix(b.joints[i-1]).to_cols_array();
                Mat4::from_cols_array(&std::array::from_fn(|j|x[j]+(y[j]-x[j])*t))
            });
        out.iter().all(|m|m.is_finite()&&m.determinant()>1e-8).then_some(out)
    }
    pub(super) fn row(&self,frame:f32,owner:Owner)->Result<&Row,String>{
        self.track.row(frame,owner).map_err(|e|format!("source head sample rejected: {e}"))
    }
    // Read-only observer API. Nothing calls it without an explicitly qualified resource.
    pub(super) fn clear_verified_native(&mut self) {self.native.clear();}
    #[allow(dead_code)]
    pub(super) fn update_verified_native(&mut self,obs:NativeFace)->Result<(),Error>{
        self.native.observe(obs)
    }
    #[allow(dead_code)]
    pub(super) fn begin_verified_exit(&mut self,edge:ExitEdge)->Result<ExitBridge<'_>,Error>{
        self.native.begin(edge,&self.track)
    }
}
/// Construct only from the already verified /2 candidate. No game startup
/// or default resource insertion can call this without a source-selection gate.
#[allow(dead_code)]
pub(crate) fn authorized_renderer(a:Candidate,fnv:&Path)->Result<super::f4paport_head_ecs::Observer,String>{
    let body=SourcePhaseRuntime::from_verified_package(&a,fnv)?;
    let basis=super::f4paport_source_fitted_spawn::SpawnInputs::verify(&a,&body)?.carrier_basis();
    super::f4paport_source_presenter::SourcePresenter::preflight(&a,basis)?;
    super::f4paport_head_ecs::Observer::for_render(body,fnv,a,basis)
}
pub(crate) fn preflight(a:Candidate, fnv:&Path)->Result<(),String> {
    let body=SourcePhaseRuntime::from_verified_package(&a,fnv)?;
    if body.track.rows().len()!=104{return Err("source head clock incomplete".into());}
    let liner=a.closed_raider_liner();
    if liner.vertices.len()!=2768 || liner.triangles.len()!=4414 {
        return Err("source closed Raider shape missing or inconsistent".into());
    }
    let fitted=a.fitted_spawn_inputs();
    let anchor=fitted.startup_pose(253).ok_or("missing actual f253 palette")?.map(xyz_quat)
        .map(Some).collect::<Vec<_>>().try_into().map_err(|_|"wrong f253 palette length")?;
    let source_pairs=crate::t45_wear::SourcePairs::verify(&fitted.native_pair_document)?;
    let ident=GlobalTransform::IDENTITY;
    // Verify the actual controller's pose type with the exact same-cohort
    // armature/body and continuous FaceGen targets, not a test/cached head.
    if a.continuous_source_head().is_some() {
        for (action,time) in [("armor_idle",0.),("armor_walk",0.5),("crouch_walk",0.5),("armor_stop",2.)] {
            let pair=source_pairs.sample(action,time).ok_or("source controller sample missing")?;
            body.stage_selected_worn(&a,&pair,&ident,&ident,Affine3A::IDENTITY)
                .ok_or("source controller pose cannot drive the Raider and one head assembly")?;
        }
    }
    let _closed_draws=super::f4paport_source_raider_draw::closed_meshes(&a,&anchor,&ident,&ident,Affine3A::IDENTITY)
        .ok_or("source Raider/hand meshes rejected at the shared f253 anchor")?;
    // Construct, but deliberately never register, the read-only observer from
    // the exact source manifest identity. Legacy builds and failed/stale source
    // selection get no ECS resource, and cannot arm it via an environment flag.
    let _source_spawn=super::f4paport_source_fitted_spawn::SpawnInputs::verify(&a,&body)?;
    let carrier_basis=_source_spawn.carrier_basis();
    let _presenter=super::f4paport_source_presenter::SourcePresenter::preflight(&a,carrier_basis)?;
    // Build exactly the package/clock resource that the real scheduled draw
    // transaction consumes. Do not insert it into a running App or open VFS
    // until the isolated ECS/real-render release check is authorized.
    let _inhibited=super::f4paport_head_ecs::Observer::for_render(body,fnv,a,carrier_basis)?;
    Err("source Raider handoff is staged; release admission still requires the isolated engine render test. Nothing mounted.".into())
}
