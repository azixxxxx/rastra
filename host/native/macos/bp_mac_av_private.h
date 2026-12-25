#ifndef BLOODPAPER_MAC_AV_PRIVATE_H
#define BLOODPAPER_MAC_AV_PRIVATE_H
#include "bp_mac_internal.h"

// Selector-only declarations. Classes are resolved with NSClassFromString after dlopen.
@interface AVURLAsset : NSObject
+ (instancetype)URLAssetWithURL:(NSURL *)URL options:(NSDictionary *)options;
@end
@interface AVPlayerItem : NSObject
+ (instancetype)playerItemWithAsset:(AVURLAsset *)asset;
- (void)addOutput:(id)output;
- (void)removeOutput:(id)output;
@property (nonatomic) CMTime currentTime;
@end
@interface AVPlayerItemVideoOutput : NSObject
- (instancetype)initWithPixelBufferAttributes:(NSDictionary *)attributes;
- (BOOL)hasNewPixelBufferForItemTime:(CMTime)itemTime;
- (CVPixelBufferRef)copyPixelBufferForItemTime:(CMTime)itemTime itemTimeForDisplay:(CMTime *)outTime;
@end
@interface AVQueuePlayer : NSObject
@property (nonatomic) float rate;
@property (nonatomic) float volume;
@property (nonatomic) BOOL muted;
@property (nonatomic, strong) AVPlayerItem *currentItem;
- (void)play;
- (void)pause;
@end
@interface AVPlayerLooper : NSObject
+ (instancetype)playerLooperWithPlayer:(AVQueuePlayer *)player templateItem:(AVPlayerItem *)item;
@property (nonatomic, copy) NSArray<AVPlayerItem *> *loopingPlayerItems;
@end
@interface AVPlayerLayer : CALayer
+ (instancetype)playerLayerWithPlayer:(AVQueuePlayer *)player;
@property (nonatomic, copy) NSString *videoGravity;
@end
#endif
