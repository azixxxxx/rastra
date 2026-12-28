#include "bp_mac_media_fx_private.h"
#include <stdio.h>

id<MTLTexture> bp_mac_scale_video_tex(BpMediaFxTarget *t, id<MTLCommandBuffer> cmd,
    id<MTLTexture> src, id<MTLTexture> dst) {
    NSUInteger w = dst.width, h = dst.height;
    if (w == 0 || h == 0 || src.width == 0 || src.height == 0 || t.scaleFailed) return src;
    if (t.scaleMode == BP_SCALE_STRETCH && src.width == w && src.height == h) return src;
    if (!t.scaledTex || t.scaledTex.width != w || t.scaledTex.height != h) {
        MTLTextureDescriptor *td = [MTLTextureDescriptor
            texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
        td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        td.storageMode = MTLStorageModePrivate;
        t.scaledTex = [t.queue.device newTextureWithDescriptor:td];
    }
    if (!t.scalePso || !t.scaleSamp) {
        static const char *kScaleMsl =
            "#include <metal_stdlib>\nusing namespace metal;\n"
            "vertex float4 v_vs(uint i[[vertex_id]]){\n"
            "  float2 p=float2(float((i<<1u)&2u),float(i&2u));return float4(p*2.0-1.0,0,1);}\n"
            "fragment float4 v_fs(float4 pos[[position]],constant float4 &u[[buffer(0)]],\n"
            "  constant float2 &r[[buffer(1)]],texture2d<float> tx[[texture(0)]],sampler sm[[sampler(0)]]){\n"
            "  float2 uv=pos.xy/r; float2 s=(uv-u.xy)/u.zw;\n"
            "  if(s.x<0.0||s.x>1.0||s.y<0.0||s.y>1.0)return float4(0,0,0,1);\n"
            "  return tx.sample(sm,s);}\n";
        MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
        sd.minFilter = MTLSamplerMinMagFilterLinear;
        sd.magFilter = MTLSamplerMinMagFilterLinear;
        if (!t.scaleSamp) t.scaleSamp = [t.queue.device newSamplerStateWithDescriptor:sd];
        NSError *err = nil;
        id<MTLLibrary> lib = t.scaleSamp ? [t.queue.device newLibraryWithSource:[NSString stringWithUTF8String:kScaleMsl]
            options:bp_mac_mtl_compile_options() error:&err] : nil;
        MTLRenderPipelineDescriptor *d = [[MTLRenderPipelineDescriptor alloc] init];
        d.vertexFunction = lib ? [lib newFunctionWithName:@"v_vs"] : nil;
        d.fragmentFunction = lib ? [lib newFunctionWithName:@"v_fs"] : nil;
        d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
        if (d.vertexFunction && d.fragmentFunction) {
            t.scalePso = [t.queue.device newRenderPipelineStateWithDescriptor:d error:&err];
        }
        if (!t.scalePso || !t.scaleSamp) {
            fprintf(stderr, "rastra: media scaler setup failed: %s\n", err.localizedDescription.UTF8String ?: "device");
            t.scaleFailed = YES;
            return src;
        }
    }
    if (!t.scaledTex) return src;
    float vr = (float)src.width / (float)src.height, tr = (float)w / (float)h;
    float rect[4] = { 0.0f, 0.0f, 1.0f, 1.0f };
    if (t.scaleMode == BP_SCALE_FILL) {
        if (vr > tr) { float sw = vr / tr; rect[0] = (1.0f - sw) * 0.5f; rect[2] = sw; }
        else { float sh = tr / vr; rect[1] = (1.0f - sh) * 0.5f; rect[3] = sh; }
    } else if (t.scaleMode == BP_SCALE_FIT) {
        if (vr > tr) { float sh = tr / vr; rect[1] = (1.0f - sh) * 0.5f; rect[3] = sh; }
        else { float sw = vr / tr; rect[0] = (1.0f - sw) * 0.5f; rect[2] = sw; }
    }
    float res[2] = { (float)w, (float)h };
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = t.scaledTex;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    [enc setRenderPipelineState:t.scalePso];
    [enc setFragmentBytes:rect length:sizeof(rect) atIndex:0];
    [enc setFragmentBytes:res length:sizeof(res) atIndex:1];
    [enc setFragmentTexture:src atIndex:0];
    [enc setFragmentSamplerState:t.scaleSamp atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    return t.scaledTex;
}
