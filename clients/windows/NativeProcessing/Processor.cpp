#include "ProcessingFiles.h"
#include "WindowsImage.h"
#include "YoloDetector.h"

#include <windows.h>
#include <nlohmann/json.hpp>

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <limits>
#include <optional>
#include <set>
#include <string>
#include <system_error>

namespace muselens::windows_processing {
namespace {

using Json = nlohmann::json;
using Clock = std::chrono::steady_clock;
constexpr std::size_t maximum_frame = 1'048'576;
constexpr std::size_t maximum_result = 65'536;
constexpr std::string_view approved_manifest = "a37e57aaed8f2e3905be70c2566ae0f94aec2249bd0b3d5ef5c0b722abbace8d";
constexpr std::string_view approved_models = "404d0f22e8c3369653e9f4b51cfc70a0516197f6f9b5608e14bc0740a904b5ec";
constexpr std::string_view approved_preprocessing = "9244ef3b13f578f3360ec71d4fe77d3182f76f09669d098359a43f51c506719a";
constexpr std::string_view analyzer = "native-yolo11-person-v2";
constexpr std::string_view decision_policy = "person-only-confidence-v2";
constexpr std::string_view uncertain_decision_policy = "person-or-uncertain-confidence-v3";

Json strict_json(std::string_view input) {
    std::vector<std::set<std::string>> objects;
    return Json::parse(input.begin(), input.end(), [&](int depth, Json::parse_event_t event, Json& value) {
        require(depth <= 32);
        if (event == Json::parse_event_t::object_start) objects.emplace_back();
        if (event == Json::parse_event_t::key)
            require(!objects.empty() && objects.back().insert(value.get<std::string>()).second);
        if (event == Json::parse_event_t::object_end) objects.pop_back();
        return true;
    });
}

bool keys(const Json& value, std::initializer_list<std::string_view> fields) {
    return value.is_object() && value.size() == fields.size() &&
        std::all_of(fields.begin(), fields.end(), [&](auto field) { return value.contains(field); });
}

std::string_view text(const Json& value) { return value.get_ref<const std::string&>(); }

std::uint64_t integer(const Json& value, std::uint64_t minimum, std::uint64_t maximum) {
    require(value.is_number_unsigned());
    const auto result = value.get<std::uint64_t>();
    require(result >= minimum && result <= maximum);
    return result;
}

double number(const Json& value, double minimum, double maximum) {
    require(value.is_number());
    const auto result = value.get<double>();
    require(std::isfinite(result) && result >= minimum && result <= maximum);
    return result;
}

bool digest(std::string_view value) {
    return value.size() == 64 && std::all_of(value.begin(), value.end(), [](auto c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
    });
}

bool image_mime(std::string_view value) {
    constexpr std::array<std::string_view, 6> formats{
        "image/jpeg", "image/png", "image/webp", "image/avif", "image/heic", "image/heif",
    };
    return std::find(formats.begin(), formats.end(), value) != formats.end();
}

struct Request {
    std::uint64_t id;
    double timeout;
    std::string_view operation;
    const Json& arguments;
};

Request validate(const Json& input, std::uint64_t previous_id) {
    require(keys(input, {"v", "type", "id", "generation", "op", "args", "timeout"}) &&
            integer(input.at("v"), 1, 1) == 1 && input.at("type") == "request" &&
            integer(input.at("generation"), 0, 0) == 0);
    const auto id = integer(input.at("id"), previous_id + 1, std::numeric_limits<std::int64_t>::max() - 1);
    const auto operation = text(input.at("op"));
    const auto timeout = number(input.at("timeout"), 0.1, 600);
    const auto& args = input.at("args");
    if (operation == "processing_readiness") {
        require(args.is_object() && args.empty());
    } else {
        const bool inspect = operation == "inspect_image";
        require(inspect ? keys(args, {"path", "declared_mime", "expected_sha256", "expected_byte_size"}) :
                          operation == "analyze_image" &&
                          keys(args, {"path", "declared_mime", "expected_sha256", "expected_byte_size", "policy"}));
        (void)request_path(text(args.at("path")));
        const auto mime = text(args.at("declared_mime"));
        require((image_mime(mime) || (inspect && mime == "application/octet-stream")) &&
                digest(text(args.at("expected_sha256"))));
        (void)integer(args.at("expected_byte_size"), 1, maximum_bytes);
        if (!inspect)
            require(args.at("policy").is_object() && args.at("policy").dump().size() <= 262'144);
    }
    return {id, timeout, operation, args};
}

struct Original {
    DecodedImage image;
    std::string hash;
    std::size_t size;
};

Original original(const Json& args, std::uint64_t limit, std::string_view& step) {
    step = "file";
    const BoundFile file(request_path(text(args.at("path"))), true);
    const auto expected = integer(args.at("expected_byte_size"), 1, maximum_bytes);
    auto bytes = file.read(static_cast<std::size_t>(expected));
    step = "digest";
    require(bytes.size() == expected);
    const auto hash = sha256(bytes);
    require(hash == text(args.at("expected_sha256")));
    step = "decode";
    return {decode_image(bytes, text(args.at("declared_mime")), limit), hash, bytes.size()};
}

struct Policy {
    std::string_view hash;
    std::string_view decisions;
    double threshold;
    std::optional<double> uncertain;
    std::uint64_t limit;
    processing::Device device;

    processing::Thresholds thresholds() const {
        processing::Thresholds result{static_cast<float>(threshold), std::nullopt};
        if (uncertain) result.uncertain = static_cast<float>(*uncertain);
        return result;
    }
    // What every report says about the values it was made with.
    Json component(Json fields) const {
        fields["component"] = "yolo11_person";
        fields["confidence_threshold"] = threshold;
        if (uncertain) fields["uncertain_threshold"] = *uncertain;
        fields["model_verified"] = true;
        return fields;
    }
};

Policy policy(const Json& value) {
    const auto hash = text(value.at("policy_sha256"));
    const auto& filter = value.at("person_filter");
    const bool uncertain = integer(value.at("contract_version"), 2, 3) == 3;
    const auto decisions = uncertain ? uncertain_decision_policy : decision_policy;
    require(digest(hash) &&
            text(value.at("model_manifest_sha256")) == approved_models &&
            text(value.at("analyzer_version")) == analyzer &&
            text(value.at("decision_policy_version")) == decisions &&
            (uncertain ? keys(filter, {"confidence_threshold", "uncertain_threshold", "device", "max_decode_pixels"})
                       : keys(filter, {"confidence_threshold", "device", "max_decode_pixels"})));
    const auto device = text(filter.at("device"));
    require(device == "auto" || device == "cpu");
    const auto threshold = number(filter.at("confidence_threshold"), 0, 1);
    std::optional<double> lower;
    if (uncertain) {
        lower = number(filter.at("uncertain_threshold"), 0, 1);
        require(*lower > 0 && *lower < threshold);
    }
    return {hash, decisions, threshold, lower,
            integer(filter.at("max_decode_pixels"), 1, maximum_pixels),
            device == "cpu" ? processing::Device::Cpu : processing::Device::Auto};
}

struct Observation {
    const char* decision;
    bool error;
    std::string provider;
    bool fallback;
    Json component;
};

Observation inference(processing::YoloDetector& detector, const DecodedImage& image, const Policy& policy,
                      CudaRuntime cuda_runtime) {
    const bool automatic = policy.device == processing::Device::Auto;
    const auto used_fallback = [&](bool detector_fallback) {
        return automatic && (cuda_runtime == CudaRuntime::Unavailable || detector_fallback);
    };
    auto boxes = Json::array();
    const auto thresholds = policy.thresholds();
    try {
        require(image.frame_count == 1);
        const auto result = detector.infer({image.rgba.data(), image.rgba.size(), image.width, image.height},
                                           thresholds.lowest(), policy.device);
        for (const auto& box : result.people)
            boxes.push_back({{"score", box.score},
                             {"bbox_xywh", Json::array({box.x, box.y, box.width, box.height})}});
        const auto* decision = processing::name(processing::judge(result.people, thresholds));
        return {decision, false, result.provider, used_fallback(result.fallback),
                policy.component({{"state", "ok"}, {"decision", decision},
                 {"score", result.best},
                 {"detection_count", boxes.size()}, {"detections", boxes}, {"error_type", nullptr}})};
    } catch (...) {
        const auto* error = image.frame_count == 1 ? "native_inference_failed" : "multiple_source_frames";
        return {"uncertain", true, automatic ? detector.provider() : "onnx_cpu",
                used_fallback(detector.fallback()),
                policy.component({{"state", "error"}, {"decision", "uncertain"}, {"score", nullptr},
                 {"detection_count", 0}, {"detections", Json::array()}, {"error_type", error}})};
    }
}

class Worker final {
public:
    explicit Worker(std::filesystem::path resources) : resources_(std::move(resources)) {}

    // The part of the work that ran last, for the log when a request fails.
    std::string_view step() const { return step_; }

    Json run(const Request& request) {
        step_ = "request";
        if (request.operation == "processing_readiness") return readiness();
        if (request.operation == "inspect_image") {
            const auto file = original(request.arguments, maximum_pixels, step_);
            return {{"mime", file.image.format.mime}, {"width", file.image.width},
                    {"height", file.image.height}, {"byte_size", file.size}, {"sha256", file.hash}};
        }
        return analyze(request.arguments);
    }

private:
    void prepare() {
        if (detector_) return;
        step_ = "model";
        const auto manifest = BoundFile(resources_ / L"native-processing.json", false).read(65'536);
        require(sha256(manifest) == approved_manifest);
        const auto document = strict_json({reinterpret_cast<const char*>(manifest.data()), manifest.size()});
        require(integer(document.at("manifest_version"), 2, 2) == 2 &&
                text(document.at("provider")) == "onnxruntime" &&
                text(document.at("model_manifest_sha256")) == approved_models &&
                text(document.at("preprocessing_manifest_sha256")) == approved_preprocessing &&
                text(document.at("analyzer_version")) == analyzer &&
                text(document.at("decision_policy_version")) == decision_policy);
        const auto& models = document.at("model_artifacts").at("models");
        require(keys(models, {"yolo11_person"}));
        const auto& model = models.at("yolo11_person");
        require(text(model.at("filename")) == "yolo11n.onnx" &&
                text(model.at("model_id")) == "ultralytics/yolo11n");
        auto bound = std::make_unique<BoundFile>(resources_ / L"Models" / L"yolo11n.onnx", false);
        const auto expected = integer(model.at("byte_size"), 1, maximum_bytes);
        const auto bytes = bound->read(static_cast<std::size_t>(expected));
        require(bytes.size() == expected && sha256(bytes) == text(model.at("sha256")));
        const auto cuda_runtime = prepare_optional_cuda_runtime();
        const auto device = cuda_runtime == CudaRuntime::Ready ? processing::Device::Auto : processing::Device::Cpu;
        auto detector = std::make_unique<processing::YoloDetector>(bound->path(), device);
        model_ = std::move(bound);
        detector_ = std::move(detector);
        cuda_runtime_ = cuda_runtime;
    }

    Json readiness() {
        prepare();
        return {{"provider", detector_->provider()}, {"model_manifest", approved_models},
                {"detector_version", analyzer}, {"decision_policy_version", decision_policy},
                {"preprocessing_manifest_sha256", approved_preprocessing},
                {"models", Json::array({"ultralytics/yolo11n"})}};
    }

    Json analyze(const Json& args) {
        prepare();
        step_ = "policy";
        const auto settings = policy(args.at("policy"));
        const auto file = original(args, settings.limit, step_);
        const auto& image = file.image;
        step_ = "report";
        auto observation = inference(*detector_, image, settings, cuda_runtime_);
        Json metadata = {{"width", image.source_width}, {"height", image.source_height},
                         {"format", image.format.name}, {"mime_type", image.format.mime},
                         {"file_suffix", image.format.suffix}};
        Json evidence = {
            {"original_sha256", file.hash}, {"original_byte_size", file.size},
            {"preprocessing_manifest_sha256", approved_preprocessing},
            {"components", Json::array({std::move(observation.component)})},
            {"provider_fallback", observation.fallback}, {"extractor", "WIC-primary-image"},
            {"source_width", image.source_width}, {"source_height", image.source_height},
            {"oriented_width", image.width}, {"oriented_height", image.height},
            {"exif_orientation", image.orientation}, {"orientation_applied", image.orientation != 1},
            {"source_image_count", image.frame_count}, {"primary_frame_only", image.frame_count > 1},
            {"wic_color_context_present", image.color_profile_present}, {"has_alpha", image.has_alpha},
        };
        Json versions = {{"onnxruntime", processing::YoloDetector::runtime_version()},
                         {"native_decoder", "Windows Imaging Component/sRGB-v1"},
                         {"jpeg_integrity", "libjpeg-turbo/3.2.0-stop-on-warning"},
                         {"png_integrity", "libpng/1.6.57-full-decode-stop-on-warning+chunks-CRC32"}};
        return {{"metadata", std::move(metadata)}, {"analysis", {
            {"decision", observation.decision}, {"had_error", observation.error},
            {"policy_sha256", settings.hash}, {"model_manifest_sha256", approved_models},
            {"analyzer_version", analyzer}, {"decision_policy_version", settings.decisions},
            {"runtime_provider", observation.provider}, {"runtime_versions", std::move(versions)},
            {"evidence", std::move(evidence)},
        }}};
    }

    const std::filesystem::path resources_;
    std::string_view step_;
    std::unique_ptr<BoundFile> model_;
    std::unique_ptr<processing::YoloDetector> detector_;
    CudaRuntime cuda_runtime_ = CudaRuntime::NotPackaged;
};

void write_all(HANDLE output, std::string_view value) {
    while (!value.empty()) {
        DWORD count = 0;
        require(WriteFile(output, value.data(), static_cast<DWORD>(value.size()), &count, nullptr) != FALSE &&
                count > 0);
        value.remove_prefix(count);
    }
}

void response(HANDLE output, Worker& worker, const Request& request) {
    const auto deadline = Clock::now() + std::chrono::duration<double>(request.timeout);
    Json frame{{"v", 1}, {"type", "response"}, {"id", request.id}, {"generation", 0}, {"ok", false}};
    std::string result;
    std::string reason;
    try {
        result = worker.run(request).dump();
        require(!result.empty() && result.size() <= maximum_result);
    } catch (const std::system_error& error) {
        result.clear();
        reason = std::string(worker.step()) + "_error_" +
            std::to_string(static_cast<unsigned long>(error.code().value()));
    } catch (...) {
        result.clear();
        reason = worker.step();
    }
    if (Clock::now() >= deadline) {
        frame["code"] = "timeout";
    } else if (result.empty()) {
        frame["code"] = "processing_failed";
        frame["reason"] = std::move(reason);
    } else {
        frame["ok"] = true;
        frame["result"] = std::move(result);
    }
    auto line = frame.dump();
    require(line.size() < maximum_frame);
    line += '\n';
    write_all(output, line);
}

int serve(const wchar_t* resources) {
    const HANDLE input = GetStdHandle(STD_INPUT_HANDLE);
    const HANDLE output = GetStdHandle(STD_OUTPUT_HANDLE);
    require(GetFileType(input) == FILE_TYPE_PIPE && GetFileType(output) == FILE_TYPE_PIPE);
    const ImagingApartment apartment;
    Worker worker(resources);
    std::array<char, 65'536> buffer{};
    std::string pending;
    std::uint64_t previous = 0;
    while (true) {
        DWORD count = 0;
        if (!ReadFile(input, buffer.data(), static_cast<DWORD>(buffer.size()), &count, nullptr))
            require(GetLastError() == ERROR_BROKEN_PIPE && count == 0);
        if (count == 0) {
            require(pending.empty());
            return 0;
        }
        std::string_view incoming(buffer.data(), count);
        while (!incoming.empty()) {
            const auto end = incoming.find('\n');
            const auto part = incoming.substr(0, end);
            require(part.size() + pending.size() < maximum_frame);
            pending.append(part);
            if (end == std::string_view::npos) break;
            const auto frame = strict_json(pending);
            const auto request = validate(frame, previous);
            previous = request.id;
            response(output, worker, request);
            pending.clear();
            incoming.remove_prefix(end + 1);
        }
    }
}

} // namespace
} // namespace muselens::windows_processing

int wmain(int argc, wchar_t** argv) {
    using namespace muselens::windows_processing;
    try {
        require(argc == 3 && std::wstring_view(argv[1]) == L"--resources");
        return serve(argv[2]);
    } catch (...) {
        constexpr std::string_view failure = "Native processing protocol failed.\n";
        DWORD count = 0;
        (void)WriteFile(GetStdHandle(STD_ERROR_HANDLE), failure.data(),
                        static_cast<DWORD>(failure.size()), &count, nullptr);
        return 1;
    }
}
