#pragma once

#include <cstddef>
#include <cstdint>
#include <exception>
#include <filesystem>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace muselens::processing {

enum class Device { Auto, Cpu };
enum class Failure { InvalidInput, InvalidModel, Initialization, Inference };

class DetectorError final : public std::exception {
public:
    explicit DetectorError(Failure failure) noexcept : failure_(failure) {}
    Failure failure() const noexcept { return failure_; }
    const char* what() const noexcept override { return "person_inference_failed"; }
private:
    Failure failure_;
};

struct Pixels {
    const std::uint8_t* rgba;
    std::size_t byte_size;
    std::size_t width;
    std::size_t height;
};

struct PreparedImage {
    std::vector<float> tensor;
    std::size_t source_width;
    std::size_t source_height;
    double scale;
    int left;
    int top;
};

struct Detection {
    float score;
    float x;
    float y;
    float width;
    float height;
};

// From this score on the detector tells what it saw, also in a photo that is not saved. The
// owner needs it to see which photos another line would have saved.
constexpr float faintest = 0.01F;

struct Seen {
    std::vector<Detection> people;
    // The highest score of all, also below the asked threshold. Nothing at all is 0.
    float best;
};

struct Result {
    std::vector<Detection> people;
    float best;
    std::string provider;
    bool fallback;
    bool human() const noexcept { return !people.empty(); }
};

// Policy 2 has one value and saves a person from there on. Policy 3 also has a lower one:
// between the two a photo is uncertain and is saved too.
enum class Decision { NoHuman, Uncertain, Human };
struct Thresholds {
    float certain;
    std::optional<float> uncertain;
    float lowest() const noexcept { return uncertain.value_or(certain); }
};
Decision judge(const std::vector<Detection>& people, const Thresholds& thresholds) noexcept;
const char* name(Decision decision) noexcept;

// These functions are shared by the runtime and maintained tensor/preprocessing
// checks. Pixels are oriented sRGB RGBA8 composited on white by the host adapter.
PreparedImage prepare_image(const Pixels& pixels);
std::vector<Detection> decode_people(const float* values, std::size_t count,
                                    const PreparedImage& image, float threshold);
Seen see_people(const float* values, std::size_t count, const PreparedImage& image, float threshold);

// One serial owner per worker. No file/network/credential capability is exposed
// during inference; the model path is supplied once by the trusted host adapter.
class YoloDetector final {
public:
    // CoreML translates the model for its chips. `translated` is a folder of this model alone that
    // keeps the translation for the next start; without one it is made again each time.
    explicit YoloDetector(const std::filesystem::path& model, Device device = Device::Auto,
                          const std::filesystem::path& translated = {});
    ~YoloDetector();
    YoloDetector(const YoloDetector&) = delete;
    YoloDetector& operator=(const YoloDetector&) = delete;
    Result infer(const Pixels& pixels, float threshold, Device device = Device::Auto);
    std::string provider() const;
    bool fallback() const;
    static const char* runtime_version() noexcept;
private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

} // namespace muselens::processing
