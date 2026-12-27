#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN
/// Complete bounded encoded-image verification; original bytes remain unchanged.
@interface NativeImageInspector : NSObject
+ (nullable NSDictionary<NSString *, NSNumber *> *)validateJPEG:(NSData *)data
                                                  maximumPixels:(NSInteger)maximum
                                                          error:(NSError **)error
    NS_SWIFT_NAME(validateJPEG(_:maximumPixels:));
+ (nullable NSDictionary<NSString *, NSNumber *> *)validatePNG:(NSData *)data
                                                 maximumPixels:(NSInteger)maximum
                                                         error:(NSError **)error
    NS_SWIFT_NAME(validatePNG(_:maximumPixels:));
@end
NS_ASSUME_NONNULL_END
