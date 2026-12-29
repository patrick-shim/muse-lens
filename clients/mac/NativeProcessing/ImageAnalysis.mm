#import "ImageAnalysis.h"
#import "NativeDetector.h"
#import "NativeImageInspector.h"
#import "StrictJSON.h"
#import <CommonCrypto/CommonDigest.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <fcntl.h>
#include <stdexcept>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>
#include <zlib.h>

namespace {
constexpr size_t maximumBytes = 52428800;
NSString *const manifestSHA256 = @"a37e57aaed8f2e3905be70c2566ae0f94aec2249bd0b3d5ef5c0b722abbace8d";
NSString *const modelManifest = @"404d0f22e8c3369653e9f4b51cfc70a0516197f6f9b5608e14bc0740a904b5ec";
NSString *const analyzerVersion = @"native-yolo11-person-v2";
NSString *const decisionVersion = @"person-only-confidence-v2";
NSString *const uncertainDecisionVersion = @"person-or-uncertain-confidence-v3";
void require(bool value) { if (!value) throw std::runtime_error("processing_failed"); }
template<class T> struct CFValue {
    T value;
    explicit CFValue(T item) : value(item) {}
    ~CFValue() { if (value) CFRelease(value); }
    CFValue(const CFValue &) = delete;
    CFValue &operator=(const CFValue &) = delete;
};
struct Descriptor {
    int value;
    explicit Descriptor(int fd) : value(fd) {}
    ~Descriptor() { if (value >= 0) close(value); }
    Descriptor(const Descriptor &) = delete;
};
bool matches(NSString *text, NSString *pattern) {
    return [text isKindOfClass:NSString.class] && [text rangeOfString:pattern options:NSRegularExpressionSearch].location != NSNotFound;
}
NSString *hash(NSData *data) {
    require(data.length <= UINT32_MAX);
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(data.bytes, static_cast<CC_LONG>(data.length), digest);
    char result[CC_SHA256_DIGEST_LENGTH * 2 + 1];
    for (size_t i = 0; i < CC_SHA256_DIGEST_LENGTH; ++i) snprintf(result + i * 2, 3, "%02x", digest[i]);
    return [NSString stringWithUTF8String:result];
}
NSString *json(NSDictionary *document) {
    require([NSJSONSerialization isValidJSONObject:document]);
    NSData *data = [NSJSONSerialization dataWithJSONObject:document options:NSJSONWritingSortedKeys | NSJSONWritingWithoutEscapingSlashes error:nil];
    require(data && data.length <= 65536);
    NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    require(text != nil); return text;
}
NSData *readFile(NSString *path, size_t maximum, bool privateFile) {
    require([path isKindOfClass:NSString.class] && [path hasPrefix:@"/"] && [path lengthOfBytesUsingEncoding:NSUTF8StringEncoding] <= 4096 &&
            [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound);
    NSArray<NSString *> *components = [path componentsSeparatedByString:@"/"];
    require(components.count > 1);
    for (NSUInteger i = 1; i < components.count; ++i)
        require(components[i].length > 0 && ![components[i] isEqual:@"."] && ![components[i] isEqual:@".."]);
    Descriptor directory(open("/", O_RDONLY | O_DIRECTORY | O_CLOEXEC)); require(directory.value >= 0);
    for (NSUInteger i = 1; i + 1 < components.count; ++i) {
        int next = openat(directory.value, components[i].fileSystemRepresentation, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        require(next >= 0); close(directory.value); directory.value = next;
    }
    struct stat parent{};
    require(fstat(directory.value, &parent) == 0);
    if (privateFile) require(parent.st_uid == geteuid() && (parent.st_mode & 0077) == 0);
    const char *leaf = components.lastObject.fileSystemRepresentation;
    Descriptor file(openat(directory.value, leaf, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)); require(file.value >= 0);
    struct stat before{}, after{}, visible{};
    require(fstat(file.value, &before) == 0 && S_ISREG(before.st_mode) && before.st_size > 0 && uint64_t(before.st_size) <= maximum);
    if (privateFile) require(before.st_uid == geteuid() && (before.st_mode & 0077) == 0 && before.st_nlink == 1);
    NSMutableData *data = [NSMutableData data]; std::array<uint8_t, 65536> chunk{};
    while (true) {
        ssize_t count = read(file.value, chunk.data(), chunk.size());
        if (count < 0 && errno == EINTR) continue;
        require(count >= 0); if (count == 0) break;
        require(data.length + size_t(count) <= maximum); [data appendBytes:chunk.data() length:size_t(count)];
    }
    require(fstat(file.value, &after) == 0 && fstatat(directory.value, leaf, &visible, AT_SYMLINK_NOFOLLOW) == 0 &&
            visible.st_dev == before.st_dev && visible.st_ino == before.st_ino &&
            data.length == uint64_t(before.st_size) && before.st_dev == after.st_dev && before.st_ino == after.st_ino &&
            before.st_size == after.st_size && before.st_mtimespec.tv_sec == after.st_mtimespec.tv_sec &&
            before.st_mtimespec.tv_nsec == after.st_mtimespec.tv_nsec && before.st_ctimespec.tv_sec == after.st_ctimespec.tv_sec &&
            before.st_ctimespec.tv_nsec == after.st_ctimespec.tv_nsec);
    return data;
}
uint64_t be32(const uint8_t *bytes) {
    return uint64_t(bytes[0]) << 24 | uint64_t(bytes[1]) << 16 | uint64_t(bytes[2]) << 8 | bytes[3];
}
uint64_t le32(const uint8_t *bytes) {
    return uint64_t(bytes[0]) | uint64_t(bytes[1]) << 8 | uint64_t(bytes[2]) << 16 | uint64_t(bytes[3]) << 24;
}
void verifyPNG(NSData *data) {
    const auto *bytes = static_cast<const uint8_t *>(data.bytes);
    size_t offset = 8; bool header = false, pixels = false;
    while (offset + 12 <= data.length) {
        size_t length = be32(bytes + offset); require(length <= data.length - offset - 12);
        for (size_t i = offset + 4; i < offset + 8; ++i)
            require((bytes[i] >= 'A' && bytes[i] <= 'Z') || (bytes[i] >= 'a' && bytes[i] <= 'z'));
        require(crc32(0, bytes + offset + 4, uInt(length + 4)) == be32(bytes + offset + 8 + length));
        bool ihdr = memcmp(bytes + offset + 4, "IHDR", 4) == 0;
        if (!header) { require(ihdr && length == 13); header = true; } else require(!ihdr);
        if (memcmp(bytes + offset + 4, "IDAT", 4) == 0 && length > 0) pixels = true;
        if (memcmp(bytes + offset + 4, "IEND", 4) == 0) {
            require(length == 0 && header && pixels && offset + 12 == data.length); return;
        }
        offset += 12 + length;
    }
    throw std::runtime_error("processing_failed");
}
void verifyContainer(NSData *data) {
    const auto *bytes = static_cast<const uint8_t *>(data.bytes);
    if (data.length >= 12 && memcmp(bytes, "RIFF", 4) == 0 && memcmp(bytes + 8, "WEBP", 4) == 0) {
        require(le32(bytes + 4) + 8 == data.length); size_t offset = 12;
        while (offset < data.length) {
            require(data.length - offset >= 8); uint64_t length = le32(bytes + offset + 4), padded = length + length % 2;
            require(padded <= data.length - offset - 8); offset += 8 + padded;
        }
    } else if (data.length >= 12 && memcmp(bytes + 4, "ftyp", 4) == 0) {
        size_t offset = 0;
        while (offset < data.length) {
            require(data.length - offset >= 8); uint64_t length = be32(bytes + offset), header = 8;
            if (length == 1) { require(data.length - offset >= 16); length = be32(bytes + offset + 8) << 32 | be32(bytes + offset + 12); header = 16; }
            else if (length == 0) length = data.length - offset;
            require(length >= header && length <= data.length - offset); offset += length;
        }
    }
}
NSDictionary *imageFormat(NSString *type, NSData *data) {
    UTType *value = [UTType typeWithIdentifier:type];
    NSString *name = nil, *mime = nil, *suffix = nil;
    if ([value conformsToType:UTTypeJPEG]) { name = @"JPEG"; mime = @"image/jpeg"; suffix = @".jpg"; }
    else if ([value conformsToType:UTTypePNG]) { name = @"PNG"; mime = @"image/png"; suffix = @".png"; }
    else if ([type isEqual:@"org.webmproject.webp"] || [type isEqual:@"public.webp"]) { name = @"WEBP"; mime = @"image/webp"; suffix = @".webp"; }
    else if ([type isEqual:@"public.avif"]) { name = @"AVIF"; mime = @"image/avif"; suffix = @".avif"; }
    else if ([value conformsToType:UTTypeHEIC] || [type isEqual:@"public.heif"] || [type isEqual:@"public.heics"]) {
        const auto *bytes = static_cast<const uint8_t *>(data.bytes);
        require(data.length >= 16 && memcmp(bytes + 4, "ftyp", 4) == 0);
        bool avif = memcmp(bytes + 8, "avif", 4) == 0 || memcmp(bytes + 8, "avis", 4) == 0;
        name = avif ? @"AVIF" : @"HEIC"; mime = avif ? @"image/avif" : @"image/heic"; suffix = avif ? @".avif" : @".heic";
    }
    require(name != nil); return @{@"format":name, @"mime_type":mime, @"file_suffix":suffix};
}
}

@implementation NativeImageAnalysis {
    NSString *_resources;
    NativeDetector *_detector;
    NSDictionary *_manifest;
}
- (instancetype)initWithResources:(NSString *)resources {
    self = [super init]; if (self) _resources = [resources copy]; return self;
}
- (void)prepare {
    if (_detector) return;
    NSData *data = readFile([_resources stringByAppendingPathComponent:@"native-processing.json"], 65536, false);
    require([hash(data) isEqual:manifestSHA256]);
    NSDictionary *manifest = NativeStrictJSON(data);
    require([manifest isKindOfClass:NSDictionary.class] && [manifest[@"manifest_version"] isEqual:@2] &&
            [manifest[@"provider"] isEqual:@"onnxruntime"] && [manifest[@"model_manifest_sha256"] isEqual:modelManifest] &&
            [manifest[@"analyzer_version"] isEqual:analyzerVersion] && [manifest[@"decision_policy_version"] isEqual:decisionVersion] &&
            [[NativeDetector runtimeVersion] isEqual:@"1.31.1"]);
    NSDictionary *models = manifest[@"model_artifacts"][@"models"];
    require(NativeKeys(models, @[@"yolo11_person"]));
    for (NSDictionary *model in models.allValues) {
        require([model isKindOfClass:NSDictionary.class] && matches(model[@"filename"], @"^[a-zA-Z0-9_]+\\.onnx$") &&
                NativeInteger(model[@"byte_size"], 1, maximumBytes) && matches(model[@"sha256"], @"^[a-f0-9]{64}$"));
        NSData *bytes = readFile([[_resources stringByAppendingPathComponent:@"Models"] stringByAppendingPathComponent:model[@"filename"]], maximumBytes, false);
        require(bytes.length == [model[@"byte_size"] unsignedLongLongValue] && [hash(bytes) isEqual:model[@"sha256"]]);
    }
    _detector = [[NativeDetector alloc] initWithModelDirectory:[_resources stringByAppendingPathComponent:@"Models"]
                                                     identity:[modelManifest substringToIndex:16] error:nil];
    require(_detector != nil); _manifest = manifest;
}
- (NSString *)readiness {
    [self prepare]; NSDictionary *models = _manifest[@"model_artifacts"][@"models"];
    NSMutableArray *identities = [NSMutableArray array];
    for (NSString *key in [models.allKeys sortedArrayUsingSelector:@selector(compare:)]) [identities addObject:models[key][@"model_id"]];
    return json(@{@"provider":_detector.provider, @"model_manifest":modelManifest, @"detector_version":analyzerVersion,
                  @"decision_policy_version":decisionVersion, @"preprocessing_manifest_sha256":_manifest[@"preprocessing_manifest_sha256"], @"models":identities});
}
- (NSString *)inspect:(NSDictionary *)arguments {
    // Diagnostic export has no policy, model readiness or inference authority.
    // Reuse the same protected byte read and complete encoded-image validators.
    NSData *data = readFile(arguments[@"path"], maximumBytes, true);
    require(data.length == [arguments[@"expected_byte_size"] unsignedLongLongValue]);
    NSString *originalSHA256 = hash(data); require([originalSHA256 isEqual:arguments[@"expected_sha256"]]);
    verifyContainer(data);
    const auto *bytes = static_cast<const uint8_t *>(data.bytes); NSDictionary *integrity = nil;
    const uint8_t png[] = {137,80,78,71,13,10,26,10};
    if (data.length >= 8 && memcmp(bytes, png, 8) == 0) {
        verifyPNG(data); integrity = [NativeImageInspector validatePNG:data maximumPixels:80000000 error:nil]; require(integrity != nil);
    }
    if (data.length >= 3 && bytes[0] == 255 && bytes[1] == 216 && bytes[2] == 255) {
        integrity = [NativeImageInspector validateJPEG:data maximumPixels:80000000 error:nil]; require(integrity != nil);
    }
    CFValue<CGImageSourceRef> source(CGImageSourceCreateWithData((__bridge CFDataRef)data,
        (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache:@NO}));
    require(source.value && CGImageSourceGetStatus(source.value) == kCGImageStatusComplete);
    NSString *type = (__bridge NSString *)CGImageSourceGetType(source.value);
    CFValue<CFDictionaryRef> rawProperties(CGImageSourceCopyPropertiesAtIndex(source.value, 0, nullptr));
    NSDictionary *properties = (__bridge NSDictionary *)rawProperties.value;
    NSNumber *rawWidth = properties[(__bridge NSString *)kCGImagePropertyPixelWidth], *rawHeight = properties[(__bridge NSString *)kCGImagePropertyPixelHeight];
    require(type && [rawWidth isKindOfClass:NSNumber.class] && [rawHeight isKindOfClass:NSNumber.class] &&
        rawWidth.longLongValue > 0 && rawHeight.longLongValue > 0 && rawWidth.longLongValue <= 1000000000 && rawHeight.longLongValue <= 1000000000 &&
        rawWidth.longLongValue * rawHeight.longLongValue <= 80000000);
    NSDictionary *format = imageFormat(type, data); NSString *declared = arguments[@"declared_mime"], *mime = format[@"mime_type"];
    NSArray *heic = @[@"image/heic", @"image/heif"];
    require([declared isEqual:mime] || [declared isEqual:@"application/octet-stream"] || ([heic containsObject:declared] && [heic containsObject:mime]));
    if (integrity) require([integrity[@"width"] isEqual:rawWidth] && [integrity[@"height"] isEqual:rawHeight]);
    NSDictionary *options = @{(__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(std::max(rawWidth.longLongValue, rawHeight.longLongValue)),
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES};
    CFValue<CGImageRef> decoded(CGImageSourceCreateThumbnailAtIndex(source.value, 0, (__bridge CFDictionaryRef)options));
    require(decoded.value && CGImageSourceGetStatusAtIndex(source.value, 0) == kCGImageStatusComplete);
    size_t width = CGImageGetWidth(decoded.value), height = CGImageGetHeight(decoded.value);
    require(width > 0 && height > 0 && uint64_t(width) * height <= 80000000);
    CFValue<CGColorSpaceRef> color(CGColorSpaceCreateWithName(kCGColorSpaceSRGB)); require(color.value != nullptr);
    NSMutableData *pixels = [NSMutableData dataWithLength:width * height * 4];
    CFValue<CGContextRef> context(CGBitmapContextCreate(pixels.mutableBytes, width, height, 8, width * 4, color.value,
        kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast));
    require(context.value != nullptr); CGContextSetGrayFillColor(context.value, 1, 1);
    CGContextFillRect(context.value, CGRectMake(0, 0, width, height)); CGContextDrawImage(context.value, CGRectMake(0, 0, width, height), decoded.value);
    return json(@{@"mime":mime, @"width":@(width), @"height":@(height), @"byte_size":@(data.length), @"sha256":originalSHA256});
}
- (NSString *)analyze:(NSDictionary *)arguments {
    [self prepare]; NSDictionary *policy = arguments[@"policy"], *filter = policy[@"person_filter"];
    require([filter isKindOfClass:NSDictionary.class]);
    NSNumber *maximum = filter[@"max_decode_pixels"];
    // Policy 3 also has the lower value from which an uncertain photo is saved.
    const bool uncertain = [policy[@"contract_version"] isEqual:@3];
    NSString *decisions = uncertain ? uncertainDecisionVersion : decisionVersion;
    NSArray *fields = uncertain ? @[@"confidence_threshold",@"uncertain_threshold",@"device",@"max_decode_pixels"]
                                : @[@"confidence_threshold",@"device",@"max_decode_pixels"];
    require((uncertain || [policy[@"contract_version"] isEqual:@2]) && [policy[@"model_manifest_sha256"] isEqual:modelManifest] &&
            [policy[@"analyzer_version"] isEqual:analyzerVersion] && [policy[@"decision_policy_version"] isEqual:decisions] &&
            matches(policy[@"policy_sha256"], @"^[a-f0-9]{64}$") && [filter isKindOfClass:NSDictionary.class] &&
            NativeKeys(filter, fields) &&
            [maximum isKindOfClass:NSNumber.class] && CFGetTypeID((__bridge CFTypeRef)maximum) != CFBooleanGetTypeID() &&
            std::isfinite(maximum.doubleValue) && trunc(maximum.doubleValue) == maximum.doubleValue && maximum.longLongValue >= 1 && maximum.longLongValue <= 80000000);
    NSData *data = readFile(arguments[@"path"], maximumBytes, true);
    require(data.length == [arguments[@"expected_byte_size"] unsignedLongLongValue]); NSString *originalSHA256 = hash(data);
    require([originalSHA256 isEqual:arguments[@"expected_sha256"]]); verifyContainer(data);
    const auto *bytes = static_cast<const uint8_t *>(data.bytes); NSDictionary *integrity = nil;
    const uint8_t png[] = {137,80,78,71,13,10,26,10};
    if (data.length >= 8 && memcmp(bytes, png, 8) == 0) { verifyPNG(data); integrity = [NativeImageInspector validatePNG:data maximumPixels:maximum.integerValue error:nil]; require(integrity != nil); }
    if (data.length >= 3 && bytes[0] == 255 && bytes[1] == 216 && bytes[2] == 255) { integrity = [NativeImageInspector validateJPEG:data maximumPixels:maximum.integerValue error:nil]; require(integrity != nil); }
    CFValue<CGImageSourceRef> source(CGImageSourceCreateWithData((__bridge CFDataRef)data, (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache:@NO}));
    require(source.value && CGImageSourceGetStatus(source.value) == kCGImageStatusComplete);
    NSString *type = (__bridge NSString *)CGImageSourceGetType(source.value);
    CFValue<CFDictionaryRef> rawProperties(CGImageSourceCopyPropertiesAtIndex(source.value, 0, nullptr));
    NSDictionary *properties = (__bridge NSDictionary *)rawProperties.value;
    NSNumber *rawWidth = properties[(__bridge NSString *)kCGImagePropertyPixelWidth], *rawHeight = properties[(__bridge NSString *)kCGImagePropertyPixelHeight];
    require(type && [rawWidth isKindOfClass:NSNumber.class] && [rawHeight isKindOfClass:NSNumber.class] &&
            rawWidth.longLongValue > 0 && rawHeight.longLongValue > 0 && rawWidth.longLongValue <= 1000000000 && rawHeight.longLongValue <= 1000000000 &&
            rawWidth.longLongValue * rawHeight.longLongValue <= maximum.longLongValue);
    NSDictionary *format = imageFormat(type, data); NSString *declared = arguments[@"declared_mime"], *mime = format[@"mime_type"];
    NSArray *heic = @[@"image/heic", @"image/heif"];
    require([declared isEqual:mime] || [declared isEqual:@"application/octet-stream"] || ([heic containsObject:declared] && [heic containsObject:mime]));
    if (integrity) require([integrity[@"width"] isEqual:rawWidth] && [integrity[@"height"] isEqual:rawHeight]);
    NSDictionary *options = @{(__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(std::max(rawWidth.longLongValue, rawHeight.longLongValue)),
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES};
    CFValue<CGImageRef> decoded(CGImageSourceCreateThumbnailAtIndex(source.value, 0, (__bridge CFDictionaryRef)options));
    require(decoded.value && CGImageSourceGetStatusAtIndex(source.value, 0) == kCGImageStatusComplete);
    size_t width = CGImageGetWidth(decoded.value), height = CGImageGetHeight(decoded.value);
    require(width > 0 && height > 0 && uint64_t(width) * height <= maximum.unsignedLongLongValue);
    CFValue<CGColorSpaceRef> color(CGColorSpaceCreateWithName(kCGColorSpaceSRGB)); require(color.value != nullptr);
    NSMutableData *pixels = [NSMutableData dataWithLength:width * height * 4];
    CFValue<CGContextRef> context(CGBitmapContextCreate(pixels.mutableBytes, width, height, 8, width * 4, color.value, kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast));
    require(context.value != nullptr); CGContextSetGrayFillColor(context.value, 1, 1);
    CGContextFillRect(context.value, CGRectMake(0, 0, width, height)); CGContextDrawImage(context.value, CGRectMake(0, 0, width, height), decoded.value);
    NSMutableDictionary *observation;
    observation = [[_detector analyzeRGBA:pixels width:width height:height personFilter:filter error:nil] mutableCopy]; require(observation != nil);
    size_t imageCount = CGImageSourceGetCount(source.value);
    // Only the first image was looked at, so its result says nothing about the photo.
    if (imageCount > 1) {
        observation[@"decision"] = @"uncertain"; observation[@"had_error"] = @YES;
        NSMutableDictionary *component = [observation[@"components"][0] mutableCopy];
        [component addEntriesFromDictionary:@{@"state":@"error", @"decision":@"uncertain", @"score":NSNull.null,
            @"detection_count":@0, @"detections":@[], @"error_type":@"multiple_source_frames"}];
        observation[@"components"] = @[component];
    }
    NSNumber *orientation = properties[(__bridge NSString *)kCGImagePropertyOrientation] ?: @1;
    NSDictionary *evidence = @{@"original_sha256":originalSHA256, @"original_byte_size":@(data.length),
        @"preprocessing_manifest_sha256":_manifest[@"preprocessing_manifest_sha256"], @"components":observation[@"components"],
        @"provider_fallback":observation[@"provider_fallback"],
        @"extractor":@"ImageIO-primary-image", @"source_width":rawWidth, @"source_height":rawHeight,
        @"oriented_width":@(width), @"oriented_height":@(height), @"exif_orientation":orientation,
        @"orientation_applied":@(orientation.integerValue >= 2 && orientation.integerValue <= 8),
        @"source_image_count":@(imageCount), @"primary_frame_only":@(imageCount > 1),
        @"imageio_profile_name_present":@(properties[(__bridge NSString *)kCGImagePropertyProfileName] != nil),
        @"imageio_exif_properties_present":@(properties[(__bridge NSString *)kCGImagePropertyExifDictionary] != nil),
        @"has_alpha":@([properties[(__bridge NSString *)kCGImagePropertyHasAlpha] boolValue])};
    NSMutableDictionary *metadata = [format mutableCopy]; metadata[@"width"] = rawWidth; metadata[@"height"] = rawHeight;
    return json(@{@"metadata":metadata, @"analysis":@{@"decision":observation[@"decision"], @"had_error":observation[@"had_error"],
        @"policy_sha256":policy[@"policy_sha256"], @"model_manifest_sha256":modelManifest, @"analyzer_version":analyzerVersion,
        @"decision_policy_version":decisions, @"runtime_provider":observation[@"provider"], @"runtime_versions":@{
            @"onnxruntime":[NativeDetector runtimeVersion], @"imageio":NSProcessInfo.processInfo.operatingSystemVersionString,
            @"native_decoder":@"ImageIO/CoreGraphics-sRGB-v1", @"jpeg_integrity":@"libjpeg-turbo/3.2.0-stop-on-warning",
            @"png_integrity":@"libpng/1.6.57-full-decode-stop-on-warning+chunks-CRC32"}, @"evidence":evidence}});
}
@end
