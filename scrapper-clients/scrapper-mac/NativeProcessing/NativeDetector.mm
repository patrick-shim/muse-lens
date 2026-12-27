#import "NativeDetector.h"
#include "YoloDetector.h"
#include <cmath>
#include <memory>

namespace processing = scrapper::processing;
namespace {
void setError(NSError **error) {
    if (error) *error = [NSError errorWithDomain:@"Scrapper.PersonInference" code:1
        userInfo:@{NSLocalizedDescriptionKey:@"Person inference could not be completed."}];
}
NSString *text(const std::string& value) { return [NSString stringWithUTF8String:value.c_str()]; }
bool share(id value) {
    return [value isKindOfClass:NSNumber.class] && CFGetTypeID((__bridge CFTypeRef)value) != CFBooleanGetTypeID() &&
        std::isfinite([value doubleValue]) && [value doubleValue] >= 0 && [value doubleValue] <= 1;
}
}

@implementation NativeDetector {
    std::unique_ptr<processing::YoloDetector> _detector;
}
+ (NSString *)runtimeVersion { return [NSString stringWithUTF8String:processing::YoloDetector::runtime_version()]; }
- (NSString *)provider { return _detector ? text(_detector->provider()) : @"onnx_cpu"; }
- (BOOL)providerFallback { return _detector && _detector->fallback(); }
- (instancetype)initWithModelDirectory:(NSString *)directory error:(NSError **)error {
    self = [super init];
    if (!self) return nil;
    try {
        const auto path = std::filesystem::path([[directory stringByAppendingPathComponent:@"yolo11n.onnx"] fileSystemRepresentation]);
        _detector = std::make_unique<processing::YoloDetector>(path);
        return self;
    } catch (...) { setError(error); return nil; }
}
- (NSDictionary<NSString *,id> *)analyzeRGBA:(NSData *)rgba width:(NSInteger)width height:(NSInteger)height
                              personFilter:(NSDictionary<NSString *,id> *)filter error:(NSError **)error {
    NSNumber *confidence = filter[@"confidence_threshold"], *uncertain = filter[@"uncertain_threshold"];
    NSString *device = filter[@"device"];
    if (!share(confidence) ||
        (uncertain && !(share(uncertain) && uncertain.doubleValue > 0 && uncertain.doubleValue < confidence.doubleValue)) ||
        ![device isKindOfClass:NSString.class] || ![@[@"auto",@"cpu"] containsObject:device] || width <= 0 || height <= 0) {
        setError(error); return nil;
    }
    processing::Thresholds thresholds{confidence.floatValue, std::nullopt};
    // What every report says about the values it was made with.
    NSMutableDictionary *component = [@{@"component":@"yolo11_person", @"confidence_threshold":confidence,
        @"model_verified":@YES} mutableCopy];
    if (uncertain) { thresholds.uncertain = uncertain.floatValue; component[@"uncertain_threshold"] = uncertain; }
    try {
        auto result = _detector->infer({static_cast<const std::uint8_t*>(rgba.bytes), rgba.length,
            std::size_t(width),std::size_t(height)},thresholds.lowest(),
            [device isEqual:@"cpu"] ? processing::Device::Cpu : processing::Device::Auto);
        NSMutableArray *detections = [NSMutableArray array];
        for (const auto& box : result.people) [detections addObject:@{@"score":@(box.score),
            @"bbox_xywh":@[@(box.x),@(box.y),@(box.width),@(box.height)]}];
        NSString *decision = text(processing::name(processing::judge(result.people, thresholds)));
        const float score = result.people.empty() ? 0 : result.people.front().score;
        [component addEntriesFromDictionary:@{@"state":@"ok",@"decision":decision,@"score":@(score),
            @"detection_count":@(detections.count),@"detections":detections,@"error_type":NSNull.null}];
        return @{@"decision":decision,@"had_error":@NO,@"provider":text(result.provider),
            @"provider_fallback":@(result.fallback),@"components":@[component]};
    } catch (...) {
        [component addEntriesFromDictionary:@{@"state":@"error",@"decision":@"uncertain",@"score":NSNull.null,
            @"detection_count":@0,@"detections":@[],@"error_type":@"native_inference_failed"}];
        return @{@"decision":@"uncertain",@"had_error":@YES,@"provider":self.provider,
            @"provider_fallback":@(self.providerFallback),@"components":@[component]};
    }
}
@end
