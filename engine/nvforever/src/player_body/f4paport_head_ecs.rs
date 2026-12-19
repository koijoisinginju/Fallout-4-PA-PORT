//! Inhibited observation adapter for the source-only FaceGen receiver.
//! No source observer resource is installed by production preflight, and this code
//! never writes visibility by itself. With a typed render package, the separate
//! handoff consumer can use the same proven actor face handles.
use bevy::{asset::{AssetEvent,AssetId}, camera::visibility::RenderLayers,
    diagnostic::FrameCount, ecs::system::SystemParam, math::Affine3A,
    mesh::{skinning::{SkinnedMesh,SkinnedMeshInverseBindposes},VertexAttributeValues},
    prelude::*};
use fnv_actor::{facegen::{Egm,Egt},resolve::Appearance};
use nvf_assets::{actor::{ActorCtx,PartUse,PreparedSkeleton,SpawnedActor},model::ModelCtx,NifMaterial};
use std::{collections::HashSet, path::Path, sync::Arc};
use super::{f4paport_head_observer_rules as rule,
    f4paport_head_source_qa::{AffineRows,JOINTS,STOCK_HEAD_NIF_SHA},
    f4paport_source_runtime::SourcePhaseRuntime,
    f4paport_v2_mount::LocalV2Draw,
    f4paport_worn_native_exit_qa::{ExitEdge,Identity,NativeFace,Stamp}};

/// Role order matches the original weighted-head reader. The digests are for
/// supported original Fallout - Meshes.bsa members; no assets are included.
const DRAW:[(&str,&str,usize,&str);7]=[
    (r"meshes\characters\head\headhuman.nif","HeadMale",1211,STOCK_HEAD_NIF_SHA),
    (r"meshes\characters\head\eyelefthuman.nif","EyeLeftHuman:0",49,"af8bb507bbe6c5d208305a3978b91572971c792ab19572246ddef0d0972e0e70"),
    (r"meshes\characters\head\eyerighthuman.nif","EyeRightHuman:0",49,"d3bde10d59ba6422465674302bf1d8a983ee81b184db0447ce69306655130fcf"),
    (r"meshes\characters\head\mouthhuman.nif","MouthHuman:0",27,"8969768b53bfd9c7ac2bbc8c5c34edc8da091ad2be794ed1a833acad9ecc925e"),
    (r"meshes\characters\head\teethlowerhuman.nif","TeethLowerHuman:0",14,"cc6fc71bf7e1c87bd6008d96be1a14877fbb690275ec8fff757a38515ae35d18"),
    (r"meshes\characters\head\teethupperhuman.nif","TeethUpperHuman:0",14,"10a37cfe2b940fee8c5c917570df8a420f92fcfb4d1fa7cc8a559bc1d1533d47"),
    (r"meshes\characters\head\tonguehuman.nif","TongueHuman:0",27,"469e7baae276cae083fef50f3852022e2014f374d381ea32ac2694b865d5ebbb"),
];

fn rows(a:Affine3A)->AffineRows {
    let m=Mat4::from(a).to_cols_array_2d();
    AffineRows(std::array::from_fn(|i|std::array::from_fn(|j|m[j][i])))
}

fn from_digest(s:&str)->Option<[u8;32]> {
    if s.len()!=64 || !s.bytes().all(|x| x.is_ascii_hexdigit()) {return None;}
    let mut d=[0;32];
    for (i,b) in d.iter_mut().enumerate() {*b=u8::from_str_radix(&s[2*i..2*i+2],16).ok()?;}
    (d!=[0;32]).then_some(d)
}

type Palette=[Mat4;5];
type Chosen=(Entity,Handle<Mesh>,Handle<NifMaterial>,Handle<Image>);
// Rigid cosmetics are NOT any of the seven FaceGen roles. Only permit
// separately proven native parts of the current appearance on Bip01 Head.
// Pin the exact model and the actual EGM selected by FaceGenCache::morph.
struct Trim {
    draw:Chosen,
    local:Mat4,
}
struct TrimSpec {
    role:&'static str, form:u32, path:&'static str, shape:&'static str, n:usize,
    nif_sha:&'static str, egm_sha:&'static str,
}
const TRIM:[TrimSpec;2]=[
    TrimSpec{role:"head_part", form:0x000b5bea, path:r"meshes\characters\hair\eyebrowm.nif",
        shape:"EyebrowM:0", n:168,
        nif_sha:"89e9796881f381e40722c23cdb04465045f145f33e808015d86515e8d23edb24",
        egm_sha:"d1435c0e4ab65e6413cd23a2e9529f4eb718181eb1026f582e86df34156e43bb"},
    TrimSpec{role:"hair", form:0x0002ddee, path:r"meshes\characters\hair\hairwavy.nif",
        shape:"NoHat", n:494,
        nif_sha:"e1079f5ada39ae968f2eadbde69d87351848d466028ba420c5ca7d009260b5e4",
        egm_sha:"d137cf578448cb566685a376f038feeecacaa874b7f81e245a7e9fdc3ffb53b0"},
];

fn trim_slot(role:&str,form:u32,model:&str,seen:&mut [bool;2])->Option<usize>{
    let k=TRIM.iter().position(|x|role==x.role && form==x.form && fnv_vfs::normalize(model)==x.path)?;
    if std::mem::replace(&mut seen[k],true){return None;}
    Some(k)
}

#[cfg(test)]
mod trim_tests {
    use super::*;
    #[test]
    fn no_role_or_path_confusion_no_repeat() {
        let mut seen=[false;2];
        let [b,h]=[&TRIM[0],&TRIM[1]];
        assert_eq!(trim_slot(b.role,h.form,h.path,&mut seen),None);
        assert_eq!(trim_slot(h.role,h.form,b.path,&mut seen),None);
        assert_eq!(trim_slot(h.role,h.form+1,h.path,&mut seen),None);
        assert_eq!(trim_slot("armor",b.form,b.path,&mut seen),None);
        assert_eq!(trim_slot(b.role,b.form,b.path,&mut seen),Some(0));
        assert_eq!(trim_slot(b.role,b.form,b.path,&mut seen),None);
        assert_eq!(trim_slot(h.role,h.form,h.path,&mut seen),Some(1));
        assert_eq!(trim_slot(h.role,h.form,h.path,&mut seen),None);
        assert_eq!(seen,[true,true]);
    }
}

#[derive(Component)]
pub(super) struct CapturedFace {
    trim:Vec<Trim>,
    root:Entity,
    head:Entity,
    weighted:[Entity;5],
    draw:[Chosen;7],
    bind:Handle<SkinnedMeshInverseBindposes>,
    original:Palette,
    rebased:Palette,
    appearance:[u8;32],
    tint:Handle<Image>,
    rigid_local:[Mat4;6],
}

struct RenderPackage {
    package:fnv_install::fo4_port::source_contract::Candidate,
    basis:Affine3A,
    motion:Arc<crate::t45_wear::SourcePairs>,
}
pub(super) struct ObservedFace {
    pub trim:Vec<(Entity,Mat4)>,
    pub draws:[Entity;7],
    pub identity:[u8;32],
    pub live_skin:SkinnedMesh,
    rigid:[Mat4;6],
    original:Palette,
    rebased:Palette,
}
impl ObservedFace {
    pub(super) fn apply_targets(&self,m:[Mat4;6],guides:[Entity;5],world:&World)
        ->Option<Vec<(Entity,GlobalTransform)>>{
        if m.iter().any(|m|!m.is_finite()||m.determinant()<=1e-8){return None;}
        // Rigid captures are already in *transition* bind space, as is IB_current.
        // Use the very same Head proxy world frame for rigid and weighted draws:
        // G_head IB_stock (K IB_stock)^-1 (K L_stock) = G_head L_stock.
        // Never change/replace player meshes, EGM, materials, or capture-space checks.
        let head_frame=m[0]*(self.original[3]*self.rebased[3].inverse());
        if !head_frame.is_finite() || head_frame.determinant()<=1e-8{return None;}
        let mut next=Vec::with_capacity(11+self.trim.len());
        for (i,&guide) in guides.iter().enumerate(){
            // G_proxy * IB_current == G_source * IB_original. Leave the real
            // spine, clavicles, clothing and Pip-Boy joints alone.
            let real=if i==3 {head_frame} else {m[i+1]*self.original[i]*self.rebased[i].inverse()};
            if !real.is_finite()||real.determinant()<=1e-8||world.get::<GlobalTransform>(guide).is_none(){return None;}
            next.push((guide,GlobalTransform::from(real)));
        }
        for (i,&e) in self.draws[1..].iter().enumerate(){
            let real=head_frame*self.rigid[i];
            if !real.is_finite()||world.get::<GlobalTransform>(e).is_none(){return None;}
            next.push((e,GlobalTransform::from(real)));
        }
        for &(e,local) in &self.trim {
            let real=head_frame*local;
            if !real.is_finite()||world.get::<GlobalTransform>(e).is_none(){return None;}
            next.push((e,GlobalTransform::from(real)));
        }
        Some(next)
    }
}

/// Real current player's EGM-selected PartUses, not a manufactured HeadMale.
pub(super) struct ActualFaceInputs {
    pub skeleton:Arc<PreparedSkeleton>,
    pub parts:Vec<PartUse>,
    pub indices:Vec<usize>,
    pub original:[Mat4;5],
}

#[derive(Resource)]
pub(crate) struct Observer {
    reader:SourcePhaseRuntime,
    // No ordinary observer/legacy inspection can acquire renderer authority.
    render:Option<RenderPackage>,
    archive:fnv_vfs::Vfs,
    cohort:[u8;32],
    last:Option<rule::Pin>,
    observed_root:Option<Entity>,
    corrupted_meshes:HashSet<AssetId<Mesh>>,
    stale_material_or_images:bool,
    result:&'static str,
}

impl Observer {
    pub(super) fn verified(reader:SourcePhaseRuntime,fnv:&Path,cohort:&str)->Result<Self,String> {
        Ok(Self{reader,render:None,cohort:from_digest(cohort).ok_or("invalid observation cohort")?,
            archive:fnv_vfs::Vfs::open(fnv,&["Fallout - Meshes.bsa".into()])
                .map_err(|_|"missing owned face archive")?,
            last:None,observed_root:None,corrupted_meshes:HashSet::new(),stale_material_or_images:false,result:"not armed"})
    }

    pub(super) fn for_render(reader:SourcePhaseRuntime,fnv:&Path,
        package:fnv_install::fo4_port::source_contract::Candidate,basis:Affine3A)->Result<Self,String>{
        if package.continuous_source_head().is_none() || !basis.is_finite() ||
            (basis.matrix3.determinant()-1.).abs()>0.00002 {
            return Err("source renderer requires authenticated /2 continuous face/frame data".into());
        }
        let mut bound=Self::verified(reader,fnv,&package.manifest_digest)?;
        let motion=Arc::new(crate::t45_wear::SourcePairs::for_surface(package.fitted_spawn_inputs())?);
        bound.render=Some(RenderPackage{package,basis,motion});
        Ok(bound)
    }
    pub(crate) fn source_motion(&self)->Option<Arc<crate::t45_wear::SourcePairs>>{
        self.render.as_ref().map(|p|p.motion.clone())
    }
    pub(super) fn render_package(&self)->Option<&fnv_install::fo4_port::source_contract::Candidate>{
        self.render.as_ref().map(|p|&p.package)
    }
    pub(super) fn model_target_to_world(&self,m:[Mat4;6],carrier:&GlobalTransform)->Option<[Mat4;6]>{
        let p=self.render.as_ref()?;
        let x=Mat4::from(carrier.affine()*p.basis);
        let y=m.map(|m|x*m);
        y.iter().all(|m|m.is_finite()&&m.determinant()>1e-8).then_some(y)
    }
    pub(super) fn world_target_to_model(&self,m:[Mat4;6],carrier:&GlobalTransform)->Option<[Mat4;6]>{
        let p=self.render.as_ref()?;
        let x=Mat4::from(carrier.affine()*p.basis);
        if !x.is_finite() || x.determinant()<=1e-8{return None;}
        let y=m.map(|m|x.inverse()*m);
        y.iter().all(|m|m.is_finite()&&m.determinant()>1e-8).then_some(y)
    }
    pub(super) fn dress_palette(&self,pose:&crate::t45_wear::PosePair,first:bool)
        ->Option<(Mat4,[Option<Mat4>;110],[Option<Mat4>;110])> {
        let p=self.render.as_ref()?;
        if !pose.is_selected_source(&p.motion){return None;}
        let base:[Option<Mat4>;110]=p.package.fitted_spawn_inputs().startup_pose(253)?
            .map(super::f4paport_source_runtime::xyz_quat).map(Some)
            .collect::<Vec<_>>().try_into().ok()?;
        let current=if first {base}else{self.reader.dynamic.selected_owner_palette(pose).ok()?};
        Some((Mat4::from(p.basis),base,current))
    }
    pub(super) fn stage_live_worn(&self, pose:&crate::t45_wear::PosePair,first:bool,actor:&GlobalTransform,
        carrier:&GlobalTransform)->Option<([Mesh;2],[Mat4;6])>{
        let p=self.render.as_ref()?;
        if !pose.is_selected_source(&p.motion){return None;}
        if first {
            let (body,target)=self.reader.stage_close_anchor(&p.package,actor,carrier,p.basis)?;
            return Some((body,self.model_target_to_world(target,carrier)?));
        }
        let (body,head)=self.reader.stage_selected_worn(&p.package,pose,actor,carrier,p.basis)?;
        let x=Mat4::from(actor.affine());
        Some((body,head.map(|m|x*m)))
    }
    pub(super) fn stage_live_transition(&self,f:f32,carrier:&GlobalTransform)->Option<[Mat4;6]>{
        self.model_target_to_world(self.reader.transition_targets(f)?,carrier)
    }

    /// Validate the still-live original player draw and its real EGM/EGT-bound
    /// handles at each transaction. Never create independent eye/face draws.
    pub(super) fn current_face(&self,world:&World,root:Entity)->Option<ObservedFace>{
        let g=world.get::<CapturedFace>(root)?;
        if g.root!=root{return None;}
        let state=world.get_resource::<Assets<SkinnedMeshInverseBindposes>>()?;
        let material=world.get_resource::<Assets<NifMaterial>>()?;
        let skin=world.get::<SkinnedMesh>(g.draw[0].0)?;
        if skin.inverse_bindposes.id()!=g.bind.id() || skin.joints.as_slice()!=g.weighted.as_slice()
            || &state.get(&g.bind)?[..]!=g.rebased.as_slice(){return None;}
        for (i,(e,mesh,mat,tex)) in g.draw.iter().enumerate(){
            let m=material.get(mat)?;
            if world.get::<Mesh3d>(*e)?.0.id()!=mesh.id() ||
                world.get::<MeshMaterial3d<NifMaterial>>(*e)?.0.id()!=mat.id() ||
                m.base.base_color_texture.as_ref()?.id()!=tex.id() ||
                world.get::<Visibility>(*e).is_none() ||
                !world.get::<GlobalTransform>(*e)?.to_matrix().is_finite(){return None;}
            if i==0 && m.extension.facegen_offset.as_ref()?.id()!=g.tint.id(){return None;}
            if i!=0 && (world.get::<ChildOf>(*e)?.parent()!=g.head ||
                world.get::<SkinnedMesh>(*e).is_some() ||
                !close_matrix(world.get::<Transform>(*e)?.to_matrix(),g.rigid_local[i-1],0.00002)){return None;}
            let mut q=*e;
            let mut found=false;
            for _ in 0..64 {
                // This verifies ownership, not which camera can see the face.
                // The caller still rejects a hidden actor root.
                if q==root{found=true;break;}
                q=world.get::<ChildOf>(q)?.parent();
            }
            if !found{return None;}
        }
        let mut trim=Vec::with_capacity(g.trim.len());
        for t in &g.trim {
            let (e,mesh,mat,tex)=&t.draw;
            if world.get::<ChildOf>(*e)?.parent()!=g.head || world.get::<SkinnedMesh>(*e).is_some()
                || world.get::<Mesh3d>(*e)?.0.id()!=mesh.id()
                || world.get::<MeshMaterial3d<NifMaterial>>(*e)?.0.id()!=mat.id()
                || material.get(mat)?.base.base_color_texture.as_ref()?.id()!=tex.id()
                || world.get::<Visibility>(*e).is_none()
                || !close_matrix(world.get::<Transform>(*e)?.to_matrix(),t.local,0.00002)
                || !world.get::<GlobalTransform>(*e)?.to_matrix().is_finite(){return None;}
            trim.push((*e,t.local));
        }
        Some(ObservedFace{trim,draws:g.draw.each_ref().map(|x|x.0),identity:g.appearance,
            live_skin:SkinnedMesh{inverse_bindposes:skin.inverse_bindposes.clone(),joints:skin.joints.clone()},
            rigid:g.rigid_local,original:g.original,rebased:g.rebased})
    }
    pub(super) fn original_asset(&self, models:&ModelCtx, path:&str, cap:usize)->Option<Vec<u8>> {
        let owned=self.archive.read_archived(path)?.ok()?;
        if owned.is_empty() || owned.len()>cap {return None;}
        let active=models.data.vfs.read_at_most(path,cap,cap)?.ok()?;
        (owned==active).then_some(owned)
    }

    pub(super) fn matches_source(&self, cohort:&str)->bool {
        from_digest(cohort)==Some(self.cohort)
    }

    /// Select exactly the original supported live FaceGen paths. A new headgear
    /// or hair draw is a missing future live proof, not permission to remove it.
    pub(super) fn prepare_actual_face(&self,a:&Appearance,world:&crate::actors::ActorWorld,
        ctx:&mut ActorCtx)->Result<ActualFaceInputs,String>{
        if a.female || a.hat || !world.facegen_enabled {
            return Err("actual player face is outside the verified source roster".into());
        }
        self.original_asset(&ctx.models,&a.skeleton,2<<20).ok_or("stock source face skeleton was overridden")?;
        let skeleton=ctx.skeleton(&a.skeleton).ok_or("missing original source face skeleton")?;
        let mut stats=crate::actors::ActorStats::default();
        let all=crate::actors::part_uses(a,world,ctx,&mut stats);
        let mut chosen=Vec::new();
        let mut present=[false;7];
        for (i,u) in all {
            let p=a.parts.get(i).ok_or("bad resolved original face part index")?;
            if let Some(k)=DRAW.iter().position(|r|fnv_vfs::normalize(&p.model)==r.0) {
                if present[k] || u.part.shapes.len()!=1 {
                    return Err("duplicate live source face or extra native layer".into());
                }
                let s=&u.part.shapes[0];
                if s.name.as_deref()!=Some(DRAW[k].1) || s.cpu.count_vertices()!=DRAW[k].2
                    || !u.meshes.first().is_some_and(Option::is_some) || !u.hidden_shapes.is_empty()
                    || u.layers.first().is_some_and(Option::is_some) {
                    return Err("missing real EGM-morphed mesh or unsupported original face draw".into());
                }
                present[k]=true;
                chosen.push((i,u));
            } else if p.role.starts_with("head") || p.role=="hair" || world.actors.armors.get(&p.form)
                .is_some_and(|ar|ar.slots & super::HEAD_SLOTS != 0) {
                return Err("the actual player has an unqualified worn face/hair/headgear draw".into());
            }
        }
        if !rule::complete_face(present,0,false){return Err("incomplete authentic FNV draw roster".into());}
        let original=self.original_skin(a,&chosen,&ctx.models).ok_or("bad original HeadMale bind slots")?;
        let (indices,parts)=chosen.into_iter().unzip();
        Ok(ActualFaceInputs{skeleton,parts,indices,original})
    }

    /// Capture the original inverse bind palette BEFORE the active rig rebases it.
    pub(super) fn original_skin(&self, a:&Appearance, uses:&[(usize,PartUse)], models:&ModelCtx)->Option<Palette> {
        let (path,name,_,sha)=DRAW[0];
        if a.female || fnv_util::sha256::hex(&self.original_asset(models,path,384<<10)?)!=sha {return None;}
        let mut r=None;
        for (j,u) in uses {
            if fnv_vfs::normalize(&a.parts.get(*j)?.model)!=path {continue;}
            for s in &u.part.shapes {
                if s.name.as_deref()!=Some(name) {continue;}
                if r.is_some() {return None;}
                let (handle,slots)=s.skin.as_ref()?;
                if !slots.iter().map(String::as_str).eq(JOINTS) {return None;}
                let b=models.bindposes.get(handle)?;
                r=Some(<[Mat4;5]>::try_from(&b[..]).ok()?);
            }
        }
        r
    }

    // Keep the cut-out and transparent pass of one hair shape together.
    // No headgear, missing shape, substituted asset, extra pass or unknown
    // model is allowed to disappear from the original face validation.
    #[allow(clippy::too_many_arguments)]
    fn capture_trim(&self,a:&Appearance,skel:&PreparedSkeleton,head:usize,actor:&SpawnedActor,
        uses:&[PartUse],indices:&[usize],is_head:&[bool],models:&ModelCtx,
        basis:Option<(&PreparedSkeleton,bool)>,fg:&fnv_actor::records::FaceGen,
        sig:&mut Vec<u8>)->Option<Vec<Trim>> {
        let mut out=Vec::new();
        if self.render.is_none(){return Some(out);}
        if actor.drawn.iter().copied().collect::<HashSet<_>>().len()!=actor.drawn.len(){return None;}
        let mut seen=[false;2];
        for (pi,p) in a.parts.iter().enumerate() {
            if p.role!="head_part" && p.role!="hair" {continue;}
            let k=trim_slot(&p.role,p.form.0,&p.model,&mut seen)?;
            let spec=&TRIM[k];
            let hair=spec.role=="hair";
            let mut slots=indices.iter().enumerate().filter(|(_,x)|**x==pi);
            let (j,_)=slots.next()?;
            if slots.next().is_some() || !*is_head.get(j)? {return None;}
            let u=uses.get(j)?;
            if u.by_ancestor || u.part.attach_bone()!="Bip01 Head" {return None;}
            if hair {
                if u.part.shapes.len()!=2 || !u.part.shapes.iter().any(|s|s.name.as_deref()==Some("Hat"))
                    || u.hidden_shapes.len()!=1 || u.hidden_shapes[0]!="Hat" {return None;}
            }else if u.part.shapes.len()!=1 || !u.hidden_shapes.is_empty(){return None;}
            let i=u.part.shapes.iter().position(|s|s.name.as_deref()==Some(spec.shape))?;
            let s=&u.part.shapes[i];
            if s.cap || s.skin.is_some() || s.cpu.count_vertices()!=spec.n {return None;}
            if fnv_util::sha256::hex(&self.original_asset(models,spec.path,384<<10)?)!=spec.nif_sha {return None;}
            let path=if hair {crate::facegen::shape_sibling(spec.path,spec.shape,"egm")}
                else {crate::facegen::sibling(spec.path,"egm")};
            let bytes=self.original_asset(models,&path,2<<20)?;
            if fnv_util::sha256::hex(&bytes)!=spec.egm_sha {return None;}
            let egm=Egm::parse(&bytes).ok()?;
            if egm.vertices!=spec.n {return None;}
            let mesh=u.meshes.get(i)?.as_ref()?;
            let live=models.meshes.get(mesh)?;
            let VertexAttributeValues::Float32x3(stock)=s.cpu.attribute(Mesh::ATTRIBUTE_POSITION)? else{return None;};
            let VertexAttributeValues::Float32x3(points)=live.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else{return None;};
            let mut expected=stock.clone();
            egm.apply(&mut expected,&fg.fggs,&fg.fgga);
            if points!=&expected || points.iter().flatten().any(|x|!x.is_finite())
                || live.try_indices_option().ok()?!=s.cpu.try_indices_option().ok()? || live.try_attribute_option(Mesh::ATTRIBUTE_UV_0).ok()?!=s.cpu.try_attribute_option(Mesh::ATTRIBUTE_UV_0).ok()?
                {return None;}
            for a in [Mesh::ATTRIBUTE_JOINT_INDEX,Mesh::ATTRIBUTE_JOINT_WEIGHT] {
                if live.try_attribute_option(a.clone()).ok()?!=s.cpu.try_attribute_option(a).ok()? {return None;}
            }
            let x=nvf_assets::actor::rebased_rigid_frame(skel,head,&u.part,basis)*s.transform;
            let local=Transform::from_matrix(Mat4::from(x)).to_matrix();
            if !local.is_finite() || local.determinant()<=1e-8{return None;}
            let primary=u.materials.get(i)?;
            let layer=u.layers.get(i).and_then(Option::as_ref);
            if layer.is_some_and(|l|!hair||l.id()==primary.id()){return None;}
            let mut entities=actor.drawn.iter().zip(&actor.part_of).zip(&actor.shape_of)
                .filter(|((_,part),_)|**part==j);
            for mat in std::iter::once(primary).chain(layer) {
                let ((&entity,_),&index)=entities.next()?;
                if index!=i || out.iter().any(|t:&Trim|t.draw.0==entity){return None;}
                let tex=models.materials.get(mat)?.base.base_color_texture.as_ref()?;
                out.push(Trim{draw:(entity,mesh.clone(),mat.clone(),tex.clone()),local});
            }
            if entities.next().is_some(){return None;}
            sig.extend_from_slice(spec.nif_sha.as_bytes());
            sig.extend_from_slice(spec.egm_sha.as_bytes());
            sig.push(u8::from(layer.is_some()));
            if let Some(color)=a.hair_color{sig.extend_from_slice(&color);}
        }
        Some(out)
    }

    /// At spawn, reproduce the actually selected FaceGen changes from the same
    /// original EGM and coefficients. A prepared CPU fallback is not live proof.
    pub(super) fn record_spawn(&self, a:&Appearance, world:&crate::actors::ActorWorld,
        skel:&PreparedSkeleton, actor:&SpawnedActor, uses:&[PartUse], part_indices:&[usize],
        is_head:&[bool], original:Palette, models:&ModelCtx, basis:Option<(&PreparedSkeleton,bool)>)->Option<CapturedFace> {
        // Preserve all fail-closed checks while reporting the FIRST failing
        // operation, never FaceGen coefficients, actor labels or local paths.
        let first=std::cell::Cell::new("unsupported-female");
        let role=std::cell::Cell::new("player");
        let slot=std::cell::Cell::new(usize::MAX);
        let captured=(|| -> Option<CapturedFace> {
        if a.female { return None; }
        first.set("facegen-disabled");
        if !world.facegen_enabled {return None;}
        first.set("headgear");
        if a.hat {return None;}
        first.set("draw-index-cardinality");
        if actor.drawn.len()!=actor.part_of.len() || actor.drawn.len()!=actor.shape_of.len() {return None;}
        first.set("missing-face-shape");
        let shape=a.shape_facegen(world.race_facegen)?;
        first.set("missing-skin-fgts");
        let color=a.skin_fgts(world.race_facegen)?;
        first.set("nonfinite-coefficients");
        if shape.fggs.iter().chain(&shape.fgga).chain(&color).any(|x| !x.is_finite()) {return None;}
        first.set("head-bone");
        let head_index=*skel.by_name.get("Bip01 Head")?;
        first.set("head-node");
        let head=*actor.nodes.get(head_index)?;
        let mut rigid_local=[Mat4::IDENTITY;6];
        let mut draw:[Option<Chosen>;7]=std::array::from_fn(|_|None);
        let mut palette=None;
        let mut role_tokens:[Option<String>;7]=std::array::from_fn(|_|None);
        let mut sig=Vec::new();
        for coeff in [&shape.fggs[..], &shape.fgga[..], &color[..]] {
            sig.extend((coeff.len() as u64).to_le_bytes());
            for x in coeff {sig.extend(x.to_bits().to_le_bytes());}
        }
        first.set("unverified-head-attachment");
        let trim=self.capture_trim(a,skel,head_index,actor,uses,part_indices,is_head,models,basis,&shape,&mut sig)?;
        for ((&entity,&j),&i) in actor.drawn.iter().zip(&actor.part_of).zip(&actor.shape_of) {
            if trim.iter().any(|t|t.draw.0==entity){continue;}
            slot.set(j);
            first.set("part-index");
            if !*is_head.get(j)? {continue;}
            let u=uses.get(j)?;
            let part=a.parts.get(*part_indices.get(j)?)?;
            first.set("shape-index");
            let s=u.part.shapes.get(i)?;
            role.set("unmapped");
            first.set("unmapped-model-shape-or-count");
            let k=DRAW.iter().position(|(p,n,count,_)|fnv_vfs::normalize(&part.model)==fnv_vfs::normalize(p)
                && s.name.as_deref()==Some(*n) && s.cpu.count_vertices()==*count)?;
            role.set(DRAW[k].1);
            first.set("duplicate-draw");
            if draw[k].is_some() {return None;}
            first.set("unexpected-layer");
            if u.layers.get(i).is_some_and(Option::is_some) {return None;}
            let (path,_,count,sha)=DRAW[k];
            first.set("original-nif-or-sha");
            if fnv_util::sha256::hex(&self.original_asset(models,path,384<<10)?)!=sha {return None;}
            let egm_path=crate::facegen::sibling(path,"egm");
            first.set("original-egm-source");
            let egm_bytes=self.original_asset(models,&egm_path,2<<20)?;
            first.set("egm-parse");
            let g=Egm::parse(&egm_bytes).ok()?;
            // Same coverage rule as FaceGenCache::morph for an EGM beside the
            // whole single-draw model. Stock FNV eyes can have extra EGM rows;
            // exact recomputation still must match all vertices of the real draw.
            first.set("egm-coverage");
            if g.vertices<count || (u.part.shapes.len()!=1 && g.vertices!=count) {return None;}
            first.set("missing-morphed-handle");
            let mesh=u.meshes.get(i)?.as_ref()?.clone();
            first.set("missing-mesh");
            let live=models.meshes.get(&mesh)?;
            first.set("stock-positions");
            let VertexAttributeValues::Float32x3(stock)=s.cpu.attribute(Mesh::ATTRIBUTE_POSITION)? else{return None;};
            first.set("live-positions");
            let VertexAttributeValues::Float32x3(points)=live.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else{return None;};
            let mut want=stock.clone();
            g.apply(&mut want,&shape.fggs,&shape.fgga);
            first.set("position-mismatch");
            if points!=&want || points.iter().flatten().any(|x| !x.is_finite()) {return None;}
            first.set("index-mismatch");
            if live.try_indices_option().ok()?!=s.cpu.try_indices_option().ok()? {return None;}
            for (attribute,guard) in [(Mesh::ATTRIBUTE_UV_0,"uv-mismatch"),
                    (Mesh::ATTRIBUTE_JOINT_INDEX,"joint-index-mismatch"),(Mesh::ATTRIBUTE_JOINT_WEIGHT,"weight-mismatch")] {
                first.set(guard);
                if live.try_attribute_option(attribute.clone()).ok()?!=s.cpu.try_attribute_option(attribute).ok()? {return None;}
            }
            let material=u.materials.get(i).unwrap_or(&s.material).clone();
            first.set("material-or-base-texture");
            let texture=models.materials.get(&material)?.base.base_color_texture.as_ref()?.clone();
            if k==0 {
                first.set("missing-head-skin");
                let (bind,joints)=s.skin.as_ref()?;
                first.set("joint-allowlist");
                if !joints.iter().map(String::as_str).eq(JOINTS) {return None;}
                first.set("missing-weighted-node");
                let j=joints.iter().map(|n|actor.nodes.get(*skel.by_name.get(n)?).copied())
                    .collect::<Option<Vec<_>>>()?.try_into().ok()?;
                first.set("bind-palette");
                let actual=<[Mat4;5]>::try_from(&models.bindposes.get(bind)?[..]).ok()?;
                first.set("original-egt-source");
                let egt=self.original_asset(models,&crate::facegen::sibling(path,"egt"),32<<20)?;
                first.set("egt-recompute");
                let offset=crate::facegen::make_offset(&Egt::parse(&egt).ok()?,&color).ok()?;
                first.set("missing-tint-binding");
                let bound=models.materials.get(&material)?.extension.facegen_offset.as_ref()?;
                first.set("missing-tint-image");
                let actual_image=models.images.get(bound)?;
                first.set("offset-format-or-size");
                if offset.texture_descriptor.size!=actual_image.texture_descriptor.size
                    || offset.texture_descriptor.format!=actual_image.texture_descriptor.format
                    {return None;}
                first.set("offset-cpu-missing");
                let actual_bytes=actual_image.data.as_deref()?;
                first.set("offset-pixels");
                if Some(actual_bytes)!=offset.data.as_deref() {return None;}
                sig.extend_from_slice(fnv_util::sha256::hex(&egt).as_bytes());
                palette=Some((j,bind.clone(),actual,bound.clone()));
            } else {
                first.set("unexpected-rigid-skin-or-parent");
                if s.skin.is_some() || u.by_ancestor || u.part.attach_bone()!="Bip01 Head" {return None;}
                let local=nvf_assets::actor::rebased_rigid_frame(skel,head_index,&u.part,basis)*s.transform;
                rigid_local[k-1]=Transform::from_matrix(Mat4::from(local)).to_matrix();
            }
            // Actor-specific appearance is stable across the owner swap, unlike
            // material/mesh ECS handles (which are verified independently per rig).
            let mut data=Vec::new();
            for p in points.iter().flatten() {data.extend_from_slice(&p.to_bits().to_le_bytes());}
            data.extend_from_slice(sha.as_bytes());
            data.extend_from_slice(fnv_util::sha256::hex(&egm_bytes).as_bytes());
            if let Some(texture)=part.texture.as_deref() {data.extend_from_slice(fnv_vfs::texture_path(texture).as_bytes());}
            role_tokens[k]=Some(fnv_util::sha256::hex(&data));
            draw[k]=Some((entity,mesh,material,texture));
        }
        role.set(draw.iter().position(Option::is_none).map_or("roster",|k| DRAW[k].1));
        first.set("roster-incomplete");
        if !rule::complete_face(draw.each_ref().map(Option::is_some),0,false) {return None;}
        first.set("missing-palette");
        let (weighted,bind,rebased,tint)=palette?;
        first.set("incomplete-token");
        for token in role_tokens {sig.extend_from_slice(token?.as_bytes());}
        let draw:[Chosen;7]=draw.into_iter().collect::<Option<Vec<_>>>()?.try_into().ok()?;
        // Make the token insensitive to spawn entity IDs, never publish it.
        first.set("duplicate-trim");
        if trim.iter().any(|t|draw.iter().any(|d:&Chosen|d.0==t.draw.0)){return None;}
        first.set("appearance-signature");
        Some(CapturedFace{trim,root:actor.root,head,weighted,draw,bind,original,rebased,tint,
            appearance:from_digest(&fnv_util::sha256::hex(&sig))?,rigid_local})
        })();
        if self.render.is_some() && captured.is_none() {
            warn!("F4PAPORT /2 reject: face spawn validation first={} role={} part={:?} root={:?}",
                first.get(),role.get(),(slot.get()!=usize::MAX).then_some(slot.get()),actor.root);
        }
        captured
    }

    fn reject(&mut self, label:&'static str) {
        self.reader.clear_verified_native();
        self.last=None;
        self.result=label;
    }
}

#[derive(Clone,Copy)]
pub(super) enum Clock {
    Worn {serial:u32, before:f32, after:f32},
    GettingOff {serial:u32, elapsed:f32},
}

#[derive(SystemParam)]
pub(super) struct ReadPhase<'w,'s> {
    state:Option<ResMut<'w,Observer>>,
    frame:Res<'w,FrameCount>,
    real:Res<'w,Time<Real>>,
    groups:Query<'w,'s,&'static CapturedFace>,
    globals:Query<'w,'s,&'static GlobalTransform>,
    hierarchy:Query<'w,'s,&'static ChildOf>,
    draw:Query<'w,'s,(&'static Mesh3d,&'static MeshMaterial3d<NifMaterial>,
        Option<&'static SkinnedMesh>,Option<&'static ChildOf>,&'static Transform),Without<LocalV2Draw>>,
    binds:Res<'w,Assets<SkinnedMeshInverseBindposes>>,
    materials:Res<'w,Assets<NifMaterial>>,
    events:MessageReader<'w,'s,AssetEvent<Mesh>>,
    mat_events:MessageReader<'w,'s,AssetEvent<NifMaterial>>,
    image_events:MessageReader<'w,'s,AssetEvent<Image>>,
}

impl ReadPhase<'_,'_> {
    pub(super) fn available(&self)->bool {self.state.is_some()}
    pub(super) fn source_renderer_active(&self)->bool {
        self.state.as_deref().is_some_and(|o|o.render_package().is_some())
    }
    pub(super) fn tick(&self)->u32 {self.frame.0}
    pub(super) fn invalidate(&mut self,why:&'static str){
        if let Some(state)=self.state.as_deref_mut(){state.reject(why);}
    }
    pub(super) fn source_node_in_actor(&self,root:Entity,entity:Entity)->Option<Affine3A>{
        let actual=self.globals.get(entity).ok()?.affine();
        let mut n=entity;
        for _ in 0..64 {
            if n==root {return Some(actual);}
            n=self.hierarchy.get(n).ok()?.parent();
        }
        None
    }
    pub(super) fn source_body_is_exact(&self,root:Entity,e:Entity,mesh:&Handle<Mesh>,
        material:&Handle<NifMaterial>,hidden:&impl Fn(Entity)->bool)->bool {
        let Ok((live_mesh,live_material,_,_,_))=self.draw.get(e) else{return false;};
        if live_mesh.0.id()!=mesh.id() || live_material.0.id()!=material.id()
            || self.materials.get(material).is_none() {return false;}
        let mut node=e;
        for _ in 0..64 {
            if hidden(node){return false;}
            if node==root {return self.globals.get(e).is_ok();}
            let Ok(parent)=self.hierarchy.get(node) else{return false;};
            node=parent.parent();
        }
        false
    }

    // Keep the seven core and proven attachment IDs, even on frames later rejected
    // before staging. Extraction of RENDER_WORLD meshes discards the CPU copy;
    // a real modification/replacement/unload is not that silent extraction.
    pub(super) fn watch(&mut self, root:Option<Entity>) {
        let Some(o)=self.state.as_deref_mut() else {return;};
        if o.observed_root!=root {o.observed_root=root;o.corrupted_meshes.clear();o.stale_material_or_images=false;}
        let g=root.and_then(|e|self.groups.get(e).ok());
        for event in self.events.read() {
            if let AssetEvent::Modified{id}|AssetEvent::Removed{id}|AssetEvent::Unused{id}=event {
                if g.is_some_and(|draw|draw.draw.iter().chain(draw.trim.iter().map(|t|&t.draw)).any(|(_,m,_,_)|m.id()==*id)) {
                    o.corrupted_meshes.insert(*id);
                }
            }
        }
        for event in self.mat_events.read() {
            if let AssetEvent::Modified{id}|AssetEvent::Removed{id}|AssetEvent::Unused{id}=event {
                if g.is_some_and(|d|d.draw.iter().chain(d.trim.iter().map(|t|&t.draw)).any(|(_,_,m,_)|m.id()==*id)) {o.stale_material_or_images=true;}
            }
        }
        for event in self.image_events.read() {
            if let AssetEvent::Modified{id}|AssetEvent::Removed{id}|AssetEvent::Unused{id}=event {
                if g.is_some_and(|d|d.tint.id()==*id || d.draw.iter().chain(d.trim.iter().map(|t|&t.draw)).any(|(_,_,_,t)|t.id()==*id)) {
                    o.stale_material_or_images=true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn observe(&mut self, root:Entity, frame_entity:Entity, frame_ref:u32, world:&GlobalTransform,
        basis:Affine3A, clock:Option<Clock>, legacy:bool,
        source_present:Option<&super::f4paport_source_worn_dynamic::Presentation<'_>>,
        visible_if_unreplaced:impl Fn(Entity)->bool, hidden:impl Fn(Entity)->bool) -> bool {
        let Some(o)=self.state.as_deref_mut() else{return false;};
        if o.observed_root!=Some(root) || o.stale_material_or_images {o.reject("uncorrelated or stale live asset journal");return false;}
        let Some(clock)=clock else {o.reject("missing authoritative clock");return false;};
        let Ok(g)=self.groups.get(root) else {o.reject("no qualified spawned face");return false;};
        let Ok(head_world)=self.globals.get(g.head) else {o.reject("missing live head joint");return false;};
        let good=|k:usize, (entity, mesh, material, texture):&Chosen| {
            // The pending stock set is already known at this point. A draw
            // about to be replaced (including legacy Exit overlays) is NOT
            // the visitable owner even if its pre-commit local flag is visible.
            if !visible_if_unreplaced(*entity) || o.corrupted_meshes.contains(&mesh.id()) {return false;}
            // Walk the current hierarchy, not last frame's InheritedVisibility.
            // Conservatively reject a hidden ancestor or a detached/cyclic path.
            let mut node=*entity;
            let mut actor_seen=false;
            let mut ended=false;
            for _ in 0..64 {
                if hidden(node) {return false;}
                actor_seen |= node==root;
                let Ok(parent)=self.hierarchy.get(node) else {ended=true;break;};
                node=parent.parent();
            }
            if !actor_seen || !ended {return false;}
            let Ok((m,t,s,child,local))=self.draw.get(*entity) else {return false;};
            let Ok(global)=self.globals.get(*entity) else {return false;};
            if m.0.id()!=mesh.id() || t.0.id()!=material.id()
                || !self.materials.get(&t.0).and_then(|m|m.base.base_color_texture.as_ref())
                    .is_some_and(|t|t.id()==texture.id()) {return false;}
            if k==0 {
                s.is_some_and(|s|s.inverse_bindposes.id()==g.bind.id() && s.joints.as_slice()==g.weighted.as_slice())
                    && self.materials.get(&t.0).and_then(|m|m.extension.facegen_offset.as_ref())
                        .is_some_and(|h|h.id()==g.tint.id())
            } else {
                let expected=g.rigid_local[k-1];
                s.is_none() && child.is_some_and(|x|x.parent()==g.head)
                    && close_matrix(local.to_matrix(),expected,0.00002)
                    && close_matrix(Mat4::from(global.affine()),Mat4::from(head_world.affine())*expected,0.002)
            }
        };
        if g.root!=root || !rule::complete_face(std::array::from_fn(|i|good(i,&g.draw[i])),0,legacy) {
            o.reject("legacy, invisible, replaced, or incomplete face draw");return false;
        }
        let Some(b)=self.binds.get(&g.bind) else{o.reject("missing actual inverse binds");return false;};
        if &b[..]!=g.rebased.as_slice() {o.reject("changed actual inverse binds");return false;}
        let matrices = (|| {
            let h=rows(self.globals.get(g.head).ok()?.affine());
            let j:[AffineRows;5]=g.weighted.into_iter().map(|e|self.globals.get(e).ok().map(|x|rows(x.affine())))
                .collect::<Option<Vec<_>>>()?.try_into().ok()?;
            Some((h,j))
        })();
        let Some((face,guides))=matrices else{o.reject("missing propagated original joints");return false;};
        let serial=match clock{Clock::Worn{serial,..}|Clock::GettingOff{serial,..}=>serial};
        let p=rule::Pin{cohort:o.cohort,appearance:g.appearance,frame_ref,frame_entity:frame_entity.to_bits(),
            actor:root.to_bits(),serial,epoch:u64::from(self.frame.0)+1};
        let pose_id=super::f4paport_worn_clock_rules::Identity{cohort:p.cohort,ref_id:p.frame_ref,
            carrier:p.frame_entity,actor:p.actor,serial:p.serial,tick:p.epoch};
        // A future scoped source presenter may submit actual readback here.
        // A legacy/current cache poses **neither** a source owner nor a source clock.
        let Some(evidence)=source_present else{o.reject("no source-owned native presentation");return false;};
        let admitted=match clock {
            Clock::Worn{before,after,..}=>o.reader.dynamic.check_worn(pose_id,basis,!legacy,before,after,evidence),
            Clock::GettingOff{elapsed,..}=>o.reader.dynamic.check_exit(pose_id,basis,!legacy,elapsed,evidence),
        };
        if admitted.is_err(){o.reject("stale/wrong source-owned carrier, clock or native pose");return false;}
        let stamp=Stamp{identity:Identity{cohort:p.cohort,appearance:p.appearance,pawn:0x14,furniture:p.frame_ref},
            serial:p.serial,generation:p.epoch,actor_root:p.actor};
        let (world,basis)=(rows(world.affine()),rows(basis));
        let now=self.real.elapsed_secs_f64();
        match clock {
            Clock::Worn{before,after,..}=>{
                let input=NativeFace{stamp,monotonic_seconds:now,settle_seconds_used_to_pose:before,
                    settle_seconds_after_pose:after,world_from_frame:world,source_model_basis:basis,
                    rendered_rigid_face:face,rendered_guides_world:guides,
                    inverse_binds_original:g.original.map(|m|rows(Affine3A::from_mat4(m))),
                    inverse_binds_in_use:g.rebased.map(|m|rows(Affine3A::from_mat4(m))),
                    exact_worn_native_and_verified_face:true,verified_single_frame:true};
                if o.reader.update_verified_native(input).is_ok() {
                    o.last=Some(p);o.result="captured real settling sample, uncommitted";
                    true
                } else {o.reject("invalid settled time/frame/face basis");false}
            }
            Clock::GettingOff{elapsed,..}=>{
                let last=o.last.take();
                let Some(last)=last.filter(|h|h.next_for_exit(p,elapsed)) else {
                    o.reject("missing exact t=0, stale owner or different furniture use");return false;
                };
                let edge=ExitEdge{current:stamp,actual_departing_worn_root:last.actor,monotonic_seconds:now,
                    exit_seconds:elapsed,world_from_frame:world,source_model_basis:basis,confirmed_begin_leaving:true};
                let possible=o.reader.begin_verified_exit(edge)
                    .is_ok_and(|mut bridge|!bridge.mount_allowed() && bridge.sample(stamp,elapsed,basis).is_ok_and(|x|x.is_some()));
                o.result=if possible{"observed live-compatible exit boundary, nothing applied"}
                    else{"native bridge rejected; existing renderer unchanged"};
                possible
            }
        }
    }
}

fn close_matrix(a:Mat4,b:Mat4,tol:f32)->bool {
    a.to_cols_array().into_iter().zip(b.to_cols_array()).all(|(a,b)| a.is_finite() && b.is_finite() && (a-b).abs()<=tol)
}

pub(super) fn camera_draws(v:&Visibility, layer:Option<&RenderLayers>)->bool {
    *v!=Visibility::Hidden && layer.is_some_and(|l|
        l.intersects(&RenderLayers::layer(0)) || l.intersects(&RenderLayers::layer(crate::sky::BODY_LAYER)))
}

