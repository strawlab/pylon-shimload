/* Implementation of the pylon shim library. The interface and its rules are
 * described in libpylon-cabi.h.
 *
 * Compiled once by the maintainer (or locally by anyone with the pylon SDK)
 * into a shared library. Downstream users load it at runtime.
 */
#if !defined(_WIN32)
#include <errno.h>
#include <fcntl.h>
#endif

#include <stdlib.h>
#include <string.h>
#include <exception>
#include <memory>
#include <new>
#include <string>
#include <vector>

#include "pylon/PylonIncludes.h"
#include "pylon/BufferFactory.h"
#include "pylon/PylonVersionNumber.h"

/* The library is built so that only what is marked with this is exported. */
#if defined(_WIN32)
#define PYLON_SHIM_EXPORT __declspec(dllexport)
#else
#define PYLON_SHIM_EXPORT __attribute__((visibility("default")))
#endif
#include "libpylon-cabi.h"

/* -------------------------------------------------------------------------
 * Build information
 * ---------------------------------------------------------------------- */

/* The build system sets this to the source revision the shim is built from. */
#ifndef PYLON_CABI_SOURCE_ID
#define PYLON_CABI_SOURCE_ID "unknown"
#endif

#if defined(_WIN32)
#define PYLON_CABI_OS "windows"
#include <crtversion.h> /* _VC_CRT_*_VERSION */
#include <sdkddkver.h>  /* WDK_NTDDI_VERSION */
#elif defined(__APPLE__)
#define PYLON_CABI_OS "macos"
#include <Availability.h> /* __MAC_OS_X_VERSION_MAX_ALLOWED */
#elif defined(__linux__)
#define PYLON_CABI_OS "linux"
#else
#define PYLON_CABI_OS "unknown"
#endif

#if defined(__x86_64__) || defined(_M_X64)
#define PYLON_CABI_ARCH "x86_64"
#elif defined(__aarch64__) || defined(_M_ARM64)
#define PYLON_CABI_ARCH "aarch64"
#else
#define PYLON_CABI_ARCH "unknown"
#endif

namespace {

/* Assembles the build-info line while compiling, so that it is one constant
 * string in the library, which `strings` can find. Several of the values are
 * only available as numbers, which the preprocessor cannot format. */
struct BuildInfo {
    char text[384] = {};
    size_t len = 0;

    constexpr void str(const char *s)
    {
        while (*s) {
            text[len++] = *s++;
        }
    }

    constexpr void num(unsigned long v)
    {
        char digits[24] = {};
        int n = 0;
        do {
            digits[n++] = static_cast<char>('0' + v % 10);
            v /= 10;
        } while (v);
        while (n) {
            text[len++] = digits[--n];
        }
    }

    /* Eight hexadecimal digits. */
    constexpr void hex32(unsigned long v)
    {
        for (int shift = 28; shift >= 0; shift -= 4) {
            text[len++] = "0123456789ABCDEF"[(v >> shift) & 0xF];
        }
    }

    /* A version of the form 150500 (15.5) or 110000 (11.0), as Apple uses. */
    constexpr void apple_version(unsigned long v)
    {
        num(v / 10000);
        str(".");
        num(v / 100 % 100);
        if (v % 100) {
            str(".");
            num(v % 100);
        }
    }
};

constexpr BuildInfo make_build_info()
{
    BuildInfo b;
    b.str("libpylon-cabi build-info:");

    b.str(" abi=");
    b.num(PYLON_CABI_VERSION);

    /* The pylon version here is the one in the SDK headers this shim was
     * compiled with. The pylon runtime that is loaded when the shim runs
     * reports its own version through pylon_get_version(). */
    b.str(" pylon-sdk=" PYLON_VERSIONSTRING_MAJOR "." PYLON_VERSIONSTRING_MINOR "."
          PYLON_VERSIONSTRING_SUBMINOR "." PYLON_VERSIONSTRING_BUILD);

    b.str(" target=" PYLON_CABI_OS "-" PYLON_CABI_ARCH);

    /* clang also defines the macros of the compiler it is compatible with
     * (_MSC_VER or __GNUC__), so it is checked first. */
    b.str(" compiler=");
#if defined(__clang__)
#if defined(__apple_build_version__)
    b.str("apple-clang-");
#else
    b.str("clang-");
#endif
    b.num(__clang_major__);
    b.str(".");
    b.num(__clang_minor__);
    b.str(".");
    b.num(__clang_patchlevel__);
#elif defined(_MSC_FULL_VER)
    b.str("msvc-");
    b.num(_MSC_FULL_VER);
#elif defined(__GNUC__)
    b.str("gcc-");
    b.num(__GNUC__);
    b.str(".");
    b.num(__GNUC_MINOR__);
    b.str(".");
    b.num(__GNUC_PATCHLEVEL__);
#else
    b.str("unknown");
#endif

    /* The system headers and libraries the shim was built against. */
#if defined(_WIN32)
    /* The headers of the Windows SDK do not give its version number, only
     * the Windows release it is for (NTDDI, e.g. 0A00000C). The build system
     * can give the version number in PYLON_CABI_WINDOWS_SDK. */
#if defined(PYLON_CABI_WINDOWS_SDK)
    b.str(" os-sdk=windows-" PYLON_CABI_WINDOWS_SDK);
#else
    b.str(" os-sdk=windows-ntddi-");
    b.hex32(WDK_NTDDI_VERSION);
#endif
    b.str(" crt=msvc-");
    b.num(_VC_CRT_MAJOR_VERSION);
    b.str(".");
    b.num(_VC_CRT_MINOR_VERSION);
    b.str(".");
    b.num(_VC_CRT_BUILD_VERSION);
#elif defined(__APPLE__)
    b.str(" os-sdk=macos-");
    b.apple_version(__MAC_OS_X_VERSION_MAX_ALLOWED);
    /* The oldest macOS the shim is built to run on. */
    b.str(" os-min=macos-");
    b.apple_version(__MAC_OS_X_VERSION_MIN_REQUIRED);
#elif defined(__GLIBC__)
    b.str(" os-sdk=glibc-");
    b.num(__GLIBC__);
    b.str(".");
    b.num(__GLIBC_MINOR__);
#endif

    b.str(" source=" PYLON_CABI_SOURCE_ID);
    return b;
}

constexpr BuildInfo k_pylon_cabi_build_info = make_build_info();

/* Initialize every byte once, including any padding the transport leaves
 * untouched. Buffers can be reused, so padding need not stay zero. */
class ImageBufferFactory final : public Pylon::IBufferFactory {
public:
    void AllocateBuffer(size_t size, void **buffer, intptr_t &) override
    {
        *buffer = new uint8_t[size]();
    }

    void FreeBuffer(void *buffer, intptr_t) noexcept override
    {
        delete[] static_cast<uint8_t *>(buffer);
    }

    void DestroyBufferFactory() noexcept override { delete this; }
};

constexpr bool image_fits(size_t image, size_t payload, size_t capacity)
{
    return image <= payload && payload <= capacity;
}

static_assert(image_fits(8, 10, 12), "chunk data and spare capacity are allowed");
static_assert(image_fits(8, 8, 8), "the image may fill the buffer");
static_assert(!image_fits(8, 7, 8), "the payload must contain the image");
static_assert(!image_fits(8, 10, 9), "the buffer must contain the payload");

} // namespace

/* -------------------------------------------------------------------------
 * The objects that are given out
 * ---------------------------------------------------------------------- */

struct pylon_camera : Pylon::CInstantCamera {
    explicit pylon_camera(Pylon::IPylonDevice *device) : Pylon::CInstantCamera(device)
    {
        /* A grab result can outlive this camera. Let pylon destroy the factory
         * when the last buffer is freed. */
        auto factory = std::make_unique<ImageBufferFactory>();
        SetBufferFactory(factory.get(), Pylon::Cleanup_Delete);
        factory.release();
    }

    /* This is protected in pylon, and meant for classes that extend it. */
    using Pylon::CInstantCamera::GetLock;
};

struct pylon_device_info {
    Pylon::CDeviceInfo info;
};

struct pylon_grab_result {
    Pylon::CGrabResultPtr ptr;
};

struct pylon_wait_object {
    Pylon::WaitObject object;
};

/* -------------------------------------------------------------------------
 * Errors
 * ---------------------------------------------------------------------- */

namespace {

/* An error that is found by the shim and not by pylon. */
struct ShimError {
    int32_t status;
    std::string message;
};

int32_t fail(char **error, int32_t status, const char *message) noexcept
{
    *error = strdup(message);
    return status;
}

/* Runs `body`, and turns an exception into a status and a message. Every
 * function in the table that can fail does its work in here. */
template <typename Body>
int32_t guarded(char **error, Body &&body) noexcept
{
    try {
        body();
        return PYLON_SHIM_OK;
    } catch (const ShimError &e) {
        return fail(error, e.status, e.message.c_str());
    } catch (const GenICam::BadAllocException &e) {
        return fail(error, PYLON_SHIM_OUT_OF_MEMORY, e.what());
    } catch (const GenICam::InvalidArgumentException &e) {
        return fail(error, PYLON_SHIM_INVALID_ARGUMENT, e.what());
    } catch (const GenICam::OutOfRangeException &e) {
        return fail(error, PYLON_SHIM_OUT_OF_RANGE, e.what());
    } catch (const GenICam::AccessException &e) {
        return fail(error, PYLON_SHIM_ACCESS_DENIED, e.what());
    } catch (const GenICam::TimeoutException &e) {
        return fail(error, PYLON_SHIM_TIMEOUT, e.what());
    } catch (const GenICam::GenericException &e) {
        return fail(error, PYLON_SHIM_ERROR, e.what());
    } catch (const std::bad_alloc &e) {
        return fail(error, PYLON_SHIM_OUT_OF_MEMORY, e.what());
    } catch (const std::exception &e) {
        return fail(error, PYLON_SHIM_ERROR, e.what());
    } catch (...) {
        return fail(error, PYLON_SHIM_ERROR, "unknown C++ exception");
    }
}

/* The same for the functions that cannot report an error. */
template <typename Body>
void unreported(Body &&body) noexcept
{
    try {
        body();
    } catch (...) {
    }
}

/* -------------------------------------------------------------------------
 * Access to the objects
 * ---------------------------------------------------------------------- */

/* Calls body(camera) without the camera's lock.
 *
 * pylon's methods are not const-correct, for example GetNodeMap(). The `const`
 * in the interface of the shim only tells the caller what a function does. */
template <typename Body>
int32_t with_unlocked_camera(const pylon_camera *camera, char **error, Body &&body) noexcept
{
    return guarded(error, [&] { body(*const_cast<pylon_camera *>(camera)); });
}

/* Calls body(camera) while holding the camera's lock.
 *
 * pylon takes this lock, which is recursive, in the methods of the camera, but
 * not for access to its nodes. Its documentation of IsCameraDeviceRemoved()
 * says to protect the node maps with this lock against the end of the device. */
template <typename Body>
int32_t with_camera(const pylon_camera *camera, char **error, Body &&body) noexcept
{
    return with_unlocked_camera(camera, error, [&](pylon_camera &c) {
        Pylon::AutoLock lock(c.GetLock());
        body(c);
    });
}

/* Calls body(data) with the data of a grab result. */
template <typename Body>
int32_t with_result(const pylon_grab_result *result, char **error, Body &&body) noexcept
{
    return guarded(error, [&] {
        if (!result->ptr.IsValid()) {
            throw ShimError{PYLON_SHIM_ERROR, "the grab result is empty"};
        }
        body(*result->ptr.operator->());
    });
}

GenApi::INodeMap &node_map_of(pylon_camera &camera, int32_t which)
{
    switch (which) {
    case PYLON_NODE_MAP_DEVICE: return camera.GetNodeMap();
    case PYLON_NODE_MAP_TRANSPORT_LAYER: return camera.GetTLNodeMap();
    case PYLON_NODE_MAP_STREAM_GRABBER: return camera.GetStreamGrabberNodeMap();
    case PYLON_NODE_MAP_EVENT_GRABBER: return camera.GetEventGrabberNodeMap();
    case PYLON_NODE_MAP_INSTANT_CAMERA: return camera.GetInstantCameraNodeMap();
    default: throw ShimError{PYLON_SHIM_INVALID_ARGUMENT, "unknown node map"};
    }
}

/* Calls body(node_map). */
template <typename Body>
int32_t with_node_map(const pylon_node_map *map, char **error, Body &&body) noexcept
{
    if (map->grab_result) {
        return with_result(map->grab_result, error, [&](Pylon::CGrabResultData &data) {
            body(data.GetChunkDataNodeMap());
        });
    }
    return with_camera(map->camera, error, [&](pylon_camera &camera) {
        body(node_map_of(camera, map->which));
    });
}

/* Calls body(node) with a node, which must have the type for `Parameter`. */
template <typename Parameter, typename Body>
int32_t with_node(const pylon_node_map *map, const char *name, size_t name_len, char **error,
                  Body &&body) noexcept
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Parameter node(nodes, Pylon::String_t(name, name_len));
        if (!node.IsValid()) {
            throw ShimError{PYLON_SHIM_NOT_FOUND, "there is no node \"" +
                                                      std::string(name, name_len) +
                                                      "\" of the requested type"};
        }
        body(node);
    });
}

template <typename Parameter>
int32_t node_access(GenApi::INodeMap &nodes, const Pylon::String_t &name)
{
    Parameter node(nodes, name);
    if (!node.IsValid()) {
        return 0;
    }
    return (node.IsReadable() ? PYLON_NODE_READABLE : 0) |
           (node.IsWritable() ? PYLON_NODE_WRITABLE : 0);
}

/* -------------------------------------------------------------------------
 * Values that are given out
 * ---------------------------------------------------------------------- */

char *copy_string(const char *s)
{
    char *copy = strdup(s);
    if (!copy) {
        throw std::bad_alloc();
    }
    return copy;
}

/* An array for the caller to free. Not null, also if `len` is 0. */
template <typename T>
T *new_array(size_t len)
{
    void *array = calloc(len ? len : 1, sizeof(T));
    if (!array) {
        throw std::bad_alloc();
    }
    return static_cast<T *>(array);
}

Pylon::EGrabStrategy grab_strategy_of(int32_t strategy)
{
    switch (strategy) {
    case PYLON_GRAB_ONE_BY_ONE: return Pylon::GrabStrategy_OneByOne;
    case PYLON_GRAB_LATEST_IMAGE_ONLY: return Pylon::GrabStrategy_LatestImageOnly;
    case PYLON_GRAB_LATEST_IMAGES: return Pylon::GrabStrategy_LatestImages;
    case PYLON_GRAB_UPCOMING_IMAGE: return Pylon::GrabStrategy_UpcomingImage;
    default: throw ShimError{PYLON_SHIM_INVALID_ARGUMENT, "unknown grab strategy"};
    }
}

Pylon::SFNCVersion sfnc_version_from(int32_t version)
{
    switch (version) {
    case PYLON_SFNC_VERSION_PRE2_0: return Pylon::SFNCVersion_pre2_0;
    case PYLON_SFNC_VERSION_2_0: return Pylon::SFNCVersion_2_0;
    default: throw ShimError{PYLON_SHIM_INVALID_ARGUMENT, "unknown SFNC version"};
    }
}

} // namespace

/* -------------------------------------------------------------------------
 * The functions of the table. They are described in the header.
 * ---------------------------------------------------------------------- */

extern "C" {

/* --- memory --- */

static void free_string(char *s)
{
    free(s);
}

static void free_strings(char **strings, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        free(strings[i]);
    }
    free(strings);
}

static void free_device_list(pylon_device_info **list)
{
    free(list);
}

static void give_strings(const Pylon::StringList_t &strings, char ***out, size_t *out_len)
{
    size_t len = strings.size();
    char **array = new_array<char *>(len);
    for (size_t i = 0; i < len; i++) {
        array[i] = strdup(strings[i].c_str());
        if (!array[i]) {
            free_strings(array, len);
            throw std::bad_alloc();
        }
    }
    *out = array;
    *out_len = len;
}

/* --- the pylon runtime --- */

static int32_t runtime_initialize(char **error)
{
    return guarded(error, [&] { Pylon::PylonInitialize(); });
}

static void runtime_terminate(void)
{
    unreported([&] { Pylon::PylonTerminate(); });
}

static int32_t get_version(uint32_t *out_major, uint32_t *out_minor, uint32_t *out_subminor,
                           uint32_t *out_build, char **error)
{
    return guarded(error, [&] {
        Pylon::GetPylonVersion(out_major, out_minor, out_subminor, out_build);
    });
}

/* --- finding cameras --- */

static int32_t create_first_device(pylon_camera **out, char **error)
{
    return guarded(error, [&] {
        *out = new pylon_camera(Pylon::CTlFactory::GetInstance().CreateFirstDevice());
    });
}

static int32_t create_device(const pylon_device_info *info, pylon_camera **out, char **error)
{
    return guarded(error, [&] {
        *out = new pylon_camera(Pylon::CTlFactory::GetInstance().CreateDevice(info->info));
    });
}

static int32_t create_device_by_ip(const char *ip, size_t ip_len, pylon_camera **out,
                                   char **error)
{
    return guarded(error, [&] {
        /* Without the device class, pylon would look for the address among the
         * cameras that answer a broadcast. */
        Pylon::CDeviceInfo info;
        info.SetDeviceClass(Pylon::BaslerGigEDeviceClass)
            .SetIpAddress(Pylon::String_t(ip, ip_len));
        *out = new pylon_camera(Pylon::CTlFactory::GetInstance().CreateDevice(info));
    });
}

static int32_t enumerate_devices(pylon_device_info ***out_list, size_t *out_len, char **error)
{
    return guarded(error, [&] {
        Pylon::DeviceInfoList_t found;
        Pylon::CTlFactory::GetInstance().EnumerateDevices(found);
        std::vector<std::unique_ptr<pylon_device_info>> infos;
        for (size_t i = 0; i < found.size(); i++) {
            infos.emplace_back(new pylon_device_info{found[i]});
        }
        /* Nothing can fail after this. */
        pylon_device_info **list = new_array<pylon_device_info *>(infos.size());
        for (size_t i = 0; i < infos.size(); i++) {
            list[i] = infos[i].release();
        }
        *out_list = list;
        *out_len = infos.size();
    });
}

/* --- device info --- */

static void device_info_destroy(pylon_device_info *info)
{
    unreported([&] { delete info; });
}

static int32_t device_info_get_property_names(const pylon_device_info *info, char ***out,
                                              size_t *out_len, char **error)
{
    return guarded(error, [&] {
        Pylon::StringList_t names;
        info->info.GetPropertyNames(names);
        give_strings(names, out, out_len);
    });
}

static int32_t device_info_get_property_value(const pylon_device_info *info, const char *name,
                                              size_t name_len, char **out, char **error)
{
    return guarded(error, [&] {
        Pylon::String_t value;
        if (!info->info.GetPropertyValue(Pylon::String_t(name, name_len), value)) {
            throw ShimError{PYLON_SHIM_NOT_FOUND,
                            "there is no property \"" + std::string(name, name_len) + "\""};
        }
        *out = copy_string(value.c_str());
    });
}

/* --- camera --- */

static void camera_destroy(pylon_camera *camera)
{
    unreported([&] { delete camera; });
}

static int32_t camera_get_device_info(const pylon_camera *camera, pylon_device_info **out,
                                      char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) {
        *out = new pylon_device_info{c.GetDeviceInfo()};
    });
}

static int32_t camera_open(pylon_camera *camera, char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) { c.Open(); });
}

static int32_t camera_close(pylon_camera *camera, char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) { c.Close(); });
}

static int32_t camera_is_open(const pylon_camera *camera, int32_t *out, char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) { *out = c.IsOpen(); });
}

static int32_t camera_is_camera_device_removed(const pylon_camera *camera, int32_t *out,
                                               char **error)
{
    return with_camera(camera, error,
                       [&](pylon_camera &c) { *out = c.IsCameraDeviceRemoved(); });
}

static int32_t camera_start_grabbing(pylon_camera *camera, int64_t max_images, int32_t strategy,
                                     char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) {
        Pylon::EGrabStrategy s = grab_strategy_of(strategy);
        if (max_images < 0) {
            c.StartGrabbing(s);
        } else {
            c.StartGrabbing(static_cast<size_t>(max_images), s);
        }
    });
}

static int32_t camera_stop_grabbing(pylon_camera *camera, char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) { c.StopGrabbing(); });
}

static int32_t camera_is_grabbing(const pylon_camera *camera)
{
    int32_t grabbing = 0;
    unreported([&] { grabbing = camera->IsGrabbing(); });
    return grabbing;
}

static int32_t camera_retrieve_result(pylon_camera *camera, pylon_grab_result *result,
                                      uint32_t timeout_ms, int32_t fail_on_timeout, int32_t *out,
                                      char **error)
{
    /* RetrieveResult() takes the camera's lock itself, but not while it waits. */
    return with_unlocked_camera(camera, error, [&](pylon_camera &c) {
        *out = c.RetrieveResult(timeout_ms, result->ptr,
                                fail_on_timeout ? Pylon::TimeoutHandling_ThrowException
                                                : Pylon::TimeoutHandling_Return);
    });
}

static int32_t camera_get_wait_object(const pylon_camera *camera, int32_t which,
                                      pylon_wait_object **out, char **error)
{
    return with_camera(camera, error, [&](pylon_camera &c) {
        /* A copy of a wait object has its own handle or file descriptor. */
        switch (which) {
        case PYLON_WAIT_GRAB_RESULT:
            *out = new pylon_wait_object{c.GetGrabResultWaitObject()};
            break;
        case PYLON_WAIT_GRAB_STOP:
            *out = new pylon_wait_object{c.GetGrabStopWaitObject()};
            break;
        default: throw ShimError{PYLON_SHIM_INVALID_ARGUMENT, "unknown wait object"};
        }
    });
}

/* --- wait object --- */

static void wait_object_destroy(pylon_wait_object *object)
{
    unreported([&] { delete object; });
}

static int32_t wait_object_wait(const pylon_wait_object *object, uint32_t timeout_ms, int32_t *out,
                                char **error)
{
    return guarded(error, [&] { *out = object->object.Wait(timeout_ms); });
}

#if defined(_WIN32)
static constexpr decltype(pylon_shim_api::wait_object_dup_fd) wait_object_dup_fd = nullptr;
#else
static int32_t wait_object_dup_fd(const pylon_wait_object *object, int32_t *out, char **error)
{
    return guarded(error, [&] {
        int fd = fcntl(object->object.GetFd(), F_DUPFD_CLOEXEC, 0);
        if (fd < 0) {
            throw ShimError{PYLON_SHIM_ERROR,
                            std::string("cannot duplicate the file descriptor: ") +
                                strerror(errno)};
        }
        *out = fd;
    });
}
#endif

/* --- grab result --- */

static int32_t grab_result_new(pylon_grab_result **out, char **error)
{
    return guarded(error, [&] { *out = new pylon_grab_result{}; });
}

static void grab_result_destroy(pylon_grab_result *result)
{
    unreported([&] { delete result; });
}

/* Defines a function that returns one number. */
#define GRAB_RESULT_GETTER(name, type, expression)                                                \
    static int32_t name(const pylon_grab_result *result, type *out, char **error)                 \
    {                                                                                             \
        return with_result(result, error, [&](Pylon::CGrabResultData &data) {                     \
            *out = static_cast<type>(expression);                                                 \
        });                                                                                       \
    }

GRAB_RESULT_GETTER(grab_result_grab_succeeded, int32_t, data.GrabSucceeded())
GRAB_RESULT_GETTER(grab_result_error_code, uint32_t, data.GetErrorCode())
GRAB_RESULT_GETTER(grab_result_width, uint32_t, data.GetWidth())
GRAB_RESULT_GETTER(grab_result_height, uint32_t, data.GetHeight())
GRAB_RESULT_GETTER(grab_result_offset_x, uint32_t, data.GetOffsetX())
GRAB_RESULT_GETTER(grab_result_offset_y, uint32_t, data.GetOffsetY())
GRAB_RESULT_GETTER(grab_result_padding_x, uint32_t, data.GetPaddingX())
GRAB_RESULT_GETTER(grab_result_padding_y, uint32_t, data.GetPaddingY())
GRAB_RESULT_GETTER(grab_result_image_size, size_t, data.GetImageSize())
GRAB_RESULT_GETTER(grab_result_payload_size, size_t, data.GetPayloadSize())
GRAB_RESULT_GETTER(grab_result_buffer_size, size_t, data.GetBufferSize())
GRAB_RESULT_GETTER(grab_result_pixel_type, uint32_t, data.GetPixelType())
GRAB_RESULT_GETTER(grab_result_block_id, uint64_t, data.GetBlockID())
GRAB_RESULT_GETTER(grab_result_time_stamp, uint64_t, data.GetTimeStamp())
GRAB_RESULT_GETTER(grab_result_number_of_skipped_images, int64_t, data.GetNumberOfSkippedImages())

static int32_t grab_result_error_description(const pylon_grab_result *result, char **out,
                                             char **error)
{
    return with_result(result, error, [&](Pylon::CGrabResultData &data) {
        *out = copy_string(data.GetErrorDescription().c_str());
    });
}

static int32_t grab_result_stride(const pylon_grab_result *result, size_t *out, char **error)
{
    return with_result(result, error, [&](Pylon::CGrabResultData &data) {
        size_t stride = 0;
        if (!data.GetStride(stride)) {
            throw ShimError{PYLON_SHIM_ERROR, "the rows of this image are not a whole number of "
                                              "bytes apart"};
        }
        *out = stride;
    });
}

static int32_t grab_result_buffer(const pylon_grab_result *result, const uint8_t **out,
                                  size_t *out_len, char **error)
{
    return with_result(result, error, [&](Pylon::CGrabResultData &data) {
        /* See EGrabStatus in pylon/Result.h. A failed grab has no valid data,
         * even if its computed image size fits in the buffer. */
        if (!data.GrabSucceeded()) {
            throw ShimError{PYLON_SHIM_ERROR, "cannot read the image of a failed grab"};
        }
        const size_t size = data.GetImageSize();
        if (!image_fits(size, data.GetPayloadSize(), data.GetBufferSize())) {
            throw ShimError{PYLON_SHIM_ERROR, "inconsistent image, payload or buffer size"};
        }
        const auto *buffer = static_cast<const uint8_t *>(data.GetBuffer());
        if (size && !buffer) {
            throw ShimError{PYLON_SHIM_ERROR, "missing image buffer"};
        }
        *out = buffer;
        *out_len = size;
    });
}

/* --- pixel types --- */

static int32_t get_name_by_pixel_type(uint32_t pixel_type, int32_t sfnc_version, char **out,
                                      char **error)
{
    return guarded(error, [&] {
        *out = copy_string(Pylon::CPixelTypeMapper::GetNameByPixelType(
            static_cast<Pylon::EPixelType>(pixel_type), sfnc_version_from(sfnc_version)));
    });
}

/* --- node maps --- */

static int32_t node_map_load(const pylon_node_map *map, const char *filename, size_t filename_len,
                             int32_t validate, char **error)
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Pylon::CFeaturePersistence::Load(Pylon::String_t(filename, filename_len), &nodes,
                                         validate != 0);
    });
}

static int32_t node_map_save(const pylon_node_map *map, const char *filename, size_t filename_len,
                             char **error)
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Pylon::CFeaturePersistence::Save(Pylon::String_t(filename, filename_len), &nodes);
    });
}

static int32_t node_map_load_from_string(const pylon_node_map *map, const char *features,
                                         size_t features_len, int32_t validate, char **error)
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Pylon::CFeaturePersistence::LoadFromString(Pylon::String_t(features, features_len), &nodes,
                                                   validate != 0);
    });
}

static int32_t node_map_save_to_string(const pylon_node_map *map, char **out, char **error)
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Pylon::String_t features;
        Pylon::CFeaturePersistence::SaveToString(features, &nodes);
        *out = copy_string(features.c_str());
    });
}

/* --- nodes --- */

static int32_t node_get_access(const pylon_node_map *map, const char *name, size_t name_len,
                               int32_t type, int32_t *out, char **error)
{
    return with_node_map(map, error, [&](GenApi::INodeMap &nodes) {
        Pylon::String_t n(name, name_len);
        switch (type) {
        case PYLON_NODE_BOOLEAN: *out = node_access<Pylon::CBooleanParameter>(nodes, n); break;
        case PYLON_NODE_INTEGER: *out = node_access<Pylon::CIntegerParameter>(nodes, n); break;
        case PYLON_NODE_FLOAT: *out = node_access<Pylon::CFloatParameter>(nodes, n); break;
        case PYLON_NODE_ENUM: *out = node_access<Pylon::CEnumParameter>(nodes, n); break;
        case PYLON_NODE_COMMAND: *out = node_access<Pylon::CCommandParameter>(nodes, n); break;
        case PYLON_NODE_STRING: *out = node_access<Pylon::CStringParameter>(nodes, n); break;
        default: throw ShimError{PYLON_SHIM_INVALID_ARGUMENT, "unknown type of node"};
        }
    });
}

/* Defines a function that reads a number from a node. */
#define NODE_GETTER(name, parameter, type, method)                                                \
    static int32_t name(const pylon_node_map *map, const char *node_name, size_t name_len,        \
                        type *out, char **error)                                                  \
    {                                                                                             \
        return with_node<Pylon::parameter>(map, node_name, name_len, error,                       \
                                           [&](Pylon::parameter &node) { *out = node.method(); }); \
    }

/* Defines a function that reads a string from a node. */
#define NODE_STRING_GETTER(name, parameter, method)                                               \
    static int32_t name(const pylon_node_map *map, const char *node_name, size_t name_len,        \
                        char **out, char **error)                                                 \
    {                                                                                             \
        return with_node<Pylon::parameter>(                                                       \
            map, node_name, name_len, error,                                                      \
            [&](Pylon::parameter &node) { *out = copy_string(node.method().c_str()); });          \
    }

/* Defines a function that writes a number to a node. `value` is its argument. */
#define NODE_SETTER(name, parameter, type, call)                                                  \
    static int32_t name(const pylon_node_map *map, const char *node_name, size_t name_len,        \
                        type value, char **error)                                                 \
    {                                                                                             \
        return with_node<Pylon::parameter>(map, node_name, name_len, error,                       \
                                           [&](Pylon::parameter &node) { node.call; });           \
    }

/* Defines a function that writes a string to a node. */
#define NODE_STRING_SETTER(name, parameter)                                                       \
    static int32_t name(const pylon_node_map *map, const char *node_name, size_t name_len,        \
                        const char *value, size_t value_len, char **error)                        \
    {                                                                                             \
        return with_node<Pylon::parameter>(                                                       \
            map, node_name, name_len, error,                                                      \
            [&](Pylon::parameter &node) { node.SetValue(Pylon::String_t(value, value_len)); });   \
    }

NODE_GETTER(boolean_node_get_value, CBooleanParameter, int32_t, GetValue)
NODE_SETTER(boolean_node_set_value, CBooleanParameter, int32_t, SetValue(value != 0))

NODE_GETTER(integer_node_get_value, CIntegerParameter, int64_t, GetValue)
NODE_GETTER(integer_node_get_min, CIntegerParameter, int64_t, GetMin)
NODE_GETTER(integer_node_get_max, CIntegerParameter, int64_t, GetMax)
NODE_STRING_GETTER(integer_node_get_unit, CIntegerParameter, GetUnit)
NODE_SETTER(integer_node_set_value, CIntegerParameter, int64_t, SetValue(value))

NODE_GETTER(float_node_get_value, CFloatParameter, double, GetValue)
NODE_GETTER(float_node_get_min, CFloatParameter, double, GetMin)
NODE_GETTER(float_node_get_max, CFloatParameter, double, GetMax)
NODE_STRING_GETTER(float_node_get_unit, CFloatParameter, GetUnit)
NODE_SETTER(float_node_set_value, CFloatParameter, double, SetValue(value))

NODE_STRING_GETTER(enum_node_get_value, CEnumParameter, GetValue)
NODE_STRING_SETTER(enum_node_set_value, CEnumParameter)

NODE_STRING_GETTER(string_node_get_value, CStringParameter, GetValue)
NODE_STRING_SETTER(string_node_set_value, CStringParameter)

NODE_SETTER(command_node_execute, CCommandParameter, int32_t, Execute(value != 0))

static int32_t enum_node_get_settable_values(const pylon_node_map *map, const char *name,
                                             size_t name_len, char ***out, size_t *out_len,
                                             char **error)
{
    return with_node<Pylon::CEnumParameter>(map, name, name_len, error,
                                            [&](Pylon::CEnumParameter &node) {
                                                Pylon::StringList_t values;
                                                node.GetSettableValues(values);
                                                give_strings(values, out, out_len);
                                            });
}

/* -------------------------------------------------------------------------
 * Exported functions
 * ---------------------------------------------------------------------- */

#define PYLON_SHIM_ENTRY(result, name, parameters) name,

static const pylon_shim_api k_api = {
    PYLON_CABI_VERSION,
    sizeof(pylon_shim_api),
    PYLON_SHIM_FUNCTIONS(PYLON_SHIM_ENTRY)
};

const pylon_shim_api *pylon_shim_get_api(void)
{
    return &k_api;
}

const char *pylon_cabi_build_info(void)
{
    return k_pylon_cabi_build_info.text;
}

} /* extern "C" */
