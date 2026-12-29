#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN
/// Serial platform adapter over shared native person inference.
@interface NativeDetector : NSObject
+ (NSString *)runtimeVersion;
- (NSString *)provider;
- (BOOL)providerFallback;
/// `identity` names the models of the directory: what CoreML made of them is kept under it.
- (nullable instancetype)initWithModelDirectory:(NSString *)directory
                                       identity:(NSString *)identity
                                          error:(NSError **)error;
- (nullable NSDictionary<NSString *, id> *)analyzeRGBA:(NSData *)rgba
                                                 width:(NSInteger)width
                                                height:(NSInteger)height
                                          personFilter:(NSDictionary<NSString *, id> *)filter
                                                 error:(NSError **)error;
@end
NS_ASSUME_NONNULL_END
