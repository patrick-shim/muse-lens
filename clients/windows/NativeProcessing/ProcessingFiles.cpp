#include "ProcessingFiles.h"

#include <windows.h>
#include <aclapi.h>
#include <bcrypt.h>
#if MUSELENS_CUDA_MAJOR != 0
#include <shlobj.h>
#include <algorithm>
#include <optional>
#endif

#include <array>
#include <stdexcept>
#include <system_error>
#include <utility>

namespace muselens::windows_processing {
namespace {

class Handle final {
public:
    explicit Handle(HANDLE value) : value_(value) {
        require(value_ != nullptr && value_ != INVALID_HANDLE_VALUE);
    }
    ~Handle() { if (value_ != nullptr) CloseHandle(value_); }
    Handle(const Handle&) = delete;
    Handle& operator=(const Handle&) = delete;
    Handle(Handle&& other) noexcept : value_(std::exchange(other.value_, nullptr)) {}
    HANDLE get() const { return value_; }

private:
    HANDLE value_;
};

struct LocalMemory {
    void operator()(void* value) const { if (value != nullptr) LocalFree(value); }
};

std::wstring checked_path(std::wstring_view path) {
    constexpr std::wstring_view extended = L"\\\\?\\";
    if (path.substr(0, extended.size()) == extended) path.remove_prefix(extended.size());
    require(path.size() >= 4 && path.size() <= 4096 &&
            ((path[0] >= L'A' && path[0] <= L'Z') || (path[0] >= L'a' && path[0] <= L'z')) &&
            path[1] == L':' && (path[2] == L'\\' || path[2] == L'/'));

    std::wstring normalized(path);
    for (auto& character : normalized) if (character == L'/') character = L'\\';
    std::size_t start = 3;
    while (true) {
        const auto end = normalized.find(L'\\', start);
        const auto component = std::wstring_view(normalized).substr(
            start, end == std::wstring::npos ? end : end - start);
        require(!component.empty() && component.size() <= 255 &&
                component.back() != L' ' && component.back() != L'.');
        for (const auto character : component)
            require(character >= 32 && character != 127 &&
                    std::wstring_view(L"<>:\"|?*").find(character) == std::wstring_view::npos);
        if (end == std::wstring::npos) break;
        start = end + 1;
    }
    return normalized;
}

std::vector<std::uint8_t> current_user() {
    HANDLE raw = nullptr;
    require(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw) != FALSE);
    const Handle token(raw);
    DWORD size = 0;
    require(!GetTokenInformation(token.get(), TokenUser, nullptr, 0, &size) &&
            GetLastError() == ERROR_INSUFFICIENT_BUFFER && size > 0 && size <= 4096);
    std::vector<std::uint8_t> information(size);
    require(GetTokenInformation(token.get(), TokenUser, information.data(), size, &size) != FALSE);
    const auto* user = reinterpret_cast<const TOKEN_USER*>(information.data());
    const DWORD sid_size = GetLengthSid(user->User.Sid);
    require(sid_size > 0 && sid_size <= SECURITY_MAX_SID_SIZE);
    std::vector<std::uint8_t> sid(sid_size);
    require(CopySid(sid_size, sid.data(), user->User.Sid) != FALSE);
    return sid;
}

void verify_private(HANDLE handle, PSID user) {
    PSID owner = nullptr;
    PACL acl = nullptr;
    PSECURITY_DESCRIPTOR raw = nullptr;
    const auto status = GetSecurityInfo(handle, SE_FILE_OBJECT,
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
        &owner, nullptr, &acl, nullptr, &raw);
    const std::unique_ptr<void, LocalMemory> descriptor(raw);
    require(status == ERROR_SUCCESS && owner != nullptr && acl != nullptr &&
            EqualSid(owner, user) && IsValidAcl(acl));
    ACL_SIZE_INFORMATION access{};
    require(GetAclInformation(acl, &access, sizeof(access), AclSizeInformation) != FALSE);
    for (DWORD index = 0; index < access.AceCount; ++index) {
        void* ace = nullptr;
        require(GetAce(acl, index, &ace) != FALSE);
        const auto* header = static_cast<const ACE_HEADER*>(ace);
        if (header->AceType == ACCESS_DENIED_ACE_TYPE) continue;
        require(header->AceType == ACCESS_ALLOWED_ACE_TYPE);
        auto* entry = static_cast<ACCESS_ALLOWED_ACE*>(ace);
        auto* sid = &entry->SidStart;
        require(EqualSid(sid, user) || IsWellKnownSid(sid, WinLocalSystemSid) ||
                IsWellKnownSid(sid, WinBuiltinAdministratorsSid));
    }
}

FILE_STANDARD_INFO file_information(HANDLE handle, bool directory) {
    FILE_ATTRIBUTE_TAG_INFO attributes{};
    FILE_STANDARD_INFO information{};
    require(GetFileType(handle) == FILE_TYPE_DISK &&
            GetFileInformationByHandleEx(handle, FileAttributeTagInfo, &attributes, sizeof(attributes)) &&
            (attributes.FileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)) == 0 &&
            GetFileInformationByHandleEx(handle, FileStandardInfo, &information, sizeof(information)) &&
            !information.DeletePending && (information.Directory != FALSE) == directory);
    return information;
}

Handle open_path(const std::wstring& path, bool directory, bool private_file) {
    const DWORD access = directory ? FILE_READ_ATTRIBUTES | (private_file ? READ_CONTROL : 0) : GENERIC_READ;
    const DWORD sharing = directory ? FILE_SHARE_READ | FILE_SHARE_WRITE
        : private_file ? FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE : FILE_SHARE_READ;
    const DWORD flags = FILE_FLAG_OPEN_REPARSE_POINT |
        (directory ? FILE_FLAG_BACKUP_SEMANTICS : FILE_FLAG_SEQUENTIAL_SCAN);
    const auto raw = CreateFileW(path.c_str(), access, sharing, nullptr, OPEN_EXISTING, flags, nullptr);
    if (raw == INVALID_HANDLE_VALUE)
        throw std::system_error(static_cast<int>(GetLastError()), std::system_category());
    Handle handle(raw);
    (void)file_information(handle.get(), directory);
    return handle;
}

#if MUSELENS_CUDA_MAJOR != 0

// Trust only administrator-managed program directories. Read-only group
// permissions are normal. Reject user ownership and other write grants.
bool trusted_installer(PSID sid) {
    if (IsWellKnownSid(sid, WinLocalSystemSid) || IsWellKnownSid(sid, WinBuiltinAdministratorsSid))
        return true;
    std::array<std::uint8_t, SECURITY_MAX_SID_SIZE> installer{};
    std::array<wchar_t, 64> domain{};
    DWORD size = static_cast<DWORD>(installer.size());
    DWORD domain_size = static_cast<DWORD>(domain.size());
    SID_NAME_USE use{};
    return LookupAccountNameW(nullptr, L"NT SERVICE\\TrustedInstaller", installer.data(),
            &size, domain.data(), &domain_size, &use) && EqualSid(sid, installer.data());
}

void verify_installed_path(HANDLE handle) {
    PSID owner = nullptr;
    PACL acl = nullptr;
    PSECURITY_DESCRIPTOR raw = nullptr;
    const auto status = GetSecurityInfo(handle, SE_FILE_OBJECT,
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
        &owner, nullptr, &acl, nullptr, &raw);
    const std::unique_ptr<void, LocalMemory> descriptor(raw);
    require(status == ERROR_SUCCESS && owner != nullptr && acl != nullptr &&
            IsValidAcl(acl) && trusted_installer(owner));
    ACL_SIZE_INFORMATION access{};
    require(GetAclInformation(acl, &access, sizeof(access), AclSizeInformation) != FALSE);
    constexpr DWORD write = GENERIC_ALL | GENERIC_WRITE | WRITE_DAC | WRITE_OWNER | DELETE |
        FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | FILE_DELETE_CHILD;
    for (DWORD index = 0; index < access.AceCount; ++index) {
        void* ace = nullptr;
        require(GetAce(acl, index, &ace) != FALSE);
        const auto* header = static_cast<const ACE_HEADER*>(ace);
        if ((header->AceFlags & INHERIT_ONLY_ACE) != 0 || header->AceType == ACCESS_DENIED_ACE_TYPE)
            continue;
        require(header->AceType == ACCESS_ALLOWED_ACE_TYPE);
        auto* entry = static_cast<ACCESS_ALLOWED_ACE*>(ace);
        require((entry->Mask & write) == 0 || trusted_installer(&entry->SidStart));
    }
}

struct InstalledDirectory {
    std::wstring path;
    std::vector<Handle> chain;
};

InstalledDirectory installed_directory(const std::filesystem::path& value, std::size_t program_files_length) {
    InstalledDirectory result{checked_path(value.native()), {}};
    const auto plain = std::wstring_view(result.path);
    const std::wstring drive = result.path.substr(0, 3);
    require(GetDriveTypeW(drive.c_str()) == DRIVE_FIXED);
    std::wstring absolute = L"\\\\?\\";
    absolute += drive;
    result.chain.push_back(open_path(absolute, true, false));
    for (std::size_t start = 3; start < plain.size();) {
        const auto separator = plain.find(L'\\', start);
        const auto end = separator == std::wstring_view::npos ? plain.size() : separator;
        absolute.append(plain.substr(start, end - start));
        const bool protected_path = end >= program_files_length;
        auto directory = open_path(absolute, true, protected_path);
        if (protected_path) verify_installed_path(directory.get());
        result.chain.push_back(std::move(directory));
        absolute += L'\\';
        start = end + 1;
    }
    return result;
}

void bind_installed_dlls(InstalledDirectory& directory, std::wstring_view mandatory_dll) {
    bool found = false;
    std::size_t entries = 0;
    for (const auto& entry : std::filesystem::directory_iterator(directory.path)) {
        require(++entries <= 512);
        const auto extension = entry.path().extension().native();
        if (CompareStringOrdinal(extension.c_str(), -1, L".dll", -1, TRUE) != CSTR_EQUAL) continue;
        auto library = open_path(L"\\\\?\\" + checked_path(entry.path().native()), false, false);
        verify_installed_path(library.get());
        require(file_information(library.get(), false).NumberOfLinks == 1);
        directory.chain.push_back(std::move(library));
        const auto basename = entry.path().filename().native();
        found = found || (CompareStringOrdinal(basename.data(), static_cast<int>(basename.size()),
            mandatory_dll.data(), static_cast<int>(mandatory_dll.size()), TRUE) == CSTR_EQUAL);
    }
    require(found);
}

std::optional<std::array<unsigned, 3>> runtime_version(std::wstring_view name, unsigned major) {
    if (name.size() < 4 || name.front() != L'v') return std::nullopt;
    name.remove_prefix(1);
    std::array<unsigned, 3> version{};
    for (std::size_t index = 0; index < version.size(); ++index) {
        const auto end = name.find(L'.');
        const auto part = name.substr(0, end);
        if (part.empty() || part.size() > 3) return std::nullopt;
        for (const auto character : part) {
            if (character < L'0' || character > L'9') return std::nullopt;
            version[index] = version[index] * 10 + static_cast<unsigned>(character - L'0');
        }
        if (end == std::wstring_view::npos)
            return index > 0 && version[0] == major ? std::optional{version} : std::nullopt;
        name.remove_prefix(end + 1);
    }
    return std::nullopt;
}

std::optional<InstalledDirectory> nvidia_runtime(const std::filesystem::path& root,
                                                 std::size_t program_files_length, unsigned major,
                                                 std::wstring_view dll) {
    try {
        const auto base = installed_directory(root, program_files_length);
        std::vector<std::pair<std::array<unsigned, 3>, std::filesystem::path>> candidates;
        std::size_t entries = 0;
        for (const auto& entry : std::filesystem::directory_iterator(base.path)) {
            require(++entries <= 128);
            if (const auto version = runtime_version(entry.path().filename().native(), major))
                candidates.emplace_back(*version, entry.path());
        }
        std::sort(candidates.rbegin(), candidates.rend());
        const std::array<std::filesystem::path, 2> suffixes{L"bin/x64", L"bin"};
        for (const auto& candidate : candidates) {
            for (const auto& suffix : suffixes) {
                const auto bin = candidate.second / suffix;
                try {
                    auto directory = installed_directory(bin, program_files_length);
                    bind_installed_dlls(directory, dll);
                    return directory;
                } catch (...) {
                    // An absent or unsafe installation candidate cannot be searched.
                }
            }
        }
    } catch (...) {
        // Missing optional libraries leave CUDA unavailable.
    }
    return std::nullopt;
}

class CudaLibraries final {
public:
    CudaLibraries() noexcept {
        try {
            std::array<wchar_t, MAX_PATH> system_directory{};
            const auto system_length = GetSystemDirectoryW(system_directory.data(),
                static_cast<UINT>(system_directory.size()));
            require(system_length > 0 && system_length < system_directory.size() &&
                    SetEnvironmentVariableW(L"PATH", system_directory.data()) != FALSE &&
                    SetDllDirectoryW(L"") != FALSE);
            require(SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) != FALSE);
            std::array<wchar_t, MAX_PATH> programs{};
            require(SUCCEEDED(SHGetFolderPathW(nullptr, CSIDL_PROGRAM_FILES, nullptr,
                                              SHGFP_TYPE_DEFAULT, programs.data())));
            const std::filesystem::path program_files(programs.data());
            const auto length = checked_path(program_files.native()).size();
            const std::wstring cudart = MUSELENS_CUDA_MAJOR == 12 ? L"cudart64_12.dll" : L"cudart64_13.dll";
            auto toolkit = nvidia_runtime(program_files / L"NVIDIA GPU Computing Toolkit" / L"CUDA",
                                          length, MUSELENS_CUDA_MAJOR, cudart);
            auto cudnn = nvidia_runtime(program_files / L"NVIDIA" / L"CUDNN", length, 9, L"cudnn64_9.dll");
            require(toolkit.has_value() && cudnn.has_value());
            add(std::move(*toolkit));
            add(std::move(*cudnn));
            // ONNX Runtime initializes its provider bridge before loading CUDA.
            // Bind the vendor imports first so its legacy loader can reuse them.
            const auto cublas = MUSELENS_CUDA_MAJOR == 12 ? L"cublas64_12.dll" : L"cublas64_13.dll";
            const auto cublas_lt = MUSELENS_CUDA_MAJOR == 12 ? L"cublasLt64_12.dll" : L"cublasLt64_13.dll";
            preload(0, cudart.c_str(), 0);
            preload(0, cublas_lt, 1);
            preload(0, cublas, 2);
            preload(1, L"cudnn64_9.dll", 3);
            ready_ = true;
        } catch (...) {
            // Session initialization decides whether to use CUDA or CPU.
        }
    }
    ~CudaLibraries() {
        for (auto it = modules_.rbegin(); it != modules_.rend(); ++it)
            if (*it != nullptr) FreeLibrary(*it);
        for (const auto cookie : cookies_) if (cookie != nullptr) RemoveDllDirectory(cookie);
    }

    bool ready() const { return ready_; }

private:
    void preload(std::size_t directory, const wchar_t* name, std::size_t slot) {
        const auto path = std::filesystem::path(directories_[directory].path) / name;
        modules_[slot] = LoadLibraryExW(path.c_str(), nullptr,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS);
        require(modules_[slot] != nullptr);
    }

    void add(InstalledDirectory directory) {
        directories_.push_back(std::move(directory));
        const auto cookie = AddDllDirectory(directories_.back().path.c_str());
        require(cookie != nullptr);
        cookies_[directories_.size() - 1] = cookie;
    }

    std::vector<InstalledDirectory> directories_;
    std::array<DLL_DIRECTORY_COOKIE, 2> cookies_{};
    std::array<HMODULE, 4> modules_{};
    bool ready_ = false;
};

#endif

} // namespace

void require(bool condition) {
    if (!condition) throw std::runtime_error("processing_failed");
}

std::filesystem::path request_path(std::string_view value) {
    require(!value.empty() && value.size() <= 4096);
    const auto length = static_cast<int>(value.size());
    const int count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, value.data(), length, nullptr, 0);
    require(count > 0);
    std::wstring decoded(static_cast<std::size_t>(count), L'\0');
    require(MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, value.data(), length,
                              decoded.data(), count) == count);
    return checked_path(decoded);
}

struct BoundFile::Impl {
    std::filesystem::path path;
    std::vector<Handle> directories;
    Handle file;

    Impl(std::filesystem::path input, bool private_file)
        : path(checked_path(input.native())), file(open(private_file)) {}

    Handle open(bool private_file) {
        std::wstring_view plain(path.native());
        std::wstring absolute = L"\\\\?\\";
        absolute.append(plain.substr(0, 3));
        require(GetDriveTypeW(absolute.c_str() + 4) == DRIVE_FIXED ||
                GetDriveTypeW(absolute.c_str() + 4) == DRIVE_REMOVABLE);
        directories.push_back(open_path(absolute, true, false));
        std::size_t start = 3;
        while (true) {
            const auto end = plain.find(L'\\', start);
            if (end == std::wstring_view::npos) break;
            absolute.append(plain.substr(start, end - start));
            const bool parent = plain.find(L'\\', end + 1) == std::wstring_view::npos;
            directories.push_back(open_path(absolute, true, private_file && parent));
            absolute += L'\\';
            start = end + 1;
        }
        require(!private_file || directories.size() > 1);
        absolute.append(plain.substr(start));
        auto leaf = open_path(absolute, false, private_file);
        if (private_file) {
            auto user = current_user();
            verify_private(directories.back().get(), user.data());
            verify_private(leaf.get(), user.data());
        }
        require(file_information(leaf.get(), false).NumberOfLinks == 1);
        path = std::move(absolute);
        return leaf;
    }
};

BoundFile::BoundFile(std::filesystem::path path, bool private_file)
    : impl_(std::make_unique<Impl>(std::move(path), private_file)) {}
BoundFile::~BoundFile() = default;
const std::filesystem::path& BoundFile::path() const { return impl_->path; }

std::vector<std::uint8_t> BoundFile::read(std::size_t limit) const {
    const HANDLE handle = impl_->file.get();
    const auto before = file_information(handle, false);
    require(before.EndOfFile.QuadPart > 0 &&
            static_cast<std::uint64_t>(before.EndOfFile.QuadPart) <= limit && before.NumberOfLinks == 1);
    std::vector<std::uint8_t> result(static_cast<std::size_t>(before.EndOfFile.QuadPart));
    std::size_t offset = 0;
    while (offset < result.size()) {
        DWORD count = 0;
        require(ReadFile(handle, result.data() + offset, static_cast<DWORD>(result.size() - offset),
                         &count, nullptr) && count > 0);
        offset += count;
    }
    const auto after = file_information(handle, false);
    require(after.EndOfFile.QuadPart == before.EndOfFile.QuadPart && after.NumberOfLinks == 1);
    return result;
}

std::string sha256(const std::vector<std::uint8_t>& bytes) {
    std::array<std::uint8_t, 32> hash{};
    require(bytes.size() <= maximum_bytes &&
            BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0,
                const_cast<PUCHAR>(bytes.data()), static_cast<ULONG>(bytes.size()),
                hash.data(), static_cast<ULONG>(hash.size())) == 0);
    constexpr std::string_view digits = "0123456789abcdef";
    std::string result;
    result.reserve(hash.size() * 2);
    for (const auto byte : hash) {
        result += digits[byte >> 4];
        result += digits[byte & 15];
    }
    return result;
}

CudaRuntime prepare_optional_cuda_runtime() {
#if MUSELENS_CUDA_MAJOR != 0
    static const CudaLibraries libraries;
    return libraries.ready() ? CudaRuntime::Ready : CudaRuntime::Unavailable;
#else
    return CudaRuntime::NotPackaged;
#endif
}

} // namespace muselens::windows_processing
