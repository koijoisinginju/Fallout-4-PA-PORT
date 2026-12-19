//! Local fitted FO4 skin keeps its approved albedo but inherits the player's native EGT tint.
use bevy::{prelude::{Assets, Handle, Image}, render::render_resource::TextureFormat};
use fnv_actor::Appearance;
use nvf_assets::{actor::ActorCtx, texture::checked_image};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

const SCENE: &str = "private approved-scene migration disabled in the source-only fork";
const CACHE: &str = "2b8709b56e56096402ca4bd623e649b65ce01d05eaab4a266c6847fddc7d5c28";

#[derive(Deserialize)]
struct Proof {
    schema: String,
    scene_sha256: String,
    source_cache_sha256: String,
    maps: BTreeMap<String, MapDoc>,
}

#[derive(Deserialize)]
struct MapDoc { sha256: String, bytes: usize, mapped_texels: usize }

struct UvMap { side: u32, rows: Vec<[u16; 2]> }

fn fixed(path: &Path, len: usize) -> Option<Vec<u8>> {
    let m = fs::metadata(path).ok()?;
    if !m.is_file() || m.len() != len as u64 { return None; }
    let data = fs::read(path).ok()?;
    (data.len() == len).then_some(data)
}

fn map(dir: &Path, proof: &Proof, name: &str, side: u32) -> Option<UvMap> {
    let count = (side * side) as usize;
    let len = 12 + 4 * count;
    let doc = proof.maps.get(name)?;
    if doc.bytes != len || doc.mapped_texels == 0 || doc.mapped_texels >= count { return None; }
    let data = fixed(&dir.join(format!("{name}.uvmap")), len)?;
    if fnv_util::sha256::hex(&data) != doc.sha256 || &data[..8] != b"F4PATUV1" { return None; }
    let half = |at| u16::from_le_bytes([data[at], data[at + 1]]);
    if u32::from(half(8)) != side || u32::from(half(10)) != side { return None; }
    let rows: Vec<_> = (0..count).map(|i| [half(12 + i * 4), half(14 + i * 4)]).collect();
    if rows.iter().filter(|r| !r.contains(&u16::MAX)).count() != doc.mapped_texels
        || rows.iter().any(|r| r.contains(&u16::MAX) && *r != [u16::MAX; 2]) { return None; }
    Some(UvMap { side, rows })
}

fn maps() -> Option<&'static [UvMap; 3]> {
    static MAPS: OnceLock<Option<[UvMap; 3]>> = OnceLock::new();
    MAPS.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let base = package.join("F4PAPORT-v2");
        let dir = base.join("worn-skin").join("live-tint");
        let manifest = dir.join("live-tint.json");
        let len = fs::metadata(&manifest).ok()?.len();
        if len == 0 || len > 8_192 { return None; }
        let p: Proof = serde_json::from_slice(&fixed(&manifest, len as usize)?).ok()?;
        if p.schema != "F4PAPORT.worn-facegen/v1" || p.scene_sha256 != SCENE
            || p.source_cache_sha256 != CACHE || p.maps.len() != 3 { return None; }
        let desc = base.join("mesh-cache").join("approved-v2-cache.json");
        let desc_len = fs::metadata(&desc).ok()?.len();
        if desc_len == 0 || desc_len > 256 * 1024
            || fnv_util::sha256::hex(&fixed(&desc, desc_len as usize)?) != p.source_cache_sha256 { return None; }
        Some([map(&dir,&p,"hands",512)?, map(&dir,&p,"body",640)?, map(&dir,&p,"neck",640)?])
    }).as_ref()
}

// Input coordinates were mapped anatomically before they were quantized. EGT rows are
// bottom-first, just as the existing NIF shader expects. Outside the skin mask => zero.
fn project(source: &Image, map: &UvMap) -> Option<Image> {
    let s = &source.texture_descriptor;
    let w = s.size.width as usize;
    let h = s.size.height as usize;
    if w == 0 || h == 0 || w > 2048 || h > 2048 || s.format != TextureFormat::Rgba16Float
        || s.size.depth_or_array_layers != 1 || s.mip_level_count != 1 { return None; }
    let src = source.data.as_deref()?;
    if src.len() != w * h * 8 { return None; }
    let pixel = |x: usize, y: usize, c: usize| {
        let i = (y * w + x) * 8 + c * 2;
        half::f16::from_le_bytes([src[i], src[i + 1]]).to_f32()
    };
    let coord = |v: u16, d: usize| (f32::from(v) / 65534. * d as f32 - 0.5).clamp(0., (d - 1) as f32);
    let mut data = Vec::with_capacity(map.rows.len() * 8);
    for &[u, v] in &map.rows {
        if u == u16::MAX { data.extend_from_slice(&[0; 8]); continue; }
        let (x, y) = (coord(u, w), coord(v, h));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        for c in 0..3 {
            let lo = pixel(x0, y0, c) * (1. - fx) + pixel(x1, y0, c) * fx;
            let hi = pixel(x0, y1, c) * (1. - fx) + pixel(x1, y1, c) * fx;
            let value = lo * (1. - fy) + hi * fy;
            if !value.is_finite() { return None; }
            data.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
        }
        data.extend_from_slice(&[0; 2]);
    }
    checked_image(map.side, map.side, 1, TextureFormat::Rgba16Float, data).ok()
}

/// V1 source manifest has already validated and pinned this exact role. Parse
/// in memory, with no legacy tint proof or path lookup.
pub(super) fn project_owned(source:&Image,b:&[u8],slot:usize)->Option<Image>{
    let &(side,valid)= [(512u32,37219),(640,224781),(640,15061)].get(slot)?;
    if b.len()!=12+side as usize*side as usize*4 || &b[..8]!=b"F4PATUV1"
        || b[8..10]!=(side as u16).to_le_bytes() || b[10..12]!=(side as u16).to_le_bytes() {
        return None;
    }
    let rows = b[12..].chunks_exact(4).map(|r|
        [u16::from_le_bytes([r[0],r[1]]),u16::from_le_bytes([r[2],r[3]])]).collect::<Vec<_>>();
    if rows.iter().filter(|r|!r.contains(&u16::MAX)).count()!=valid
        || rows.iter().any(|r|r.contains(&u16::MAX) && *r!=[u16::MAX;2]) {return None;}
    project(source,&UvMap{side,rows})
}

pub(super) type Offsets = [Option<Handle<Image>>; 3];

pub(super) fn player_offsets(a: &Appearance, world: &crate::actors::ActorWorld, ctx: &mut ActorCtx) -> Offsets {
    let none = || std::array::from_fn(|_| None);
    let Some(maps) = maps() else { return none() };
    if a.female || !world.facegen_enabled { return none(); }
    let Some(fgts) = a.skin_fgts(world.race_facegen) else { return none() };
    let Some(body_egt) = a.body_egt.as_deref() else { return none() };
    // The marked atlas geometry was registered to the vanilla male texture layout.
    if !matches!(fnv_vfs::normalize(body_egt).as_str(),
        r"meshes\characters\_male\upperbodyhumanmale.egt" | r"meshes\characters\_male\upperbodymale.egt")
    { return none(); }
    let body = a.body_texture.as_deref().map(fnv_vfs::texture_path).as_deref() == Some(r"textures\characters\male\upperbodymale.dds");
    let hands = a.hand_texture.as_deref().map(fnv_vfs::texture_path).as_deref() == Some(r"textures\characters\male\handmale.dds");
    let Ok(mut facegen) = world.facegen.lock() else { return none() };
    let mut source = |egt: &str| {
        let egt = facegen.egt(&ctx.models.data, egt)?;
        crate::facegen::make_offset(&egt, &fgts).ok()
    };
    let native_body = body.then(|| source(body_egt)).flatten();
    // Match the native FNV pipeline: its left-hand EGT supplies both hand textures.
    let native_hand = hands.then(|| fnv_actor::resolve::hand_egt(body_egt,true)).flatten()
        .and_then(|p| source(&p));
    drop(facegen);
    let mut res = none();
    let images: &mut Assets<Image> = &mut ctx.models.images;
    for (i, source) in [native_hand.as_ref(), native_body.as_ref(), native_body.as_ref()].into_iter().enumerate() {
        res[i] = source.and_then(|s| project(s,&maps[i])).map(|i| images.add(i));
    }
    if res.iter().any(Option::is_some) {
        bevy::log::debug!("F4PAPORT fitted skin: player FaceGen maps hands={} body={} neck={}",
            res[0].is_some(), res[1].is_some(), res[2].is_some());
    }
    res
}

pub(super) fn slot_offset(offsets: &Offsets, asset: &str, slot: usize) -> Option<Handle<Image>> {
    let i = match (asset,slot) { ("mesh-18",0)=>0, ("mesh-19",0)=>1, ("mesh-19",1)=>2, _=>return None };
    offsets[i].clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapped_offset_keeps_texel_order_and_cloth_zero() {
        let px = |r| [half::f16::from_f32(r).to_le_bytes(),[0;2],[0;2],[0;2]].concat();
        let src = checked_image(2,2,1,TextureFormat::Rgba16Float,[px(100.),px(-50.),px(30.),px(7.)].concat()).unwrap();
        let map = UvMap {side:2, rows:vec![[0,0],[65534,65534],[32767,32767],[65535,65535]]};
        let dst = project(&src,&map).unwrap().data.unwrap();
        let read = |i: usize| half::f16::from_le_bytes([dst[i*8],dst[i*8+1]]).to_f32();
        assert_eq!([read(0),read(1),read(2),read(3)], [100.,7.,21.75,0.]);
    }
}
