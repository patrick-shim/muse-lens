#pragma once

#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace muselens::windows_processing {

constexpr std::size_t maximum_bytes = 50 * 1024 * 1024;
constexpr std::uint64_t maximum_pixels = 80'000'000;

void require(bool condition);
std::filesystem::path request_path(std::string_view value);
std::string sha256(const std::vector<std::uint8_t>& bytes);

enum class CudaRuntime { NotPackaged, Unavailable, Ready };
CudaRuntime prepare_optional_cuda_runtime();

// Keep each ancestor open without delete sharing. A resource also denies write and
// delete sharing, so ORT can initialize from the exact verified model. A private file
// is a photo that the engine itself still holds with write and delete access, so
// it shares both; its bytes are read once and count only with the expected digest.
class BoundFile final {
public:
    BoundFile(std::filesystem::path path, bool private_file);
    ~BoundFile();
    BoundFile(const BoundFile&) = delete;
    BoundFile& operator=(const BoundFile&) = delete;

    std::vector<std::uint8_t> read(std::size_t limit) const;
    const std::filesystem::path& path() const;

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

} // namespace muselens::windows_processing
