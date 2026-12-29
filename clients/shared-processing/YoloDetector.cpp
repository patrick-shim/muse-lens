#include "YoloDetector.h"
#include <onnxruntime_cxx_api.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <limits>
#include <numeric>
#include <unordered_map>
#include <utility>

namespace muselens::processing {
namespace {
constexpr int side = 640;
constexpr std::size_t anchors = 8400;
constexpr std::size_t channels = 84;
constexpr std::size_t maximum_pixels = 80000000;
constexpr float nms_threshold = 0.45F;
constexpr std::size_t maximum_detections = 50;
// ORT diagnostics may contain private model/cache paths. Public callers receive
// only the closed Failure enum and resolved provider/fallback observation.
void ORT_API_CALL closed_runtime_log(void*, OrtLoggingLevel, const char*, const char*, const char*, const char*) noexcept {}

void require(bool value, Failure failure) {
    if (!value) throw DetectorError(failure);
}

float overlap(const Detection& a, const Detection& b) {
    const float w = std::max(0.0F, std::min(a.x + a.width, b.x + b.width) - std::max(a.x, b.x));
    const float h = std::max(0.0F, std::min(a.y + a.height, b.y + b.height) - std::max(a.y, b.y));
    const float intersection = w * h;
    const float area = a.width * a.height + b.width * b.height - intersection;
    return area > 0 ? intersection / area : 0;
}
} // namespace

PreparedImage prepare_image(const Pixels& pixels) {
    require(pixels.rgba && pixels.width > 0 && pixels.height > 0 &&
            pixels.width <= maximum_pixels && pixels.height <= maximum_pixels &&
            pixels.width <= maximum_pixels / pixels.height &&
            pixels.byte_size == pixels.width * pixels.height * 4, Failure::InvalidInput);
    const double scale = std::min(double(side) / pixels.width, double(side) / pixels.height);
    const int width = std::max(1, int(std::round(pixels.width * scale)));
    const int height = std::max(1, int(std::round(pixels.height * scale)));
    require(width <= side && height <= side, Failure::InvalidInput);
    PreparedImage image{std::vector<float>(3 * side * side, 114.0F / 255.0F),
                        pixels.width, pixels.height, scale, (side - width) / 2, (side - height) / 2};
    for (int y = 0; y < height; ++y) {
        const double source_y = std::clamp((y + 0.5) * double(pixels.height) / height - 0.5,
                                           0.0, double(pixels.height - 1));
        const auto y0 = std::size_t(std::floor(source_y));
        const auto y1 = std::min(y0 + 1, pixels.height - 1);
        const double dy = source_y - y0;
        for (int x = 0; x < width; ++x) {
            const double source_x = std::clamp((x + 0.5) * double(pixels.width) / width - 0.5,
                                               0.0, double(pixels.width - 1));
            const auto x0 = std::size_t(std::floor(source_x));
            const auto x1 = std::min(x0 + 1, pixels.width - 1);
            const double dx = source_x - x0;
            for (int c = 0; c < 3; ++c) {
                const auto pixel = [&](std::size_t xx, std::size_t yy) {
                    return double(pixels.rgba[(yy * pixels.width + xx) * 4 + std::size_t(c)]);
                };
                const double top = pixel(x0, y0) * (1 - dx) + pixel(x1, y0) * dx;
                const double bottom = pixel(x0, y1) * (1 - dx) + pixel(x1, y1) * dx;
                const auto index = std::size_t(c * side * side + (y + image.top) * side + x + image.left);
                image.tensor[index] = float((top * (1 - dy) + bottom * dy) / 255.0);
            }
        }
    }
    return image;
}

namespace {
// Everything from `floor` on. A box without sense below `threshold` was never looked at, so
// it is left out instead of failing the photo.
std::vector<Detection> decode_from(const float* values, std::size_t count, const PreparedImage& image,
                                   float floor, float threshold) {
    require(values && count == channels * anchors && std::isfinite(threshold) &&
            threshold >= 0 && threshold <= 1 && image.source_width > 0 && image.source_height > 0 &&
            std::isfinite(image.scale) && image.scale > 0, Failure::InvalidModel);
    for (std::size_t i = 0; i < count; ++i) {
        require(std::isfinite(values[i]), Failure::InvalidModel);
        if (i >= 4 * anchors) require(values[i] >= 0 && values[i] <= 1, Failure::InvalidModel);
    }
    std::vector<Detection> candidates;
    candidates.reserve(anchors);
    for (std::size_t i = 0; i < anchors; ++i) {
        // The pinned COCO export has independent class confidences. Never use
        // the highest other class as evidence against an eligible person.
        const float confidence = values[4 * anchors + i];
        if (confidence < floor) continue;
        const double cx = values[i], cy = values[anchors + i];
        const double width = values[2 * anchors + i], height = values[3 * anchors + i];
        const bool sensible = width >= 0 && height >= 0 && width <= 1e6 && height <= 1e6 &&
                              std::abs(cx) <= 1e6 && std::abs(cy) <= 1e6;
        if (!sensible && confidence < threshold) continue;
        require(sensible, Failure::InvalidModel);
        const auto x = [&](double n) { return std::clamp((n - image.left) / image.scale / image.source_width, 0.0, 1.0); };
        const auto y = [&](double n) { return std::clamp((n - image.top) / image.scale / image.source_height, 0.0, 1.0); };
        const double left = x(cx - width / 2), right = x(cx + width / 2);
        const double top = y(cy - height / 2), bottom = y(cy + height / 2);
        if (right <= left || bottom <= top) continue; // Padding is not source content.
        candidates.push_back({confidence, float(left), float(top), float(right - left), float(bottom - top)});
    }
    std::stable_sort(candidates.begin(), candidates.end(), [](const auto& a, const auto& b) { return a.score > b.score; });
    std::vector<Detection> selected;
    for (const auto& candidate : candidates) {
        if (std::none_of(selected.begin(), selected.end(), [&](const auto& prior) { return overlap(candidate, prior) > nms_threshold; })) {
            selected.push_back(candidate);
            if (selected.size() == maximum_detections) break;
        }
    }
    return selected;
}
} // namespace

std::vector<Detection> decode_people(const float* values, std::size_t count,
                                    const PreparedImage& image, float threshold) {
    return decode_from(values, count, image, threshold, threshold);
}

Seen see_people(const float* values, std::size_t count, const PreparedImage& image, float threshold) {
    // Sorted by score and thinned from the top, so the fainter ones never change the others.
    auto people = decode_from(values, count, image, std::min(threshold, faintest), threshold);
    const float best = people.empty() ? 0 : people.front().score;
    people.erase(std::find_if(people.begin(), people.end(), [&](const auto& person) { return person.score < threshold; }),
                 people.end());
    return {std::move(people), best};
}

Decision judge(const std::vector<Detection>& people, const Thresholds& thresholds) noexcept {
    const auto any = [&](float threshold) {
        return std::any_of(people.begin(), people.end(), [&](const auto& person) { return person.score >= threshold; });
    };
    if (any(thresholds.certain)) return Decision::Human;
    return any(thresholds.lowest()) ? Decision::Uncertain : Decision::NoHuman;
}
const char* name(Decision decision) noexcept {
    switch (decision) {
        case Decision::Human: return "human";
        case Decision::Uncertain: return "uncertain";
        case Decision::NoHuman: break;
    }
    return "no_human";
}

struct YoloDetector::Impl {
    Ort::Env environment{ORT_LOGGING_LEVEL_WARNING, "muselens-person", closed_runtime_log, nullptr};
    std::filesystem::path model;
    std::filesystem::path translated;
    std::unique_ptr<Ort::Session> automatic;
    std::unique_ptr<Ort::Session> cpu;
    std::string actual;
    bool did_fallback = false;

    Impl(const std::filesystem::path& path, Device device, const std::filesystem::path& kept)
        : model(path), translated(kept) {
        try {
            const auto available = Ort::GetAvailableProviders();
            const auto has = [&](const char* name) { return std::find(available.begin(), available.end(), name) != available.end(); };
            std::string preferred = "onnx_cpu";
            if (device == Device::Auto) {
#if defined(__APPLE__)
                if (has("CoreMLExecutionProvider")) preferred = "onnx_coreml";
#else
                if (has("CUDAExecutionProvider")) preferred = "onnx_cuda";
#endif
            }
            try {
                automatic = create_warm(preferred);
                actual = preferred;
                if (actual != "onnx_cpu") {
                    cpu = create("onnx_cpu");
                    warmup(*cpu);
                }
            } catch (...) {
                if (preferred == "onnx_cpu") throw;
                did_fallback = true;
                automatic = create("onnx_cpu");
                warmup(*automatic);
                actual = "onnx_cpu";
            }
        } catch (const DetectorError&) { throw; }
          catch (...) { throw DetectorError(Failure::Initialization); }
    }

    // A translation that was cut off while it was written must not cost the chips for good.
    std::unique_ptr<Ort::Session> create_warm(const std::string& provider) {
        const auto warm = [&] { auto session = create(provider); warmup(*session); return session; };
        if (provider != "onnx_coreml" || translated.empty()) return warm();
        try { return warm(); } catch (...) {
            std::error_code ignored;
            std::filesystem::remove_all(translated, ignored);
            translated.clear();
            return warm();
        }
    }

    std::unique_ptr<Ort::Session> create(const std::string& provider) {
        Ort::SessionOptions options;
        options.SetIntraOpNumThreads(2);
        options.SetInterOpNumThreads(1);
        options.SetGraphOptimizationLevel(GraphOptimizationLevel::ORT_ENABLE_ALL);
        // The pinned export declares symbolic axes; every execution is still
        // bounded to this one batch and 640-square input, including provider warmup.
        Ort::ThrowOnError(Ort::GetApi().AddFreeDimensionOverrideByName(options, "batch", 1));
        Ort::ThrowOnError(Ort::GetApi().AddFreeDimensionOverrideByName(options, "height", side));
        Ort::ThrowOnError(Ort::GetApi().AddFreeDimensionOverrideByName(options, "width", side));
        if (provider == "onnx_coreml") {
            std::unordered_map<std::string, std::string> coreml{{"ModelFormat", "MLProgram"}, {"MLComputeUnits", "ALL"}, {"RequireStaticInputShapes", "1"}};
            if (!translated.empty()) coreml.emplace("ModelCacheDirectory", translated.string());
            options.AppendExecutionProvider("CoreML", coreml);
        } else if (provider == "onnx_cuda") {
            OrtCUDAProviderOptions cuda{};
            cuda.device_id = 0;
            options.AppendExecutionProvider_CUDA(cuda);
        }
        auto session = std::make_unique<Ort::Session>(environment, model.c_str(), options);
        require(session->GetInputCount() == 1 && session->GetOutputCount() == 1, Failure::InvalidModel);
        const auto input_type = session->GetInputTypeInfo(0);
        const auto output_type = session->GetOutputTypeInfo(0);
        const auto input = input_type.GetTensorTypeAndShapeInfo();
        const auto output = output_type.GetTensorTypeAndShapeInfo();
        const auto input_shape = input.GetShape();
        const auto output_shape = output.GetShape();
        require(input.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT && input_shape.size() == 4 &&
                (input_shape[0] == 1 || input_shape[0] == -1) && input_shape[1] == 3 &&
                (input_shape[2] == side || input_shape[2] == -1) && (input_shape[3] == side || input_shape[3] == -1) &&
                output.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT &&
                output_shape.size() == 3 && (output_shape[0] == 1 || output_shape[0] == -1) &&
                output_shape[1] == std::int64_t(channels) && (output_shape[2] == std::int64_t(anchors) || output_shape[2] == -1), Failure::InvalidModel);
        Ort::AllocatorWithDefaultOptions allocator;
        const auto input_name = session->GetInputNameAllocated(0, allocator);
        const auto output_name = session->GetOutputNameAllocated(0, allocator);
        require(std::string(input_name.get()) == "images" && std::string(output_name.get()) == "output0", Failure::InvalidModel);
        return session;
    }

    Seen run(Ort::Session& session, PreparedImage& image, float threshold) {
        auto memory = Ort::MemoryInfo::CreateCpu(OrtArenaAllocator, OrtMemTypeDefault);
        const std::array<std::int64_t, 4> shape{1, 3, side, side};
        auto input = Ort::Value::CreateTensor<float>(memory, image.tensor.data(), image.tensor.size(), shape.data(), shape.size());
        const char* inputs[] = {"images"};
        const char* outputs[] = {"output0"};
        auto result = session.Run(Ort::RunOptions{nullptr}, inputs, &input, 1, outputs, 1);
        require(result.size() == 1 && result[0].IsTensor(), Failure::InvalidModel);
        const auto info = result[0].GetTensorTypeAndShapeInfo();
        require(info.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT &&
                info.GetShape() == std::vector<std::int64_t>({1, std::int64_t(channels), std::int64_t(anchors)}), Failure::InvalidModel);
        return see_people(result[0].GetTensorData<float>(), info.GetElementCount(), image, threshold);
    }

    void warmup(Ort::Session& session) {
        PreparedImage image{std::vector<float>(3 * side * side, 114.0F / 255.0F), side, side, 1, 0, 0};
        (void)run(session, image, 0.4F);
    }
};

YoloDetector::YoloDetector(const std::filesystem::path& model, Device device, const std::filesystem::path& translated) {
    require(std::string(runtime_version()) == "1.31.1", Failure::Initialization);
    impl_ = std::make_unique<Impl>(model, device, translated);
}
YoloDetector::~YoloDetector() = default;
std::string YoloDetector::provider() const { return impl_->actual; }
bool YoloDetector::fallback() const { return impl_->did_fallback; }
const char* YoloDetector::runtime_version() noexcept { return OrtGetApiBase()->GetVersionString(); }

Result YoloDetector::infer(const Pixels& pixels, float threshold, Device device) {
    auto image = prepare_image(pixels);
    require(std::isfinite(threshold) && threshold >= 0 && threshold <= 1, Failure::InvalidInput);
    const auto found = [](Seen seen, const std::string& provider, bool fallback) {
        return Result{std::move(seen.people), seen.best, provider, fallback};
    };
    try {
        if (device == Device::Cpu && impl_->actual != "onnx_cpu") {
            if (!impl_->cpu) { impl_->cpu = impl_->create("onnx_cpu"); impl_->warmup(*impl_->cpu); }
            return found(impl_->run(*impl_->cpu, image, threshold), "onnx_cpu", false);
        }
        try {
            return found(impl_->run(*impl_->automatic, image, threshold), impl_->actual, impl_->did_fallback);
        } catch (...) {
            if (impl_->actual == "onnx_cpu") throw;
            impl_->automatic = impl_->create("onnx_cpu");
            impl_->warmup(*impl_->automatic);
            impl_->actual = "onnx_cpu";
            impl_->did_fallback = true;
            return found(impl_->run(*impl_->automatic, image, threshold), impl_->actual, true);
        }
    } catch (...) { throw DetectorError(Failure::Inference); }
}
} // namespace muselens::processing
