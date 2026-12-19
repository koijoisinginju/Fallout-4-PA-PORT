// Experimental, private Tesla-only fork. Never imported by stock NifMaterial.
// BGEM GreyscaleToPaletteColor=true, GreyscaleToPaletteAlpha=false. Palette
// interpolation axes are an explicit test hypothesis, not a verified FO4 shader.
import bevy_pbr::{
    render::pbr_fragment::pbr_input_from_standard_material,
    render::forward_io::{VertexOutput, FragmentOutput},
    render::pbr_functions::premultiply_alpha,
    render::mesh_view_bindings::view,
};
struct FXParameters {
    tint: vec4<f32>,
    falloff: vec4<f32>,
    shift_gain: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> fx: FXParameters;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var shock: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var shock_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var gradient: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var gradient_sampler: sampler;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let input = pbr_input_from_standard_material(in,is_front);
    @if(VERTEX_UVS_A) let uv = in.uv + fx.shift_gain.xy;
    @if(!VERTEX_UVS_A) let uv = fx.shift_gain.xy;
    let light = textureSample(shock, shock_sampler, uv);
    // Use the linear UNORM grey level before display conversion. The palette
    // alpha is not the cutout; only the actual lightning mask controls coverage.
    let mapped = textureSampleLevel(gradient, gradient_sampler, vec2(light.g,light.a),0.0);
    let p = fx.falloff;
    let view_dir = normalize(view.world_position.xyz - in.world_position.xyz);
    let c = abs(dot(normalize(in.world_normal),view_dir));
    let attenuation = mix(p.w,p.z,clamp((c-p.y)/(p.x-p.y),0.0,1.0));
    // The stock Bevy input includes the authored vertex colour/alpha when present.
    let tint = input.material.base_color * fx.tint;
    var out: FragmentOutput;
    out.color = vec4(tint.rgb * mapped.rgb * fx.shift_gain.z, tint.a * light.a * attenuation);
    @if(PREMULTIPLY_ALPHA) out.color = premultiply_alpha(input.material.flags, out.color);
    return out;
}
