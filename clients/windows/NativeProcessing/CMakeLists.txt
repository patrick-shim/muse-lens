cmake_minimum_required(VERSION 3.25)
project(muselens_windows_processing LANGUAGES CXX)

if(NOT WIN32 OR NOT MSVC)
  message(FATAL_ERROR "Use the native MSVC Windows toolchain.")
endif()

set(JSON_ROOT "" CACHE PATH "Verified nlohmann/json sources")
set(JPEG_ROOT "" CACHE PATH "Verified static TurboJPEG installation")
set(PNG_ROOT "" CACHE PATH "Verified static libpng installation")
set(ZLIB_ROOT "" CACHE PATH "Verified static zlib installation")
set(MUSELENS_CUDA_MAJOR 0 CACHE STRING "Packaged CUDA major, or 0 for CPU")
if(NOT MUSELENS_CUDA_MAJOR MATCHES "^(0|12|13)$")
  message(FATAL_ERROR "Select CUDA 12, CUDA 13 or the CPU runtime.")
endif()
find_path(JSON_INCLUDE nlohmann/json.hpp PATHS "${JSON_ROOT}/include" NO_DEFAULT_PATH REQUIRED)
find_path(JPEG_INCLUDE turbojpeg.h PATHS "${JPEG_ROOT}/include" NO_DEFAULT_PATH REQUIRED)
find_library(JPEG_LIBRARY NAMES turbojpeg-static turbojpeg PATHS "${JPEG_ROOT}/lib" NO_DEFAULT_PATH REQUIRED)
find_path(PNG_INCLUDE png.h PATHS "${PNG_ROOT}/include" NO_DEFAULT_PATH REQUIRED)
find_library(PNG_LIBRARY NAMES libpng16_static png16_static png16 PATHS "${PNG_ROOT}/lib" NO_DEFAULT_PATH REQUIRED)
find_path(ZLIB_INCLUDE zlib.h PATHS "${ZLIB_ROOT}/include" NO_DEFAULT_PATH REQUIRED)
find_library(ZLIB_LIBRARY NAMES libzs libzstatic zlibstatic zlibstaticd PATHS "${ZLIB_ROOT}/lib" NO_DEFAULT_PATH REQUIRED)

enable_testing()
add_subdirectory(../../shared-processing "${CMAKE_CURRENT_BINARY_DIR}/shared-processing")
target_compile_definitions(muselens_person_processing PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
if(TARGET muselens_processing_checks)
  target_compile_definitions(muselens_processing_checks PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
endif()

add_executable(muselens-processor Processor.cpp ProcessingFiles.cpp WindowsImage.cpp)
target_compile_features(muselens-processor PRIVATE cxx_std_17)
target_compile_definitions(muselens-processor PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX _WIN32_WINNT=0x0A00
  MUSELENS_CUDA_MAJOR=${MUSELENS_CUDA_MAJOR})
target_compile_options(muselens-processor PRIVATE /W4 /WX /permissive- /utf-8)
target_include_directories(muselens-processor SYSTEM PRIVATE
  "${JSON_INCLUDE}" "${JPEG_INCLUDE}" "${PNG_INCLUDE}" "${ZLIB_INCLUDE}")
target_link_libraries(muselens-processor PRIVATE muselens_person_processing
  "${JPEG_LIBRARY}" "${PNG_LIBRARY}" "${ZLIB_LIBRARY}" windowscodecs ole32 advapi32 bcrypt shell32)
