//! Opt-in receiver for the original three Tesla effect surfaces only.
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::VertexAttributeValues,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
    shader::ShaderRef,
};
use fnv_util::sha256;
use nvf_assets::{NifMaterial, model::ModelCtx};
pub(crate) type TeslaMaterial = ExtendedMaterial<StandardMaterial, ArcLight>;
#[derive(Debug, Clone, Copy, Reflect, ShaderType)]
pub(crate) struct FXParameters {
    tint: Vec4,
    falloff: Vec4,
    shift_gain: Vec4,
}
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub(crate) struct ArcLight {
    #[uniform(100)]
    params: FXParameters,
    #[texture(101)]
    #[sampler(102)]
    shock: Handle<Image>,
    #[texture(103)]
    #[sampler(104)]
    palette: Handle<Image>,
}
impl MaterialExtension for ArcLight {
    fn fragment_shader() -> ShaderRef {
        "embedded://nvforever/f4pa_tesla.wesl".into()
    }
}
pub(crate) struct CheckedFxPlugin;
impl Plugin for CheckedFxPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var("NVF_F4PA_EXPERIMENTAL_TESLA").ok().as_deref() != Some("1") {
            return;
        }
        bevy::asset::embedded_asset!(app, "f4pa_tesla.wesl");
        app.add_plugins(MaterialPlugin::<TeslaMaterial>::default())
            .add_systems(Update, animate);
    }
}
fn animate(
    clock: Res<Time>,
    mut assets: ResMut<Assets<TeslaMaterial>>,
    draws: Query<&MeshMaterial3d<TeslaMaterial>>,
) {
    let Some(shift) = scroll(clock.elapsed_secs_f64()) else {
        return;
    };
    for h in &draws {
        if let Some(mut m) = assets.get_mut(&h.0) {
            let v = &mut m.extension.params.shift_gain;
            v.x = shift.x;
            v.y = shift.y;
        }
    }
}
pub(crate) enum DrawMaterial {
    Nif(Handle<NifMaterial>),
    Tesla(Handle<TeslaMaterial>),
}
fn image(
    models: &mut ModelCtx,
    roles: &[String],
    hash: &str,
    n: u32,
    repeat: bool,
) -> Option<Handle<Image>> {
    let k = format!("textures/f4paport/parts/{hash}.dds");
    if !roles.contains(&k) {
        return None;
    }
    let len = (n * n * 4 + 128) as usize;
    let bytes = models.data.vfs.read_at_most(&k, 8 << 20, 8 << 20)?.ok()?;
    if bytes.len() != len || sha256::hex(&bytes) != hash {
        return None;
    }
    // Hash seals size, single mip, BGRA8 masks and the exact source sampling layout.
    let mut v = Image::new(
        Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes[128..].to_vec(),
        if repeat {
            TextureFormat::Bgra8Unorm
        } else {
            TextureFormat::Bgra8UnormSrgb
        },
        RenderAssetUsages::default(),
    );
    let mode = if repeat {
        ImageAddressMode::Repeat
    } else {
        ImageAddressMode::ClampToEdge
    };
    v.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: mode,
        address_mode_v: mode,
        ..ImageSamplerDescriptor::linear()
    });
    Some(models.images.add(v))
}
const BOLTS: &str = "87c341dca243666af4ab6609fdf770aa9b106b8e689eba7579bf34bb11b88269";
const PALETTE: &str = "afdd2181ada6177aaac1a0677b2fa27d4f2ec00cec50b032d1448ba9cb56377a";
const PERIOD: f64 = 0.6666666865348816;
fn scroll(time: f64) -> Option<Vec2> {
    if !time.is_finite() || time < 0. {
        return None;
    }
    let phase = (time.rem_euclid(PERIOD) / PERIOD) as f32;
    Some(Vec2::new(3. * phase, phase))
}
fn expected(path: &str, shape: &str) -> Option<(usize, usize, usize)> {
    Some(match (path, shape) {
        ("meshes/f4paport/parts/t60_tesla/arm_left.nif", "Telsa_Left_ArmFX:0") => (867, 1350, 867),
        ("meshes/f4paport/parts/t60_tesla/arm_right.nif", "Telsa_Right_ArmFX:0") => (878, 1354, 0),
        ("meshes/f4paport/parts/t60_tesla/torso.nif", "Tesla_TorsoFX:0") => (384, 480, 384),
        _ => return None,
    })
}
pub(crate) fn material(
    models: &mut ModelCtx,
    assets: Option<&mut Assets<TeslaMaterial>>,
    role: &str,
    roles: &[String],
    shape: &nvf_assets::model::RigShape,
) -> Option<Option<DrawMaterial>> {
    let Some(expected) = expected(role, &shape.look.0) else {
        let m = models.materials.get(&shape.material)?;
        return (m.base.base_color_texture.is_some() && m.base.normal_map_texture.is_some())
            .then(|| Some(DrawMaterial::Nif(shape.material.clone())));
    };
    // An experimental bundle is safe to run with the experiment off; skip its FX surfaces.
    let Some(assets) = assets else {
        return Some(None);
    };
    let Some(mesh) = models.meshes.get(&shape.mesh) else {
        return Some(None);
    };
    let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(v)) => v.len(),
        None => 0,
        _ => return Some(None),
    };
    if (
        mesh.count_vertices(),
        mesh.indices().map_or(0, |indices| indices.len()),
        colors,
    ) != (expected.0, 3 * expected.1, expected.2)
        || mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_none()
        || mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_none()
    {
        return Some(None);
    }
    let (Some(shock), Some(palette)) = (
        image(models, roles, BOLTS, 1024, true),
        image(models, roles, PALETTE, 128, false),
    ) else {
        return Some(None);
    };
    let base = StandardMaterial {
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    };
    // shortcut: test shader remap axes and blending against the FO4 screenshot before enabling by default.
    let extension = ArcLight {
        params: FXParameters {
            tint: Vec4::new(0.28235295, 0.54509807, 0.95294124, 1.0),
            falloff: Vec4::new(0.25881907, 0.087155804, 1.0, 0.0),
            shift_gain: Vec4::new(0., 0., 8., 0.),
        },
        shock,
        palette,
    };
    Some(Some(DrawMaterial::Tesla(
        assets.add(ExtendedMaterial { base, extension }),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tesla_clock_and_donors() {
        assert_eq!(scroll(PERIOD / 2.), Some(Vec2::new(1.5, 0.5)));
        assert_eq!(scroll(PERIOD), Some(Vec2::ZERO));
        assert_eq!(scroll(f64::NAN), None);
        let arm = "meshes/f4paport/parts/t60_tesla/arm_left.nif";
        assert_eq!(expected(arm, "Telsa_Left_ArmFX:0"), Some((867, 1350, 867)));
        assert_eq!(expected(arm, "Telsa_Right_ArmFX:0"), None);
        assert_eq!(expected(arm, "ScreenGlowEffect:0"), None);
    }
}
