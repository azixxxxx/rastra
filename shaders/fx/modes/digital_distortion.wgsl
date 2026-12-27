// MIT - Rastra v2.3.0 FX Mode 86: `digital_distortion` (stub; replace in feat/v230-fx-digital_distortion)
fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let phase = select(0.0, sin(ctx.time * 1.5 + ctx.uv.x * 6.2831853) * 0.04 * ctx.motion, ctx.motion > 0.0001);
    return clamp(ctx.rgb + vec3<f32>(phase), vec3<f32>(0.0), vec3<f32>(1.0));
}
