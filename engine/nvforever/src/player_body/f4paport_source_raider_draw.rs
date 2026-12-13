//! Source-only Raider skin and hands. No visibility switch or VFS proof here.
use super::f4paport_v2_render_mesh::put_in_actor_space;
use bevy::{asset::RenderAssetUsages, image::CompressedImageFormats, math::{Affine3A,Mat4,Vec3},
    mesh::PrimitiveTopology, prelude::*, render::render_resource::TextureFormat};
use fnv_install::fo4_port::source_contract::{Candidate,raider::{RaiderLiner},fitted::FittedMesh};
use nvf_assets::{nif_material::NifSurface, model::ModelCtx, NifMaterial};

fn rows(m:Mat4)->[[f32;4];3] {
    let x=m.to_cols_array_2d();
    std::array::from_fn(|i|std::array::from_fn(|j|x[j][i]))
}

pub(super) fn liner_surface(input:&RaiderLiner, palette:&[Option<Mat4>;110]) -> Option<Vec<[f32;6]>> {
    input.evaluate_in_native_basis(|j|palette.get(j)?.map(rows))
}

fn hand_surface(input:&FittedMesh,palette:&[Option<Mat4>;110])->Option<Vec<[f32;6]>> {
    if input.id!=18 || input.joints!=[22,16] || input.inverse.len()!=2 {return None;}
    let form=|i:usize|palette.get(input.joints[i])?.map(|m|m*Mat4::from_cols_array(&input.inverse[i]).transpose());
    let turn=[form(0)?,form(1)?];
    if turn.iter().any(|m|!m.is_finite() || m.determinant()<=1e-8){return None;}
    // These are single-owner hand vertices, using the same typed native
    // bind as the f253 replay. Neither witness mesh 19 nor 20 is drawable.
    let data=input.bind_row(504)?;
    let mut out=Vec::with_capacity(input.vertices);
    for (p,w) in data.zip(input.weights.chunks_exact(2)) {
        let slot=match w {[a,b] if *a==1. && *b==0. => 0,[a,b] if *a==0. && *b==1. => 1,_=>return None};
        let v=turn[slot].transform_point3(Vec3::from(p));
        if !v.is_finite(){return None;}
        out.push([v.x,v.y,v.z,0.,0.,0.]);
    }
    (out.len()==input.vertices).then_some(out)
}

fn hand_normals(input:&FittedMesh,out:&mut [[f32;6]])->Option<()> {
    // Source hand normals use the original polygons, weighted by the
    // internal corner angle; UV splits and original point IDs stay separate.
    let mut n=vec![Vec3::ZERO;out.len()];
    let pos=|i:usize|Vec3::new(out[i][0],out[i][1],out[i][2]);
    for f in &input.faces {
        let [a,b,c]=[f[0] as usize,f[1] as usize,f[2] as usize];
        if [a,b,c].iter().any(|&i|i>=out.len()){return None;}
        let orient=(pos(b)-pos(a)).cross(pos(c)-pos(a)).try_normalize()?;
        for (i,j,k) in [(a,b,c),(b,c,a),(c,a,b)] {
            let x=pos(j)-pos(i);let z=pos(k)-pos(i);
            if x.length()<1e-10 || z.length()<1e-10 {return None;}
            n[i]+=orient*x.cross(z).length().atan2(x.dot(z));
        }
    }
    for (r,n) in out.iter_mut().zip(n) {
        r[3..].copy_from_slice(&n.try_normalize()?.to_array());
    }
    Some(())
}

fn make_mesh(rows:&[[f32;6]],corners:impl IntoIterator<Item=(usize,[f32;2])>)->Option<Mesh>{
    let mut positions=Vec::new();
    let mut normals=Vec::new();
    let mut uv=Vec::new();
    for (i,coord) in corners {
        let &[x,y,z,nx,ny,nz]=rows.get(i)?;
        positions.push([x,y,z]);normals.push([nx,ny,nz]);uv.push(coord);
    }
    if positions.is_empty(){return None;}
    let mut mesh=Mesh::new(PrimitiveTopology::TriangleList,RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION,positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL,normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0,uv);
    mesh.generate_tangents().ok()?;
    Some(mesh)
}

/// Build the two approved closed meshes from one selected source palette.
/// Coordinates are transformed once; no legacy full body, extra cuff or face mesh.
pub(super) fn closed_meshes(package:&Candidate,palette:&[Option<Mat4>;110],actor:&GlobalTransform,
    frame:&GlobalTransform,basis:Affine3A)->Option<[Mesh;2]> {
    let liner=package.closed_raider_liner();
    let input=&package.fitted_spawn_inputs().meshes[0];
    let mut lr=liner_surface(liner,palette)?;
    let mut hr=hand_surface(input,palette)?;
    hand_normals(input,&mut hr)?;
    let order=|r:bool| if r {[0,2,1]} else {[0,1,2]};
    let l=order(put_in_actor_space(&mut lr,actor,frame,basis).ok()?);
    let h=order(put_in_actor_space(&mut hr,actor,frame,basis).ok()?);
    let mesh_l=make_mesh(&lr,liner.triangles.iter().flat_map(|f|
        l.into_iter().map(move |i| {let k=f[i] as usize;(k,liner.vertices[k].native_uv)})))?;
    let mesh_h=make_mesh(&hr,input.faces.iter().flat_map(|f|
        h.into_iter().map(move |i| {let [u,v]=input.uv[f[i+3] as usize];(f[i] as usize,[u,1.-v])})))?;
    Some([mesh_h,mesh_l])
}

fn source_bc5(data:&[u8])->Option<(u32,u32,Vec<[f32;2]>)> {
    let d=fnv_dds::Dds::parse(data).ok()?;
    if d.format!=fnv_dds::Format::Bc5U || d.header.width!=1024 || d.header.height!=1024 {return None;}
    let p=fnv_dds::decode_bc5(d.format,d.header.width,d.header.height,d.levels.first()?.first()?)?;
    Some((d.header.width,d.header.height,p))
}

/// Original BGSM/D/N/S verified by the shared reader. Repack the original
/// R reflectance / G gloss to the engine sampling channels in memory only.
pub(super) fn material(package:&Candidate,models:&mut ModelCtx)->Result<Handle<NifMaterial>,String> {
    let src=package.closed_raider_liner();
    let bc=models.formats.as_deref().is_some_and(|f| f.0.contains(CompressedImageFormats::BC));
    let diffuse=nvf_assets::texture::dds_image_top(&src.diffuse_dds,true,bc)?;
    let (w,h,n)=source_bc5(&src.normal_dds).ok_or("original Raider BC5 normal decode failed")?;
    let (sw,sh,s)=source_bc5(&src.specular_dds).ok_or("original Raider BC5 reflectance/gloss decode failed")?;
    let to_byte=|x:f32|(x.clamp(0.,1.)*255.).round() as u8;
    let normal=n.into_iter().flat_map(|[r,g]| {
        let [x,y]=[2.*r-1.,2.*g-1.];
        let z=(1.-x*x-y*y).max(0.).sqrt();
        [to_byte(r),to_byte(g),to_byte(0.5*z+0.5),255]
    }).collect::<Vec<_>>();
    let spec=s.into_iter().flat_map(|[r,g]|[255,to_byte(1.-g),0,to_byte(r)]).collect::<Vec<_>>();
    let normal=nvf_assets::texture::checked_image(w,h,1,TextureFormat::Rgba8Unorm,normal)?;
    let spec=nvf_assets::texture::checked_image(sw,sh,1,TextureFormat::Rgba8Unorm,spec)?;
    let d=models.images.add(diffuse);
    let n=models.images.add(normal);
    let s=models.images.add(spec);
    Ok(models.materials.add(NifMaterial {base:StandardMaterial{
        base_color_texture:Some(d),normal_map_texture:Some(n),
        // One DirectX green conversion as in stock NIF materials, not a UV flip.
        flip_normal_map_y:true,metallic_roughness_texture:Some(s.clone()),
        specular_texture:Some(s),perceptual_roughness:1.,reflectance:2.,metallic:0.,
        ..Default::default()
    },extension:NifSurface::default()}))
}

pub(super) fn hand_material(package:&Candidate,models:&mut ModelCtx,offset:Handle<Image>)
    -> Result<Handle<NifMaterial>,String>{
    use bevy::image::{ImageSampler,ImageType};
    let data=package.fitted_spawn_inputs();
    let png=|b:&[u8],srgb:bool|Image::from_buffer(b,ImageType::Extension("png"),
        CompressedImageFormats::NONE,srgb,ImageSampler::Default,
        RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD)
        .map_err(|_|"original native hand material decode failed".to_owned());
    let d=models.images.add(png(&data.diffuse[0],true)?);
    let n=models.images.add(png(&data.normal[0],false)?);
    // Runtime inputs are the separately verified neutral hand atlas and
    // palette tint, not Raider cloth tint and not the Courier body atlas.
    Ok(models.materials.add(NifMaterial{base:StandardMaterial{
        base_color_texture:Some(d),normal_map_texture:Some(n),perceptual_roughness:0.7,
        ..Default::default()
    },extension:NifSurface{facegen_offset:Some(offset),..Default::default()}}))
}
