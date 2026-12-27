#import <Foundation/Foundation.h>

// Serial process-owned native analysis; no browser, credentials or storage mutation.
@interface NativeImageAnalysis : NSObject
- (instancetype)initWithResources:(NSString *)resources;
- (NSString *)readiness;
- (NSString *)analyze:(NSDictionary *)arguments;
- (NSString *)inspect:(NSDictionary *)arguments;
@end
