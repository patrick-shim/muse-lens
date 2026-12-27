#include "WindowsImage.h"
#include "ProcessingFiles.h"

#include <windows.h>
#include <wincodec.h>
#include <wrl/client.h>

#include <png.h>
#include <turbojpeg.h>
#include <zlib.h>

#include <algorithm>
#include <array>
#include <cstring>
#include <utility>

namespace scrapper::windows_processing {
namespace {

using Microsoft::WRL::ComPtr;
using Bytes = std::vector<std::uint8_t>;
using Dimensions = std::pair<unsigned, unsigned>;

constexpr ImageFormat jpeg{"JPEG", "image/jpeg", ".jpg"};
constexpr ImageFormat png{"PNG", "image/png", ".png"};
constexpr ImageFormat webp{"WEBP", "image/webp", ".webp"};
constexpr ImageFormat avif{"AVIF", "image/avif", ".avif"};
constexpr ImageFormat heic{"HEIC", "image/heic", ".heic"};
constexpr ImageFormat heif{"HEIF", "image/heif", ".heif"};

struct Encoding {
    ImageFormat format;
    const GUID& container;
    Dimensions checked_dimensions{};
};

void check(HRESULT status) { require(SUCCEEDED(status)); }

bool tag(const std::uint8_t* bytes, std::string_view value) {
    return std::memcmp(bytes, value.data(), value.size()) == 0;
}

std::uint64_t be32(const std::uint8_t* bytes) {
    return std::uint64_t(bytes[0]) << 24 | std::uint64_t(bytes[1]) << 16 |
           std::uint64_t(bytes[2]) << 8 | bytes[3];
}

std::uint64_t le32(const std::uint8_t* bytes) {
    return std::uint64_t(bytes[0]) | std::uint64_t(bytes[1]) << 8 |
           std::uint64_t(bytes[2]) << 16 | std::uint64_t(bytes[3]) << 24;
}

void dimensions(unsigned width, unsigned height, std::uint64_t limit) {
    require(width > 0 && height > 0 && std::uint64_t(width) * height <= limit);
}

Dimensions verify_jpeg(const Bytes& bytes, std::uint64_t limit) {
    const std::unique_ptr<void, decltype(&tj3Destroy)> decoder(
        tj3Init(TJINIT_DECOMPRESS), tj3Destroy);
    require(decoder && tj3Set(decoder.get(), TJPARAM_STOPONWARNING, 1) == 0 &&
            tj3Set(decoder.get(), TJPARAM_SCANLIMIT, 1000) == 0 &&
            tj3Set(decoder.get(), TJPARAM_MAXPIXELS, static_cast<int>(limit)) == 0 &&
            tj3Set(decoder.get(), TJPARAM_MAXMEMORY, 512) == 0 &&
            tj3DecompressHeader(decoder.get(), bytes.data(), bytes.size()) == 0);
    const int width = tj3Get(decoder.get(), TJPARAM_JPEGWIDTH);
    const int height = tj3Get(decoder.get(), TJPARAM_JPEGHEIGHT);
    const int precision = tj3Get(decoder.get(), TJPARAM_PRECISION);
    const int color = tj3Get(decoder.get(), TJPARAM_COLORSPACE);
    require(width > 0 && height > 0 && precision >= 2 && precision <= 16);
    const Dimensions size{static_cast<unsigned>(width), static_cast<unsigned>(height)};
    dimensions(size.first, size.second, limit);
    const int format = color == TJCS_CMYK || color == TJCS_YCCK ? TJPF_CMYK : TJPF_RGB;
    const auto count = std::size_t(size.first) * size.second * tjPixelSize[format];
    if (precision <= 8) {
        Bytes pixels(count);
        require(tj3Decompress8(decoder.get(), bytes.data(), bytes.size(), pixels.data(), 0, format) == 0);
    } else if (precision <= 12) {
        std::vector<short> pixels(count);
        require(tj3Decompress12(decoder.get(), bytes.data(), bytes.size(), pixels.data(), 0, format) == 0);
    } else {
        std::vector<unsigned short> pixels(count);
        require(tj3Decompress16(decoder.get(), bytes.data(), bytes.size(), pixels.data(), 0, format) == 0);
    }
    return size;
}

struct PngImage {
    png_image value{};
    PngImage() { value.version = PNG_IMAGE_VERSION; }
    ~PngImage() { png_image_free(&value); }
};

void verify_png_chunks(const Bytes& bytes) {
    bool header = false;
    bool pixels = false;
    for (std::size_t offset = 8; bytes.size() - offset >= 12;) {
        const auto length = be32(bytes.data() + offset);
        require(length <= bytes.size() - offset - 12);
        const auto* type = bytes.data() + offset + 4;
        require(std::all_of(type, type + 4, [](auto c) {
            return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
        }));
        require(crc32(0, type, static_cast<uInt>(length + 4)) == be32(type + 4 + length));
        const bool ihdr = tag(type, "IHDR");
        require(header ? !ihdr : (ihdr && length == 13));
        header = true;
        if (tag(type, "IDAT") && length > 0) pixels = true;
        if (tag(type, "IEND")) {
            require(pixels && length == 0 && offset + 12 == bytes.size());
            return;
        }
        offset += 12 + static_cast<std::size_t>(length);
    }
    require(false);
}

Dimensions verify_png(const Bytes& bytes, std::uint64_t limit) {
    verify_png_chunks(bytes);
    require(png_access_version_number() == PNG_LIBPNG_VER);
    PngImage image;
    auto& decoded = image.value;
    require(png_image_begin_read_from_memory(&decoded, bytes.data(), bytes.size()) &&
            decoded.warning_or_error == 0);
    dimensions(decoded.width, decoded.height, limit);
    decoded.format = PNG_FORMAT_RGBA;
    Bytes pixels(PNG_IMAGE_SIZE(decoded));
    require(png_image_finish_read(&decoded, nullptr, pixels.data(), 0, nullptr) &&
            decoded.warning_or_error == 0);
    return {decoded.width, decoded.height};
}

void verify_webp(const Bytes& bytes) {
    require(le32(bytes.data() + 4) + 8 == bytes.size());
    for (std::size_t offset = 12; offset < bytes.size();) {
        require(bytes.size() - offset >= 8);
        const auto length = le32(bytes.data() + offset + 4);
        const auto padded = length + length % 2;
        require(padded <= bytes.size() - offset - 8);
        offset += 8 + static_cast<std::size_t>(padded);
    }
}

bool image_brand(const std::uint8_t* bytes, const std::uint8_t* end, std::string_view name) {
    if (tag(bytes, name)) return true;
    for (auto brand = bytes + 8; brand != end; brand += 4)
        if (tag(brand, name)) return true;
    return false;
}

ImageFormat verify_heif(const Bytes& bytes) {
    ImageFormat format{};
    for (std::size_t offset = 0; offset < bytes.size();) {
        const auto* box = bytes.data() + offset;
        const auto remaining = bytes.size() - offset;
        require(remaining >= 8);
        auto length = be32(box);
        std::size_t header = 8;
        if (length == 1) {
            require(remaining >= 16);
            length = be32(box + 8) << 32 | be32(box + 12);
            header = 16;
        } else if (length == 0) {
            length = remaining;
        }
        require(length >= header && length <= remaining);
        if (offset == 0) {
            require(tag(box + 4, "ftyp") && length >= header + 8 && (length - header) % 4 == 0);
            const auto* brand = box + header;
            const auto* end = box + length;
            const auto has = [&](auto value) { return image_brand(brand, end, value); };
            if (has("avif") || has("avis")) format = avif;
            else if (has("heic") || has("heix") || has("hevc") || has("hevx")) format = heic;
            else if (has("mif1") || has("msf1")) format = heif;
            require(!format.mime.empty());
        }
        offset += static_cast<std::size_t>(length);
    }
    return format;
}

Encoding inspect_encoding(const Bytes& bytes, std::uint64_t limit) {
    if (bytes.size() >= 3 && bytes[0] == 255 && bytes[1] == 216 && bytes[2] == 255)
        return {jpeg, GUID_ContainerFormatJpeg, verify_jpeg(bytes, limit)};
    constexpr std::array<std::uint8_t, 8> png_header{137, 80, 78, 71, 13, 10, 26, 10};
    if (bytes.size() >= png_header.size() &&
        std::equal(png_header.begin(), png_header.end(), bytes.begin()))
        return {png, GUID_ContainerFormatPng, verify_png(bytes, limit)};
    if (bytes.size() >= 12 && tag(bytes.data(), "RIFF") && tag(bytes.data() + 8, "WEBP")) {
        verify_webp(bytes);
        return {webp, GUID_ContainerFormatWebp};
    }
    require(bytes.size() >= 16 && tag(bytes.data() + 4, "ftyp"));
    return {verify_heif(bytes), GUID_ContainerFormatHeif};
}

struct MetadataValue {
    PROPVARIANT value{};
    ~MetadataValue() { (void)PropVariantClear(&value); }
};

unsigned exif_orientation(IWICBitmapFrameDecode* frame) {
    ComPtr<IWICMetadataQueryReader> reader;
    const auto status = frame->GetMetadataQueryReader(reader.GetAddressOf());
    if (status == WINCODEC_ERR_UNSUPPORTEDOPERATION || status == WINCODEC_ERR_PROPERTYNOTFOUND) return 1;
    check(status);
    for (const auto* query : {L"/app1/ifd/{ushort=274}", L"/ifd/{ushort=274}",
                              L"/eXIf/ifd/{ushort=274}"}) {
        MetadataValue property;
        const auto result = reader->GetMetadataByName(query, &property.value);
        if (result == WINCODEC_ERR_PROPERTYNOTFOUND || result == WINCODEC_ERR_PROPERTYNOTSUPPORTED ||
            result == WINCODEC_ERR_INVALIDQUERYREQUEST || result == WINCODEC_ERR_UNSUPPORTEDOPERATION) continue;
        check(result);
        require(property.value.vt == VT_UI2 && property.value.uiVal >= 1 && property.value.uiVal <= 8);
        return property.value.uiVal;
    }
    return 1;
}

ComPtr<IWICColorContext> source_color(IWICImagingFactory* factory, IWICBitmapFrameDecode* frame) {
    UINT count = 0;
    const auto status = frame->GetColorContexts(0, nullptr, &count);
    if (status == WINCODEC_ERR_UNSUPPORTEDOPERATION || status == WINCODEC_ERR_PROPERTYNOTFOUND) return {};
    check(status);
    require(count <= 8);
    if (count == 0) return {};
    std::vector<ComPtr<IWICColorContext>> contexts(count);
    std::vector<IWICColorContext*> raw;
    for (auto& context : contexts) {
        check(factory->CreateColorContext(context.GetAddressOf()));
        raw.push_back(context.Get());
    }
    UINT actual = 0;
    check(frame->GetColorContexts(count, raw.data(), &actual));
    require(actual == count);
    ComPtr<IWICColorContext> exif;
    for (const auto& context : contexts) {
        WICColorContextType type = WICColorContextUninitialized;
        check(context->GetType(&type));
        if (type == WICColorContextProfile) return context;
        if (type == WICColorContextExifColorSpace) {
            UINT color_space = 0;
            check(context->GetExifColorSpace(&color_space));
            if (color_space == 1 || color_space == 2) exif = context;
        }
    }
    return exif;
}

ComPtr<IWICBitmapSource> srgb_source(IWICImagingFactory* factory, IWICBitmapFrameDecode* frame,
                                     IWICColorContext* source) {
    ComPtr<IWICBitmapSource> bitmap;
    if (source != nullptr) {
        WICColorContextType type = WICColorContextUninitialized;
        check(source->GetType(&type));
        UINT color_space = 0;
        if (type == WICColorContextExifColorSpace) check(source->GetExifColorSpace(&color_space));
        if (color_space != 1) {
            ComPtr<IWICColorContext> destination;
            check(factory->CreateColorContext(destination.GetAddressOf()));
            check(destination->InitializeFromExifColorSpace(1));
            ComPtr<IWICColorTransform> transform;
            check(factory->CreateColorTransformer(transform.GetAddressOf()));
            check(transform->Initialize(frame, source, destination.Get(), GUID_WICPixelFormat32bppBGRA));
            check(transform.As(&bitmap));
            return bitmap;
        }
    }
    ComPtr<IWICFormatConverter> converter;
    check(factory->CreateFormatConverter(converter.GetAddressOf()));
    check(converter->Initialize(frame, GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone,
                                nullptr, 0, WICBitmapPaletteTypeCustom));
    check(converter.As(&bitmap));
    return bitmap;
}

std::pair<unsigned, unsigned> source_location(unsigned x, unsigned y, unsigned width,
                                              unsigned height, unsigned orientation) {
    switch (orientation) {
        case 2: return {width - 1 - x, y};
        case 3: return {width - 1 - x, height - 1 - y};
        case 4: return {x, height - 1 - y};
        case 5: return {y, x};
        case 6: return {y, height - 1 - x};
        case 7: return {width - 1 - y, height - 1 - x};
        case 8: return {width - 1 - y, x};
        default: return {x, y};
    }
}

void composite(const std::uint8_t* source, std::uint8_t* output, bool& has_alpha) {
    const unsigned alpha = source[3];
    has_alpha = has_alpha || alpha != 255;
    const auto on_white = [&](unsigned channel) {
        return static_cast<std::uint8_t>((channel * alpha + 255 * (255 - alpha) + 127) / 255);
    };
    const auto red = on_white(source[2]);
    const auto green = on_white(source[1]);
    const auto blue = on_white(source[0]);
    output[0] = red;
    output[1] = green;
    output[2] = blue;
    output[3] = 255;
}

void orient_and_composite(DecodedImage& image, Bytes pixels) {
    if (image.orientation == 1) {
        for (std::size_t index = 0; index < pixels.size(); index += 4)
            composite(pixels.data() + index, pixels.data() + index, image.has_alpha);
        image.rgba = std::move(pixels);
        return;
    }
    image.rgba.resize(pixels.size());
    for (unsigned y = 0; y < image.height; ++y) {
        for (unsigned x = 0; x < image.width; ++x) {
            const auto [sx, sy] = source_location(x, y, image.source_width,
                                                  image.source_height, image.orientation);
            const auto from = (std::size_t(sy) * image.source_width + sx) * 4;
            const auto to = (std::size_t(y) * image.width + x) * 4;
            composite(pixels.data() + from, image.rgba.data() + to, image.has_alpha);
        }
    }
}

} // namespace

ImagingApartment::ImagingApartment() { check(CoInitializeEx(nullptr, COINIT_MULTITHREADED)); }
ImagingApartment::~ImagingApartment() { CoUninitialize(); }

DecodedImage decode_image(Bytes& bytes, std::string_view declared, std::uint64_t limit) {
    require(!bytes.empty() && bytes.size() <= maximum_bytes && limit > 0 && limit <= maximum_pixels);
    const auto encoding = inspect_encoding(bytes, limit);
    const auto mime = encoding.format.mime;
    const auto is_heic = [](std::string_view value) { return value == heic.mime || value == heif.mime; };
    require(mime == declared || declared == "application/octet-stream" ||
            (is_heic(mime) && is_heic(declared)));
    ComPtr<IWICImagingFactory> factory;
    check(CoCreateInstance(CLSID_WICImagingFactory2, nullptr, CLSCTX_INPROC_SERVER,
        IID_PPV_ARGS(factory.GetAddressOf())));
    ComPtr<IWICStream> stream;
    check(factory->CreateStream(stream.GetAddressOf()));
    check(stream->InitializeFromMemory(bytes.data(), static_cast<DWORD>(bytes.size())));
    ComPtr<IWICBitmapDecoder> decoder;
    check(factory->CreateDecoderFromStream(stream.Get(), nullptr, WICDecodeMetadataCacheOnLoad,
                                          decoder.GetAddressOf()));
    GUID container{};
    check(decoder->GetContainerFormat(&container));
    require(IsEqualGUID(container, encoding.container) != FALSE);

    DecodedImage image{};
    image.format = encoding.format;
    check(decoder->GetFrameCount(&image.frame_count));
    require(image.frame_count > 0);
    ComPtr<IWICBitmapFrameDecode> frame;
    check(decoder->GetFrame(0, frame.GetAddressOf()));
    check(frame->GetSize(&image.source_width, &image.source_height));
    dimensions(image.source_width, image.source_height, limit);
    if (encoding.checked_dimensions.first != 0)
        require(encoding.checked_dimensions == Dimensions(image.source_width, image.source_height));
    image.orientation = exif_orientation(frame.Get());
    image.width = image.orientation >= 5 ? image.source_height : image.source_width;
    image.height = image.orientation >= 5 ? image.source_width : image.source_height;

    const auto color = source_color(factory.Get(), frame.Get());
    image.color_profile_present = color.Get() != nullptr;
    const auto bitmap = srgb_source(factory.Get(), frame.Get(), color.Get());
    Bytes pixels(std::size_t(image.source_width) * image.source_height * 4);
    check(bitmap->CopyPixels(nullptr, image.source_width * 4, static_cast<UINT>(pixels.size()), pixels.data()));
    orient_and_composite(image, std::move(pixels));
    return image;
}

} // namespace scrapper::windows_processing
