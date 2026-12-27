#import <Foundation/Foundation.h>

// Bounded JSON syntax additionally rejects duplicate decoded object keys.
id NativeStrictJSON(NSData *data);
BOOL NativeInteger(id value, int64_t minimum, int64_t maximum);
BOOL NativeKeys(NSDictionary *dictionary, NSArray<NSString *> *keys);
