#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN
/// Serial platform adapter over shared native person inference.
@interface NativeDetector : NSObject
+ (NSString *)runtimeVersion;
- (NSString *)provider;
- (BOOL)providerFallback;
- (nullable instancetype)initWithModelDirectory:(NSString *)directory error:(NSError **)error;
- (nullable NSDictionary<NSString *, id> *)analyzeRGBA:(NSData *)rgba
                                                 width:(NSInteger)width
                                                height:(NSInteger)height
                                          personFilter:(NSDictionary<NSString *, id> *)filter
                                                 error:(NSError **)error;
@end
NS_ASSUME_NONNULL_END
