/* C interface of the pylon shim library.
 *
 * The library exports two functions, pylon_shim_get_api() and
 * pylon_cabi_build_info(). All others are in the table that the first returns.
 *
 * Results
 *
 *   A function that returns int32_t returns PYLON_SHIM_OK or one of the other
 *   PYLON_SHIM_* codes. The exceptions are the functions whose comment says
 *   that they cannot fail. No C++ exception leaves the shim.
 *
 *   `error` must point to a null pointer. If the function fails, it receives a
 *   message to be freed with free_string(). It stays null if there was no
 *   memory for a message, so check the result and not the message.
 *
 *   The other `out` pointers are written only on success. The shim keeps no
 *   pointer that is passed to it after the function returns.
 *
 * Who owns what
 *
 *   Only objects that depend on nothing else are given out. The caller owns
 *   them, and nothing but the function in this table makes them invalid:
 *
 *     given out                  destroyed with          valid without
 *     pylon_camera *             camera_destroy          -
 *     pylon_device_info *        device_info_destroy     the camera it is from
 *     pylon_grab_result *        grab_result_destroy     the camera it is from
 *     pylon_wait_object *        wait_object_destroy     the camera it is from
 *     char *                     free_string             everything
 *     char ** with a length      free_strings            everything
 *     pylon_device_info **       free_device_list (the list, not its elements)
 *     file descriptor            close()                 the wait object
 *
 *   There is one exception: the data from grab_result_buffer() belongs to the
 *   grab result. It is valid until that is destroyed or passed to
 *   camera_retrieve_result().
 *
 *   All of them have to be destroyed before runtime_terminate().
 *
 *   Node maps and nodes are not given out. A node is named in each call, by the
 *   object that has the node map (see pylon_node_map) and the name of the node,
 *   and is looked up in that call.
 *
 * Strings
 *
 *   A string that is passed in is a pointer and a length, in bytes. It need not
 *   end in NUL. A string that is given out ends in NUL.
 *
 * Threads
 *
 *   The functions for a camera can be called by several threads at the same
 *   time, also those for its nodes. The shim holds the camera's own lock
 *   (CInstantCamera::GetLock()) during each of them. There are two exceptions:
 *   - camera_retrieve_result() does not hold the lock while it waits. Only one
 *     thread at a time may call it for the same camera.
 *   - camera_destroy() needs that no other thread uses the camera.
 *
 *   The other objects may be used by any thread, but by only one at a time.
 */
#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Before changing this, read docs/breaking-changes.md: it has the policy for
 * ABI versions and lists the changes that are waiting for the next one. */
#define PYLON_CABI_VERSION 2

/* --- Results -------------------------------------------------------------- */

#define PYLON_SHIM_OK 0
/* None of the others. More codes can be added, so treat an unknown one like
 * this one. */
#define PYLON_SHIM_ERROR 1
#define PYLON_SHIM_OUT_OF_MEMORY 2
#define PYLON_SHIM_INVALID_ARGUMENT 3
/* The value is not in the range of the node. */
#define PYLON_SHIM_OUT_OF_RANGE 4
/* The node is not readable or not writable at the moment. */
#define PYLON_SHIM_ACCESS_DENIED 5
#define PYLON_SHIM_TIMEOUT 6
/* There is no node or property of this name, or the node has another type. */
#define PYLON_SHIM_NOT_FOUND 7

/* --- Objects -------------------------------------------------------------- */

typedef struct pylon_camera pylon_camera;
typedef struct pylon_device_info pylon_device_info;
typedef struct pylon_grab_result pylon_grab_result;
typedef struct pylon_wait_object pylon_wait_object;

/* Names a node map. One of the two pointers is null. */
typedef struct pylon_node_map {
    /* The node map belongs to this camera. */
    const pylon_camera *camera;
    /* The node map is the one for the chunk data of this grab result. */
    const pylon_grab_result *grab_result;
    /* Which node map of the camera: PYLON_NODE_MAP_*. */
    int32_t which;
} pylon_node_map;

#define PYLON_NODE_MAP_DEVICE 0
#define PYLON_NODE_MAP_TRANSPORT_LAYER 1
#define PYLON_NODE_MAP_STREAM_GRABBER 2
#define PYLON_NODE_MAP_EVENT_GRABBER 3
#define PYLON_NODE_MAP_INSTANT_CAMERA 4

/* Types of nodes. */
#define PYLON_NODE_BOOLEAN 0
#define PYLON_NODE_INTEGER 1
#define PYLON_NODE_FLOAT 2
#define PYLON_NODE_ENUM 3
#define PYLON_NODE_COMMAND 4
#define PYLON_NODE_STRING 5

/* Bits of the result of node_get_access(). */
#define PYLON_NODE_READABLE 1
#define PYLON_NODE_WRITABLE 2

/* --- Options -------------------------------------------------------------- */

#define PYLON_GRAB_ONE_BY_ONE 0
#define PYLON_GRAB_LATEST_IMAGE_ONLY 1
#define PYLON_GRAB_LATEST_IMAGES 2
#define PYLON_GRAB_UPCOMING_IMAGE 3

/* Which version of the GenICam SFNC the name of a pixel type is from. */
#define PYLON_SFNC_VERSION_PRE2_0 0
#define PYLON_SFNC_VERSION_2_0 1

#define PYLON_WAIT_GRAB_RESULT 0 /* signaled while a grab result is available */
#define PYLON_WAIT_GRAB_STOP 1   /* signaled while the camera is not grabbing */

/* --- Functions ------------------------------------------------------------ */

/* All functions of the table, in order, as X(result, name, (parameters)).
 *
 * This is the only list of them. The struct below and the table in
 * libpylon-cabi.cc are made from it, and a test of the crate compares it with
 * the declarations in src/shim_api.rs.
 *
 * Within an ABI version, functions may be added at the end. Nothing else may be
 * changed. A function that a platform does not have is a null pointer. */
#define PYLON_SHIM_FUNCTIONS(X)                                                \
    /* --- memory; these cannot fail --- */                                    \
    X(void, free_string, (char *s))                                            \
    X(void, free_strings, (char **strings, size_t len))                        \
    X(void, free_device_list, (pylon_device_info **list))                      \
                                                                               \
    /* --- the pylon runtime --- */                                            \
    /* Call this before anything that follows, except get_version() and        \
     * get_name_by_pixel_type(). */                                            \
    X(int32_t, runtime_initialize, (char **error))                             \
    /* Call this once for every successful runtime_initialize(). Cannot fail.  \
     * It is not named terminate(), as C and C++ have a function of that name  \
     * which does not return, and on Windows the two become one. */            \
    X(void, runtime_terminate, (void))                                         \
    X(int32_t, get_version, (uint32_t *out_major, uint32_t *out_minor,         \
        uint32_t *out_subminor, uint32_t *out_build, char **error))            \
                                                                               \
    /* --- finding cameras --- */                                              \
    X(int32_t, create_first_device, (pylon_camera **out, char **error))        \
    X(int32_t, create_device, (const pylon_device_info *info,                  \
        pylon_camera **out, char **error))                                     \
    /* Creates a camera object for the GigE camera with this address, for      \
     * example "192.168.1.2". The camera is asked directly and not by a        \
     * broadcast, so it can be in another network, if there is a route to it.  \
     */                                                                        \
    X(int32_t, create_device_by_ip, (const char *ip, size_t ip_len,            \
        pylon_camera **out, char **error))                                     \
    X(int32_t, enumerate_devices, (pylon_device_info ***out_list,              \
        size_t *out_len, char **error))                                        \
                                                                               \
    /* --- device info --- */                                                  \
    X(void, device_info_destroy, (pylon_device_info *info))                    \
    X(int32_t, device_info_get_property_names, (const pylon_device_info *info, \
        char ***out, size_t *out_len, char **error))                           \
    X(int32_t, device_info_get_property_value, (const pylon_device_info *info, \
        const char *name, size_t name_len, char **out, char **error))          \
                                                                               \
    /* --- camera --- */                                                       \
    X(void, camera_destroy, (pylon_camera *camera))                            \
    X(int32_t, camera_get_device_info, (const pylon_camera *camera,            \
        pylon_device_info **out, char **error))                                \
    X(int32_t, camera_open, (pylon_camera *camera, char **error))              \
    X(int32_t, camera_close, (pylon_camera *camera, char **error))             \
    X(int32_t, camera_is_open, (const pylon_camera *camera, int32_t *out,      \
        char **error))                                                         \
    X(int32_t, camera_is_camera_device_removed, (const pylon_camera *camera,   \
        int32_t *out, char **error))                                           \
    /* max_images: grabbing stops after this many, or never if negative.       \
     * strategy: PYLON_GRAB_*. */                                              \
    X(int32_t, camera_start_grabbing, (pylon_camera *camera,                   \
        int64_t max_images, int32_t strategy, char **error))                   \
    X(int32_t, camera_stop_grabbing, (pylon_camera *camera, char **error))     \
    /* Returns 1 or 0. Cannot fail. */                                         \
    X(int32_t, camera_is_grabbing, (const pylon_camera *camera))               \
    /* The old content of `result` is released in every case. *out is 1 if     \
     * there was a new one, and 0 if the camera is not grabbing. A timeout     \
     * also gives 0, or PYLON_SHIM_TIMEOUT if fail_on_timeout is not 0. */     \
    X(int32_t, camera_retrieve_result, (pylon_camera *camera,                  \
        pylon_grab_result *result, uint32_t timeout_ms,                        \
        int32_t fail_on_timeout, int32_t *out, char **error))                  \
    /* which: PYLON_WAIT_*. */                                                 \
    X(int32_t, camera_get_wait_object, (const pylon_camera *camera,            \
        int32_t which, pylon_wait_object **out, char **error))                 \
                                                                               \
    /* --- wait object --- */                                                  \
    X(void, wait_object_destroy, (pylon_wait_object *object))                  \
    /* *out is 1 if the object was signaled before the timeout. */             \
    X(int32_t, wait_object_wait, (const pylon_wait_object *object,             \
        uint32_t timeout_ms, int32_t *out, char **error))                      \
                                                                               \
    /* --- grab result --- */                                                  \
    /* A new grab result is empty. All others here fail for an empty one. */   \
    X(int32_t, grab_result_new, (pylon_grab_result **out, char **error))       \
    X(void, grab_result_destroy, (pylon_grab_result *result))                  \
    X(int32_t, grab_result_grab_succeeded, (const pylon_grab_result *result,   \
        int32_t *out, char **error))                                           \
    X(int32_t, grab_result_error_description,                                  \
        (const pylon_grab_result *result, char **out, char **error))           \
    X(int32_t, grab_result_error_code, (const pylon_grab_result *result,       \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_width, (const pylon_grab_result *result,            \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_height, (const pylon_grab_result *result,           \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_offset_x, (const pylon_grab_result *result,         \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_offset_y, (const pylon_grab_result *result,         \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_padding_x, (const pylon_grab_result *result,        \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_padding_y, (const pylon_grab_result *result,        \
        uint32_t *out, char **error))                                          \
    /* Bytes from the start of a row to the start of the next. Fails if that   \
     * is not a whole number. */                                               \
    X(int32_t, grab_result_stride, (const pylon_grab_result *result,           \
        size_t *out, char **error))                                            \
    /* Fails for empty results and failed grabs. On success, *out points to    \
     * *out_len initialized, readable bytes in one allocation, unchanged until \
     * the result is destroyed or reused. A zero length allows a null pointer. \
     * Includes row padding (values unspecified), but no trailing padding or   \
     * chunk data. Image size <= payload size <= buffer size. */              \
    X(int32_t, grab_result_buffer, (const pylon_grab_result *result,           \
        const uint8_t **out, size_t *out_len, char **error))                   \
    X(int32_t, grab_result_image_size, (const pylon_grab_result *result,       \
        size_t *out, char **error))                                            \
    X(int32_t, grab_result_payload_size, (const pylon_grab_result *result,     \
        size_t *out, char **error))                                            \
    /* The size of the allocated buffer. */                                    \
    X(int32_t, grab_result_buffer_size, (const pylon_grab_result *result,      \
        size_t *out, char **error))                                            \
    /* A value of Pylon::EPixelType. */                                        \
    X(int32_t, grab_result_pixel_type, (const pylon_grab_result *result,       \
        uint32_t *out, char **error))                                          \
    X(int32_t, grab_result_block_id, (const pylon_grab_result *result,         \
        uint64_t *out, char **error))                                          \
    X(int32_t, grab_result_time_stamp, (const pylon_grab_result *result,       \
        uint64_t *out, char **error))                                          \
    /* How many images the grab strategy dropped before this one. */           \
    X(int32_t, grab_result_number_of_skipped_images,                           \
        (const pylon_grab_result *result, int64_t *out, char **error))         \
                                                                               \
    /* --- pixel types --- */                                                  \
    /* The name of a value of Pylon::EPixelType. Empty if pylon does not know  \
     * it. sfnc_version: PYLON_SFNC_VERSION_*. */                              \
    X(int32_t, get_name_by_pixel_type, (uint32_t pixel_type,                   \
        int32_t sfnc_version, char **out, char **error))                       \
                                                                               \
    /* --- node maps --- */                                                    \
    X(int32_t, node_map_load, (const pylon_node_map *map,                      \
        const char *filename, size_t filename_len, int32_t validate,           \
        char **error))                                                         \
    X(int32_t, node_map_save, (const pylon_node_map *map,                      \
        const char *filename, size_t filename_len, char **error))              \
    X(int32_t, node_map_load_from_string, (const pylon_node_map *map,          \
        const char *features, size_t features_len, int32_t validate,           \
        char **error))                                                         \
    X(int32_t, node_map_save_to_string, (const pylon_node_map *map,            \
        char **out, char **error))                                             \
                                                                               \
    /* --- nodes --- */                                                        \
    /* type: PYLON_NODE_*. *out gets the bits PYLON_NODE_READABLE and          \
     * PYLON_NODE_WRITABLE, and is 0 if there is no such node. */              \
    X(int32_t, node_get_access, (const pylon_node_map *map, const char *name,  \
        size_t name_len, int32_t type, int32_t *out, char **error))            \
    X(int32_t, boolean_node_get_value, (const pylon_node_map *map,             \
        const char *name, size_t name_len, int32_t *out, char **error))        \
    X(int32_t, boolean_node_set_value, (const pylon_node_map *map,             \
        const char *name, size_t name_len, int32_t value, char **error))       \
    X(int32_t, integer_node_get_value, (const pylon_node_map *map,             \
        const char *name, size_t name_len, int64_t *out, char **error))        \
    X(int32_t, integer_node_get_min, (const pylon_node_map *map,               \
        const char *name, size_t name_len, int64_t *out, char **error))        \
    X(int32_t, integer_node_get_max, (const pylon_node_map *map,               \
        const char *name, size_t name_len, int64_t *out, char **error))        \
    X(int32_t, integer_node_get_unit, (const pylon_node_map *map,              \
        const char *name, size_t name_len, char **out, char **error))          \
    X(int32_t, integer_node_set_value, (const pylon_node_map *map,             \
        const char *name, size_t name_len, int64_t value, char **error))       \
    X(int32_t, float_node_get_value, (const pylon_node_map *map,               \
        const char *name, size_t name_len, double *out, char **error))         \
    X(int32_t, float_node_get_min, (const pylon_node_map *map,                 \
        const char *name, size_t name_len, double *out, char **error))         \
    X(int32_t, float_node_get_max, (const pylon_node_map *map,                 \
        const char *name, size_t name_len, double *out, char **error))         \
    X(int32_t, float_node_get_unit, (const pylon_node_map *map,                \
        const char *name, size_t name_len, char **out, char **error))          \
    X(int32_t, float_node_set_value, (const pylon_node_map *map,               \
        const char *name, size_t name_len, double value, char **error))        \
    X(int32_t, enum_node_get_value, (const pylon_node_map *map,                \
        const char *name, size_t name_len, char **out, char **error))          \
    X(int32_t, enum_node_get_settable_values, (const pylon_node_map *map,      \
        const char *name, size_t name_len, char ***out, size_t *out_len,       \
        char **error))                                                         \
    X(int32_t, enum_node_set_value, (const pylon_node_map *map,                \
        const char *name, size_t name_len, const char *value,                  \
        size_t value_len, char **error))                                       \
    X(int32_t, string_node_get_value, (const pylon_node_map *map,              \
        const char *name, size_t name_len, char **out, char **error))          \
    X(int32_t, string_node_set_value, (const pylon_node_map *map,              \
        const char *name, size_t name_len, const char *value,                  \
        size_t value_len, char **error))                                       \
    X(int32_t, command_node_execute, (const pylon_node_map *map,               \
        const char *name, size_t name_len, int32_t verify, char **error))      \
                                                                               \
    /* --- not on every platform, or added after the first shim of ABI 2 --- */\
    /* A new file descriptor that is readable while the object is signaled.    \
     * Do not read from it. Not on Windows. */                                 \
    X(int32_t, wait_object_dup_fd, (const pylon_wait_object *object,           \
        int32_t *out, char **error))

#define PYLON_SHIM_FIELD(result, name, parameters) result (*name) parameters;

typedef struct pylon_shim_api {
    /* These two fields are the same in every ABI version. */
    uint32_t abi_version;
    /* The size of this struct in the shim, in bytes. */
    uint32_t struct_size;

    PYLON_SHIM_FUNCTIONS(PYLON_SHIM_FIELD)
} pylon_shim_api;

/* --- Exported functions --------------------------------------------------- */

/* Set when the shim itself is compiled. */
#ifndef PYLON_SHIM_EXPORT
#define PYLON_SHIM_EXPORT
#endif

/* Returns the table, which is static. The name of this function, and that the
 * table starts with abi_version and struct_size, are the same in every ABI
 * version. Check both fields before using the rest of the table. */
PYLON_SHIM_EXPORT const pylon_shim_api *pylon_shim_get_api(void);

/* Describes this build of the shim: its ABI version, the pylon SDK it was
 * compiled against, its target platform, the compiler, the system SDK and
 * the source revision. It is one line that starts with
 * "libpylon-cabi build-info:", followed by key=value fields separated by
 * spaces. Which fields there are depends on the platform. The string is
 * static: do not free it. Running `strings` on the library also finds it.
 *
 * This is not in the table, so that it can be read before the ABI version is
 * checked, for a message that says which shim has the wrong one. Every shim
 * since ABI version 2 has it, and the first ones of version 1 do not. */
PYLON_SHIM_EXPORT const char *pylon_cabi_build_info(void);

#ifdef __cplusplus
} /* extern "C" */
#endif
