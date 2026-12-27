#import "StrictJSON.h"
#include <cmath>
#include <stdexcept>

namespace {
class Syntax {
    NSData *data_;
    const uint8_t *bytes_;
    size_t index_ = 0;
    void require(bool value) { if (!value) throw std::runtime_error("protocol"); }
    void whitespace() {
        while (index_ < data_.length && (bytes_[index_] == 9 || bytes_[index_] == 10 ||
               bytes_[index_] == 13 || bytes_[index_] == 32)) ++index_;
    }
    bool consume(uint8_t byte) {
        if (index_ >= data_.length || bytes_[index_] != byte) return false;
        ++index_; return true;
    }
    id fragment(size_t start) {
        NSData *part = [data_ subdataWithRange:NSMakeRange(start, index_ - start)];
        id value = [NSJSONSerialization JSONObjectWithData:part options:NSJSONReadingFragmentsAllowed error:nil];
        require(value != nil);
        if ([value isKindOfClass:NSNumber.class] && CFGetTypeID((__bridge CFTypeRef)value) != CFBooleanGetTypeID())
            require(std::isfinite([value doubleValue]));
        return value;
    }
    NSString *string() {
        size_t start = index_;
        require(consume('"'));
        while (index_ < data_.length) {
            uint8_t byte = bytes_[index_++];
            if (byte == '"') {
                id value = fragment(start);
                require([value isKindOfClass:NSString.class]);
                return value;
            }
            if (byte == '\\') { require(index_ < data_.length); ++index_; }
        }
        throw std::runtime_error("protocol");
    }
    void value(size_t depth) {
        require(depth <= 32); whitespace(); require(index_ < data_.length);
        if (consume('{')) {
            whitespace(); if (consume('}')) return;
            NSMutableSet<NSString *> *keys = [NSMutableSet set];
            while (true) {
                whitespace(); NSString *key = string();
                require(keys.count < 4096 && ![keys containsObject:key]); [keys addObject:key];
                whitespace(); require(consume(':')); value(depth + 1); whitespace();
                if (consume('}')) return;
                require(consume(','));
            }
        }
        if (consume('[')) {
            whitespace(); if (consume(']')) return;
            size_t count = 0;
            while (true) {
                require(++count <= 10000); value(depth + 1); whitespace();
                if (consume(']')) return;
                require(consume(','));
            }
        }
        if (bytes_[index_] == '"') { string(); return; }
        size_t start = index_;
        while (index_ < data_.length && bytes_[index_] != 9 && bytes_[index_] != 10 &&
               bytes_[index_] != 13 && bytes_[index_] != 32 && bytes_[index_] != ',' &&
               bytes_[index_] != ']' && bytes_[index_] != '}') ++index_;
        require(index_ > start); fragment(start);
    }
public:
    explicit Syntax(NSData *data) : data_(data), bytes_(static_cast<const uint8_t *>(data.bytes)) {}
    void validate() { value(0); whitespace(); require(index_ == data_.length); }
};
}

id NativeStrictJSON(NSData *data) {
    if (data.length == 0 || data.length >= 1048576) throw std::runtime_error("protocol");
    Syntax(data).validate();
    id value = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (!value) throw std::runtime_error("protocol");
    return value;
}

BOOL NativeInteger(id value, int64_t minimum, int64_t maximum) {
    if (![value isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID()) return NO;
    const char *type = [value objCType];
    if (strcmp(type, "f") == 0 || strcmp(type, "d") == 0) return NO;
    // Compare decimal values before conversion so unsigned overflow is rejected.
    NSDecimalNumber *number = [NSDecimalNumber decimalNumberWithString:[value stringValue]];
    return [number compare:[NSDecimalNumber decimalNumberWithString:[@(minimum) stringValue]]] != NSOrderedAscending &&
           [number compare:[NSDecimalNumber decimalNumberWithString:[@(maximum) stringValue]]] != NSOrderedDescending;
}

BOOL NativeKeys(NSDictionary *dictionary, NSArray<NSString *> *keys) {
    return [dictionary isKindOfClass:NSDictionary.class] && dictionary.count == keys.count &&
           [[NSSet setWithArray:dictionary.allKeys] isEqualToSet:[NSSet setWithArray:keys]];
}
