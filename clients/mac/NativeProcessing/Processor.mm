#import "ImageAnalysis.h"
#import "StrictJSON.h"
#include <array>
#include <chrono>
#include <cmath>
#include <csignal>
#include <fcntl.h>
#include <stdexcept>
#include <unistd.h>

namespace {
using Clock = std::chrono::steady_clock;
void require(bool value) { if (!value) throw std::runtime_error("protocol"); }
bool text(id value, size_t maximum) {
    return [value isKindOfClass:NSString.class] && [value length] > 0 &&
           [value lengthOfBytesUsingEncoding:NSUTF8StringEncoding] <= maximum;
}
bool matches(NSString *value, NSString *pattern) {
    return [value rangeOfString:pattern options:NSRegularExpressionSearch].location != NSNotFound;
}
void validate(NSDictionary *frame, int64_t lastID) {
    require(NativeKeys(frame, @[@"v", @"type", @"id", @"generation", @"op", @"args", @"timeout"]));
    require(NativeInteger(frame[@"v"], 1, 1) && [frame[@"type"] isEqual:@"request"] &&
            NativeInteger(frame[@"id"], lastID + 1, INT64_MAX - 1) && NativeInteger(frame[@"generation"], 0, 0));
    NSNumber *timeout = frame[@"timeout"];
    require([timeout isKindOfClass:NSNumber.class] && CFGetTypeID((__bridge CFTypeRef)timeout) != CFBooleanGetTypeID() &&
            std::isfinite(timeout.doubleValue) && timeout.doubleValue >= 0.1 && timeout.doubleValue <= 600);
    NSDictionary *arguments = frame[@"args"]; require([arguments isKindOfClass:NSDictionary.class]);
    if ([frame[@"op"] isEqual:@"processing_readiness"]) { require(arguments.count == 0); return; }
    if ([frame[@"op"] isEqual:@"inspect_image"]) {
        require(NativeKeys(arguments, @[@"path", @"declared_mime", @"expected_sha256", @"expected_byte_size"]));
        NSString *path = arguments[@"path"], *mime = arguments[@"declared_mime"], *digest = arguments[@"expected_sha256"];
        require(text(path, 4096) && [path hasPrefix:@"/"] && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound &&
            text(mime, 64) && [@[@"image/jpeg", @"image/png", @"image/webp", @"image/avif", @"image/heic", @"image/heif", @"application/octet-stream"] containsObject:mime] &&
            text(digest, 64) && matches(digest, @"^[a-f0-9]{64}$") && NativeInteger(arguments[@"expected_byte_size"], 1, 52428800));
        return;
    }
    require([frame[@"op"] isEqual:@"analyze_image"] && NativeKeys(arguments, @[@"path", @"declared_mime", @"expected_sha256", @"expected_byte_size", @"policy"]));
    NSString *path = arguments[@"path"], *mime = arguments[@"declared_mime"], *digest = arguments[@"expected_sha256"];
    require(text(path, 4096) && [path hasPrefix:@"/"] && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound &&
            text(mime, 64) && [@[@"image/jpeg", @"image/png", @"image/webp", @"image/avif", @"image/heic", @"image/heif"] containsObject:mime] &&
            text(digest, 64) && matches(digest, @"^[a-f0-9]{64}$") && NativeInteger(arguments[@"expected_byte_size"], 1, 52428800) &&
            [arguments[@"policy"] isKindOfClass:NSDictionary.class]);
    NSData *policy = [NSJSONSerialization dataWithJSONObject:arguments[@"policy"] options:0 error:nil]; require(policy && policy.length <= 262144);
}
/// The answers get a channel of their own. What frameworks of the system print goes to the errors,
/// so none of it can stand between two answers.
int ownChannel() {
    const int answers = fcntl(STDOUT_FILENO, F_DUPFD_CLOEXEC, STDERR_FILENO + 1);
    require(answers >= 0 && dup2(STDERR_FILENO, STDOUT_FILENO) == STDOUT_FILENO);
    return answers;
}
void writeFrame(int answers, NSDictionary *frame) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:frame options:NSJSONWritingSortedKeys | NSJSONWritingWithoutEscapingSlashes error:nil];
    require(data && data.length < 1048576); NSMutableData *line = [data mutableCopy]; uint8_t newline = 10; [line appendBytes:&newline length:1];
    const auto *bytes = static_cast<const uint8_t *>(line.bytes); size_t offset = 0;
    while (offset < line.length) {
        ssize_t count = write(answers, bytes + offset, line.length - offset);
        if (count < 0 && errno == EINTR) continue;
        require(count > 0); offset += size_t(count);
    }
}
}

int main(int argc, const char *argv[]) {
    signal(SIGPIPE, SIG_IGN);
    @autoreleasepool {
        try {
            require(argc == 3 && strcmp(argv[1], "--resources") == 0);
            NSString *resources = [NSString stringWithUTF8String:argv[2]];
            require(text(resources, 4096) && [resources hasPrefix:@"/"]);
            const int answers = ownChannel();
            NativeImageAnalysis *analysis = [[NativeImageAnalysis alloc] initWithResources:resources];
            NSMutableData *buffer = [NSMutableData data]; std::array<uint8_t, 65536> bytes{}; int64_t lastID = 0;
            // One inherited input owner and serial analysis prevent model overlap.
            while (true) {
                ssize_t count = read(STDIN_FILENO, bytes.data(), bytes.size());
                if (count < 0 && errno == EINTR) continue;
                require(count >= 0);
                if (count == 0) { require(buffer.length == 0); return 0; }
                [buffer appendBytes:bytes.data() length:size_t(count)];
                while (true) {
                    const void *newline = memchr(buffer.bytes, 10, buffer.length);
                    if (!newline) break;
                    size_t length = static_cast<const uint8_t *>(newline) - static_cast<const uint8_t *>(buffer.bytes);
                    require(length > 0 && length < 1048576);
                    @autoreleasepool {
                        NSData *line = [buffer subdataWithRange:NSMakeRange(0, length)];
                        [buffer replaceBytesInRange:NSMakeRange(0, length + 1) withBytes:nullptr length:0];
                        NSDictionary *frame = NativeStrictJSON(line); validate(frame, lastID); lastID = [frame[@"id"] longLongValue];
                        auto deadline = Clock::now() + std::chrono::duration<double>([frame[@"timeout"] doubleValue]);
                        NSString *result = nil, *code = nil;
                        try {
                            if ([frame[@"op"] isEqual:@"processing_readiness"]) result = [analysis readiness];
                            else if ([frame[@"op"] isEqual:@"inspect_image"]) result = [analysis inspect:frame[@"args"]];
                            else result = [analysis analyze:frame[@"args"]];
                        }
                        catch (...) { code = @"processing_failed"; }
                        if (Clock::now() >= deadline) { result = nil; code = @"timeout"; }
                        NSMutableDictionary *reply = [@{@"v":@1, @"type":@"response", @"id":frame[@"id"], @"generation":@0, @"ok":@(result != nil)} mutableCopy];
                        if (result) reply[@"result"] = result; else reply[@"code"] = code ?: @"processing_failed";
                        writeFrame(answers, reply);
                    }
                }
                require(buffer.length < 1048576);
            }
        } catch (...) {
            static const char failure[] = "Native processing protocol failed.\n";
            (void)write(STDERR_FILENO, failure, sizeof(failure) - 1); return 1;
        }
    }
}
