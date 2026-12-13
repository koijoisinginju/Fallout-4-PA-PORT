//! Load the locally generated reference payload only from an already validated
//! F4PAPORT QA package. Do not use the public/provisional offline candidate.
use super::{f4paport_v2_mesh::{Manifest, MaterialDoc, Shape, ShapeDoc},
    f4paport_v2_render_mesh::Boundary};
use bevy::{log::{info,warn},asset::RenderAssetUsages, image::{CompressedImageFormats, ImageSampler, ImageType},
    math::{Affine3A, Mat4}, prelude::{Assets, Color, Image, StandardMaterial}};
use nvf_assets::{NifMaterial, nif_material::NifSurface};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

const SCENE: &str="private approved-scene migration disabled in the source-only fork";
const SCOPE: &str="F4PAPORT.local-v2-vertical/v1";
#[derive(Deserialize)]
struct Index { schema: String, source_sha256: String, purpose: String }
#[derive(Deserialize)]
struct LocalProof { schema:String, source_sha256:String }
#[derive(Deserialize)]
struct HandoffIndex { schema:String, scene_sha256:String, samples_per_frame:usize,
    handoffs:BTreeMap<String,BTreeMap<String,BoundaryDoc>> }
#[derive(Deserialize)]
struct BoundaryDoc { path:String, vertices:usize, rows:usize, bytes:usize }
#[derive(Deserialize)]
struct FrameBasis { model_basis: [[f32;4];4] }
pub(super) struct CachedShape {
    pub(super) doc:ShapeDoc,
    pub(super) geo:Shape,
    pub(super) before_253:Option<Boundary>,
    pub(super) before_460:Option<Boundary>,
}
pub(super) struct Cache {
    pub(super) shapes:BTreeMap<String,CachedShape>,
    pub(super) model_basis:Affine3A,
    texture_bytes:BTreeMap<String,Vec<u8>>,
}
static CACHE:OnceLock<Option<Cache>>=OnceLock::new();
fn read(path:&Path, limit:u64)->Option<Vec<u8>> {
    let m=fs::metadata(path).ok()?;
    if !m.is_file() || m.len()==0 || m.len()>limit {return None;}
    let b=fs::read(path).ok()?;
    (b.len() as u64==m.len()).then_some(b)
}
fn by_name(folder:&Path,name:&str,limit:u64)->Option<Vec<u8>> {
    if name.is_empty() || name.len()>64 || !name.bytes().all(|c|c.is_ascii_alphanumeric() || [b'-',b'_',b'.'].contains(&c)) || name.contains("..") {return None;}
    read(&folder.join(name),limit)
}
// Optional QA color-only output made from the user's installed vanilla FNV hand DDS.
// The caller is already inside the verified ABI 3 local package. Never replace
// approved pose, UV, normal, other materials, or transition entries.
#[derive(Deserialize)]
struct HandToneDoc {
    schema: String,
    scene_sha256: String,
    source_cache_sha256: String,
    slot: String,
    asset_id: String,
    method: String,
    source_member: String,
    original_image: String,
    normal_image: String,
    generated_image: String,
    original_diffuse_sha256: String,
    normal_sha256: String,
    generated_sha256: String,
    runtime_facegen: bool,
}

fn worn_hand_color(
    base: &Path,
    cache_doc: &[u8],
    shapes: &BTreeMap<String,CachedShape>,
    texture_bytes: &BTreeMap<String,Vec<u8>>,
) -> Option<Vec<u8>> {
    let folder=base.join("worn-skin");
    let tone:HandToneDoc=serde_json::from_slice(&by_name(&folder,"approved-hand-tone.json",8192)?).ok()?;
    let digest=fnv_util::sha256::hex;
    if tone.schema!="F4PAPORT.worn-hand-tone/v1" || tone.scene_sha256!=SCENE
        || tone.source_cache_sha256!=digest(cache_doc)
        || tone.slot!="mesh-18" || tone.asset_id!="BaseMaleHands_reduced:0"
        || tone.method!="neutral-fnv-uv-island-linear-median/v1"
        || tone.source_member!="textures/characters/male/handmale.dds" || tone.runtime_facegen
        || tone.original_image!="image-003.png" || tone.normal_image!="image-004.png"
        || tone.generated_image!="hand-color.png"
    {return None;}
    let hands=&shapes.get(&tone.slot)?.doc;
    let [material]=hands.materials.as_slice() else {return None;};
    if hands.role!="courier-worn" || hands.asset_id!=tone.asset_id
        || material.name!="FO4 native | basehumanmaleskinhands" || material.images.len()!=2
        || !material.images.iter().any(|i| i.file==tone.original_image && i.space=="sRGB")
        || !material.images.iter().any(|i| i.file==tone.normal_image && i.space=="Non-Color")
        || shapes.values().flat_map(|s| &s.doc.materials).flat_map(|m| &m.images)
            .filter(|i| i.file==tone.original_image).count()!=1
    {return None;}
    let original=texture_bytes.get(&tone.original_image)?;
    let normal=texture_bytes.get(&tone.normal_image)?;
    let color=by_name(&folder,&tone.generated_image,32<<20)?;
    if digest(original)!=tone.original_diffuse_sha256 || digest(normal)!=tone.normal_sha256
        || digest(&color)!=tone.generated_sha256 || color.get(..24)?!=original.get(..24)?
    {return None;}
    // Refuse a broken optional PNG without losing the approved base cache.
    Image::from_buffer(&color,ImageType::Extension("png"),CompressedImageFormats::NONE,true,
        ImageSampler::Default,RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD).ok()?;
    Some(color)
}

fn local(root:&Path)->Option<Cache> {
    let proof:LocalProof=serde_json::from_slice(&read(&root.join("F4PAPORT-local-v2.json"),1024)?).ok()?;
    if proof.schema!=SCOPE || proof.source_sha256!=SCENE {return None;}
    let base=root.join("F4PAPORT-v2");
    let index:Index=serde_json::from_slice(&read(&base.join("approved-f4paport-scene.json"),4096)?).ok()?;
    if index.schema!="F4PAPORT.local-scene/v1" || index.source_sha256!=SCENE || index.purpose!="local-scene-data-not-activation" {return None;}
    let mesh=base.join("mesh-cache"); let hand=base.join("handoffs");
    let cache_doc=read(&mesh.join("approved-v2-cache.json"),2<<20)?;
    let m=Manifest::decode(&cache_doc).ok()?;
    let h:HandoffIndex=serde_json::from_slice(&read(&hand.join("approved-handoffs.json"),2<<20)?).ok()?;
    if h.schema!="F4PAPORT.handoffs/v1" || h.scene_sha256!=SCENE || h.samples_per_frame!=64
        || h.handoffs.get("252")?.len()!=12 || h.handoffs.get("459")?.len()!=10 || h.handoffs.len()!=2 {return None;}
    let mut shapes=BTreeMap::new(); let mut texture_bytes=BTreeMap::new();
    for (name,d) in m.meshes {
        let geo=Shape::decode(&d,&by_name(&mesh,&d.topology,1<<20)?,&by_name(&mesh,&d.uv,1<<20)?,&by_name(&mesh,&d.samples,128<<20)?).ok()?;
        let early=d.asset_id=="BaseMaleHands_reduced:0";
        let get_boundary=|frame:&str, expected:bool|->Option<Option<Boundary>> {
            let bd=h.handoffs.get(frame)?.get(&name);
            if !expected {return bd.is_none().then_some(None);}
            let bd=bd?;
            if bd.path!=format!("f{frame}-{name}.p6") || bd.vertices!=d.vertex_count || bd.rows!=65 || bd.bytes!=bd.vertices*65*24 {return None;}
            let bytes=by_name(&hand,&bd.path,8<<20)?;
            if bytes.len()!=bd.bytes {return None;}
            Some(Some(Boundary::decode(d.vertex_count,&bytes).ok()?))
        };
        let before_253=get_boundary("252",d.role=="courier-transition" || early)?;
        let before_460=get_boundary("459",d.role=="courier-worn")?;
        for mat in &d.materials {
            for img in &mat.images {
                if !texture_bytes.contains_key(&img.file) {
                    if !img.file.ends_with(".png") {return None;}
                    let p=by_name(&mesh,&img.file,32<<20)?;
                    let dim=|a:usize| u32::from_be_bytes(p[a..a+4].try_into().unwrap());
                    if p.len()<24 || p[..8]!=[137,80,78,71,13,10,26,10] || p[12..16]!=*b"IHDR" || ![dim(16),dim(20)].into_iter().all(|n|(1..=4096).contains(&n)) {return None;}
                    texture_bytes.insert(img.file.clone(),p);
                }
            }
        }
        shapes.insert(name,CachedShape { doc:d, geo,before_253,before_460 });
    }
    let b:FrameBasis=serde_json::from_slice(&read(&root.join("inner-worn-skin.json"),16<<20)?).ok()?;
    let b=Mat4::from_cols_array_2d(&b.model_basis).transpose();
    if !b.is_finite() || (b.determinant()-1.0).abs()>0.001 {return None;}
    if base.join("worn-skin").exists() {
        if let Some(color)=worn_hand_color(&base,&cache_doc,&shapes,&texture_bytes) {
            texture_bytes.insert("image-003.png".into(),color);
            info!("F4PAPORT worn hands: local neutral FNV albedo on the approved FO4 UV; native normals retained");
        } else {
            warn!("F4PAPORT worn hands: optional color data rejected; keeping approved original material");
        }
    }
    Some(Cache{shapes,model_basis:Affine3A::from_mat4(b),texture_bytes})
}
pub(super) fn get()->Option<&'static Cache> {
    // The configured package is process-stable. Do not cache a pre-configuration miss.
    let (_,package)=crate::fo4_port::active()?;
    if !package.join("F4PAPORT-local-v2.json").is_file() { return None; }
    CACHE.get_or_init(||{
        #[derive(Deserialize)] struct ReceiptGate { package_abi:u32, asset_level:String }
        let receipt=read(&package.join("F4PAPORT-prepare.json"),256<<10)
            .and_then(|data|serde_json::from_slice::<ReceiptGate>(&data).ok());
        if !receipt.is_some_and(|r|r.package_abi==3 && r.asset_level=="local-v2-vertical") {
            warn!("F4PAPORT local v2 disabled: expected local-v2-vertical ABI 3 receipt");
            return None;
        }
        let build=match fnv_install::fo4_port::verified_build_id(package) {
            Ok(id)=>id,
            Err(e)=>{ warn!("F4PAPORT local v2 disabled: package verification failed: {e}");return None; }
        };
        let cache=local(package);
        if cache.is_some() {
            info!("F4PAPORT local v2 package verified and evaluated cache selected: {build:?}");
        } else {
            warn!("F4PAPORT local v2 disabled: approved scene cache validation failed");
        }
        cache
    }).as_ref()
}
pub(crate) fn ready()->bool {get().is_some()}
impl Cache {
    pub(super) fn material(&self,doc:&MaterialDoc, images:&mut Assets<Image>)->Option<NifMaterial> {
        let mut color=None; let mut normal=None;
        for d in &doc.images {
            let srgb=d.space=="sRGB";
            let image=Image::from_buffer(self.texture_bytes.get(&d.file)?,ImageType::Extension("png"),
                CompressedImageFormats::NONE,srgb,ImageSampler::Default,
                RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD).ok()?;
            let slot=if srgb { &mut color } else if d.space=="Non-Color" { &mut normal } else {return None;};
            if slot.is_some(){return None;}
            *slot=Some(image);
        }
        let c=if color.is_some() {Color::WHITE} else {Color::linear_rgba(doc.diffuse[0],doc.diffuse[1],doc.diffuse[2],doc.diffuse[3])};
        Some(NifMaterial {base:StandardMaterial {base_color:c,base_color_texture:color.map(|img|images.add(img)),
            normal_map_texture:normal.map(|img|images.add(img)),perceptual_roughness:0.7,..Default::default()},
            extension:NifSurface::default()})
    }
}
