#pragma once

#include <cstdint>
#include <string_view>
#include <vector>

namespace scrapper::windows_processing {

struct ImageFormat {
    std::string_view name;
    std::string_view mime;
    std::string_view suffix;
};

struct DecodedImage {
    ImageFormat format;
    unsigned source_width;
    unsigned source_height;
    unsigned width;
    unsigned height;
    unsigned orientation;
    unsigned frame_count;
    bool color_profile_present;
    bool has_alpha;
    std::vector<std::uint8_t> rgba;
};

class ImagingApartment final {
public:
    ImagingApartment();
    ~ImagingApartment();
    ImagingApartment(const ImagingApartment&) = delete;
    ImagingApartment& operator=(const ImagingApartment&) = delete;
};

DecodedImage decode_image(std::vector<std::uint8_t>& bytes, std::string_view declared,
                          std::uint64_t pixel_limit);

} // namespace scrapper::windows_processing
