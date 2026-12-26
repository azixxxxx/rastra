#ifndef RASTRA_MAC_SCENE_PRIVATE_H
#define RASTRA_MAC_SCENE_PRIVATE_H

#include "bp_mac_internal.h"

typedef struct BpSceneColor {
    float r;
    float g;
    float b;
    float a;
} BpSceneColor;

@interface BpMacSceneLayer : NSObject
@property (nonatomic, strong) id<MTLTexture> texture;
@property (nonatomic, assign) CGRect rect;
@property (nonatomic, assign) BpSceneColor color;
@property (nonatomic, assign) float parallaxX;
@property (nonatomic, assign) float parallaxY;
@property (nonatomic, assign) float alpha;
@property (nonatomic, assign) BOOL additive;
@end

@interface BpMacScene : NSObject
@property (nonatomic, strong) id<MTLDevice> device;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLRenderPipelineState> normalPso;
@property (nonatomic, strong) id<MTLRenderPipelineState> additivePso;
@property (nonatomic, strong) id<MTLRenderPipelineState> normalBgraPso;
@property (nonatomic, strong) id<MTLRenderPipelineState> additiveBgraPso;
@property (nonatomic, strong) id<MTLSamplerState> sampler;
@property (nonatomic, strong) NSMutableArray<BpMacSceneLayer *> *layers;
@property (nonatomic, assign) MTLClearColor clear;
@property (nonatomic, assign) float orthoW;
@property (nonatomic, assign) float orthoH;
@property (nonatomic, assign) float parallaxAmount;
@property (nonatomic, assign) BOOL parallaxEnabled;
@property (nonatomic, assign) BOOL staticFrame;
@end

BpErr bp_mac_scene_load_file(NSString *path, BpMacScene **out);

#endif
