/* Compile only. No SDK, shim or camera needed. */
#include "libpylon-cabi.h"

#define CHECK(expr) _Static_assert((expr), #expr)
#define TYPE(expr, type) CHECK(_Generic((expr), type: 1, default: 0))

CHECK(PYLON_CABI_VERSION == 2);
CHECK(PYLON_SHIM_OK == 0);
CHECK(PYLON_SHIM_ERROR == 1);
CHECK(PYLON_SHIM_OUT_OF_MEMORY == 2);
CHECK(PYLON_SHIM_INVALID_ARGUMENT == 3);
CHECK(PYLON_SHIM_OUT_OF_RANGE == 4);
CHECK(PYLON_SHIM_ACCESS_DENIED == 5);
CHECK(PYLON_SHIM_TIMEOUT == 6);
CHECK(PYLON_SHIM_NOT_FOUND == 7);
CHECK(PYLON_NODE_MAP_DEVICE == 0);
CHECK(PYLON_NODE_MAP_TRANSPORT_LAYER == 1);
CHECK(PYLON_NODE_MAP_STREAM_GRABBER == 2);
CHECK(PYLON_NODE_MAP_EVENT_GRABBER == 3);
CHECK(PYLON_NODE_MAP_INSTANT_CAMERA == 4);
CHECK(PYLON_NODE_BOOLEAN == 0);
CHECK(PYLON_NODE_INTEGER == 1);
CHECK(PYLON_NODE_FLOAT == 2);
CHECK(PYLON_NODE_ENUM == 3);
CHECK(PYLON_NODE_COMMAND == 4);
CHECK(PYLON_NODE_STRING == 5);
CHECK(PYLON_NODE_READABLE == 1);
CHECK(PYLON_NODE_WRITABLE == 2);
CHECK(PYLON_GRAB_ONE_BY_ONE == 0);
CHECK(PYLON_GRAB_LATEST_IMAGE_ONLY == 1);
CHECK(PYLON_GRAB_LATEST_IMAGES == 2);
CHECK(PYLON_GRAB_UPCOMING_IMAGE == 3);
CHECK(PYLON_SFNC_VERSION_PRE2_0 == 0);
CHECK(PYLON_SFNC_VERSION_2_0 == 1);
CHECK(PYLON_WAIT_GRAB_RESULT == 0);
CHECK(PYLON_WAIT_GRAB_STOP == 1);

TYPE(&pylon_shim_get_api, const pylon_shim_api *(*)(void));
TYPE(&pylon_cabi_build_info, const char *(*)(void));

typedef struct {
    const pylon_camera *camera;
    const pylon_grab_result *grab_result;
    int32_t which;
} abi2_node_map;

CHECK(sizeof(pylon_node_map) == sizeof(abi2_node_map));
CHECK(_Alignof(pylon_node_map) == _Alignof(abi2_node_map));
#define NODE_FIELD(name, type)                                                 \
    CHECK(offsetof(pylon_node_map, name) == offsetof(abi2_node_map, name));     \
    TYPE(((pylon_node_map *)0)->name, type)
NODE_FIELD(camera, const pylon_camera *);
NODE_FIELD(grab_result, const pylon_grab_result *);
NODE_FIELD(which, int32_t);

/* Compare the prefix on this target. A larger table is compatible. */
typedef struct {
    uint32_t abi_version;
    uint32_t struct_size;
#define X(result, name, parameters) result (*name) parameters;
#include "slots.inc"
#undef X
} abi2_api;

CHECK(sizeof(pylon_shim_api) >= sizeof(abi2_api));
CHECK(_Alignof(pylon_shim_api) == _Alignof(abi2_api));
#define FIELD(name, type)                                                      \
    CHECK(offsetof(pylon_shim_api, name) == offsetof(abi2_api, name));          \
    TYPE(((pylon_shim_api *)0)->name, type)
FIELD(abi_version, uint32_t);
FIELD(struct_size, uint32_t);
#define X(result, name, parameters) FIELD(name, result (*) parameters);
#include "slots.inc"
#undef X
