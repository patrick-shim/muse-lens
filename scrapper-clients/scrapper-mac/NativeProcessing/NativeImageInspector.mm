#import "NativeImageInspector.h"
#include <memory>
#include <png.h>
#include <stdexcept>
#include <turbojpeg.h>
#include <vector>

namespace {
void setError(NSError **error) {
    if (error)
        *error = [NSError
            errorWithDomain:@"InstagramScrapper.ImageIntegrity"
                       code:1
                   userInfo:@{NSLocalizedDescriptionKey : @"Image integrity verification failed."}];
}
struct PNGImage {
    png_image value{};
    PNGImage() {
        value.version = PNG_IMAGE_VERSION;
    }
    ~PNGImage() {
        png_image_free(&value);
    }
};
} // namespace

@implementation NativeImageInspector
+ (NSDictionary<NSString *, NSNumber *> *)validateJPEG:(NSData *)data
                                         maximumPixels:(NSInteger)maximum
                                                 error:(NSError **)error {
    try {
        if (data.length == 0 || data.length > 50 * 1024 * 1024 || maximum <= 0 ||
            maximum > 80000000)
            throw std::runtime_error("jpeg_bounds");
        std::unique_ptr<void, decltype(&tj3Destroy)> decoder(tj3Init(TJINIT_DECOMPRESS),
                                                             tj3Destroy);
        if (!decoder || tj3Set(decoder.get(), TJPARAM_STOPONWARNING, 1) != 0 ||
            tj3Set(decoder.get(), TJPARAM_SCANLIMIT, 1000) != 0 ||
            tj3Set(decoder.get(), TJPARAM_MAXPIXELS, int(maximum)) != 0 ||
            tj3Set(decoder.get(), TJPARAM_MAXMEMORY, 512) != 0 ||
            tj3DecompressHeader(decoder.get(), static_cast<const unsigned char *>(data.bytes),
                                data.length) != 0)
            throw std::runtime_error("jpeg_header");
        int width = tj3Get(decoder.get(), TJPARAM_JPEGWIDTH),
            height = tj3Get(decoder.get(), TJPARAM_JPEGHEIGHT);
        int precision = tj3Get(decoder.get(), TJPARAM_PRECISION),
            color = tj3Get(decoder.get(), TJPARAM_COLORSPACE);
        if (width <= 0 || height <= 0 || int64_t(width) * height > maximum || precision < 2 ||
            precision > 16)
            throw std::runtime_error("jpeg_pixels");
        int pixelFormat = (color == TJCS_CMYK || color == TJCS_YCCK) ? TJPF_CMYK : TJPF_RGB;
        size_t samples = size_t(width) * height * tjPixelSize[pixelFormat];
        const auto *input = static_cast<const unsigned char *>(data.bytes);
        int status;
        if (precision <= 8) {
            std::vector<unsigned char> output(samples);
            status =
                tj3Decompress8(decoder.get(), input, data.length, output.data(), 0, pixelFormat);
        } else if (precision <= 12) {
            std::vector<short> output(samples);
            status =
                tj3Decompress12(decoder.get(), input, data.length, output.data(), 0, pixelFormat);
        } else {
            std::vector<unsigned short> output(samples);
            status =
                tj3Decompress16(decoder.get(), input, data.length, output.data(), 0, pixelFormat);
        }
        if (status != 0)
            throw std::runtime_error("jpeg_decode");
        return @{@"width" : @(width), @"height" : @(height)};
    } catch (...) {
        setError(error);
        return nil;
    }
}
+ (NSDictionary<NSString *, NSNumber *> *)validatePNG:(NSData *)data
                                        maximumPixels:(NSInteger)maximum
                                                error:(NSError **)error {
    try {
        if (data.length == 0 || data.length > 50 * 1024 * 1024 || maximum <= 0 ||
            maximum > 80000000 || png_access_version_number() != PNG_LIBPNG_VER)
            throw std::runtime_error("png_bounds");
        PNGImage decoded;
        auto *image = &decoded.value;
        if (!png_image_begin_read_from_memory(image, data.bytes, data.length) ||
            image->warning_or_error != 0 || image->width == 0 || image->height == 0 ||
            uint64_t(image->width) * image->height > uint64_t(maximum))
            throw std::runtime_error("png_header");
        image->format = PNG_FORMAT_RGBA;
        std::vector<unsigned char> pixels(PNG_IMAGE_SIZE(*image));
        if (!png_image_finish_read(image, nullptr, pixels.data(), 0, nullptr) ||
            image->warning_or_error != 0)
            throw std::runtime_error("png_decode");
        return @{@"width" : @(image->width), @"height" : @(image->height)};
    } catch (...) {
        setError(error);
        return nil;
    }
}
@end
