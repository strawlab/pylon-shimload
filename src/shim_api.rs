//! The API table of the shim, as declared in `libpylon-cabi.h`.

use std::ffi::{c_char, c_void};

use crate::ffi::{Camera, DeviceInfo, GrabResult, NodeMap, WaitObject};

/// What a function that can fail returns: `PYLON_SHIM_OK` or another
/// `PYLON_SHIM_*` code.
pub(crate) type Status = i32;

/// The argument that receives the message of an error.
pub(crate) type ErrorOut = *mut *mut c_char;

macro_rules! shim_api {
    (
        required { $(fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)* }
        optional { $(fn $opt_name:ident($($opt_arg:ty),*) $(-> $opt_ret:ty)?;)* }
    ) => {
        /// All functions of the shim. They are called through the wrappers in
        /// [`crate::ffi`].
        #[repr(C)]
        pub(crate) struct ShimApi {
            pub abi_version: u32,
            pub struct_size: u32,
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            $(pub $opt_name: Option<unsafe extern "C" fn($($opt_arg),*) $(-> $opt_ret)?>,)*
        }

        impl ShimApi {
            /// Give every unused slot a stub with the exact C signature.
            #[cfg(test)]
            pub(crate) fn mock() -> Self {
                Self {
                    abi_version: crate::EXPECTED_CABI_VERSION,
                    struct_size: size_of::<Self>() as u32,
                    $($name: {
                        unsafe extern "C" fn stub($(_: $arg),*) $(-> $ret)? {
                            crate::mock_shim::unexpected(stringify!($name));
                            shim_api!(@failure $($ret)?)
                        }
                        stub
                    },)*
                    $($opt_name: None,)*
                }
            }

            /// Returns the name of a required function that is null.
            ///
            /// # Safety
            ///
            /// The memory at `api` must be initialized, but need not be a valid
            /// `ShimApi`.
            pub(crate) unsafe fn null_function(api: *const Self) -> Option<&'static str> {
                // SAFETY: promised by the caller. A function pointer has the
                // size of any other pointer.
                unsafe {
                    $(if (&raw const (*api).$name).cast::<*const c_void>().read().is_null() {
                        return Some(stringify!($name));
                    })*
                }
                None
            }
        }

        #[cfg(test)]
        const REQUIRED_COUNT: usize = [$(stringify!($name)),*].len();

        #[cfg(test)]
        const OFFSETS: &[usize] = &[
            $(std::mem::offset_of!(ShimApi, $name),)*
            $(std::mem::offset_of!(ShimApi, $opt_name),)*
        ];

        #[cfg(test)]
        const SIGNATURES: &[(&str, &[&str], &str)] = &[
            $((stringify!($name), &[$(stringify!($arg)),*], stringify!($($ret)?)),)*
            $((stringify!($opt_name), &[$(stringify!($opt_arg)),*], stringify!($($opt_ret)?)),)*
        ];
    };
    (@failure) => { () };
    (@failure $ret:ty) => { 1 };
}

// The order and the types must be those of `PYLON_SHIM_FUNCTIONS` in the
// header. A test below checks this.
shim_api! {
    required {
        // --- memory ---
        fn free_string(*mut c_char);
        fn free_strings(*mut *mut c_char, usize);
        fn free_device_list(*mut *mut DeviceInfo);

        // --- the pylon runtime ---
        fn runtime_initialize(ErrorOut) -> Status;
        fn runtime_terminate();
        fn get_version(*mut u32, *mut u32, *mut u32, *mut u32, ErrorOut) -> Status;

        // --- finding cameras ---
        fn create_first_device(*mut *mut Camera, ErrorOut) -> Status;
        fn create_device(*const DeviceInfo, *mut *mut Camera, ErrorOut) -> Status;
        fn create_device_by_ip(*const c_char, usize, *mut *mut Camera, ErrorOut) -> Status;
        fn enumerate_devices(*mut *mut *mut DeviceInfo, *mut usize, ErrorOut) -> Status;

        // --- device info ---
        fn device_info_destroy(*mut DeviceInfo);
        fn device_info_get_property_names(*const DeviceInfo, *mut *mut *mut c_char, *mut usize, ErrorOut) -> Status;
        fn device_info_get_property_value(*const DeviceInfo, *const c_char, usize, *mut *mut c_char, ErrorOut) -> Status;

        // --- camera ---
        fn camera_destroy(*mut Camera);
        fn camera_get_device_info(*const Camera, *mut *mut DeviceInfo, ErrorOut) -> Status;
        fn camera_open(*mut Camera, ErrorOut) -> Status;
        fn camera_close(*mut Camera, ErrorOut) -> Status;
        fn camera_is_open(*const Camera, *mut i32, ErrorOut) -> Status;
        fn camera_is_camera_device_removed(*const Camera, *mut i32, ErrorOut) -> Status;
        fn camera_start_grabbing(*mut Camera, i64, i32, ErrorOut) -> Status;
        fn camera_stop_grabbing(*mut Camera, ErrorOut) -> Status;
        fn camera_is_grabbing(*const Camera) -> i32;
        fn camera_retrieve_result(*mut Camera, *mut GrabResult, u32, i32, *mut i32, ErrorOut) -> Status;
        fn camera_get_wait_object(*const Camera, i32, *mut *mut WaitObject, ErrorOut) -> Status;

        // --- wait object ---
        fn wait_object_destroy(*mut WaitObject);
        fn wait_object_wait(*const WaitObject, u32, *mut i32, ErrorOut) -> Status;

        // --- grab result ---
        fn grab_result_new(*mut *mut GrabResult, ErrorOut) -> Status;
        fn grab_result_destroy(*mut GrabResult);
        fn grab_result_grab_succeeded(*const GrabResult, *mut i32, ErrorOut) -> Status;
        fn grab_result_error_description(*const GrabResult, *mut *mut c_char, ErrorOut) -> Status;
        fn grab_result_error_code(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_width(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_height(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_offset_x(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_offset_y(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_padding_x(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_padding_y(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_stride(*const GrabResult, *mut usize, ErrorOut) -> Status;
        fn grab_result_buffer(*const GrabResult, *mut *const u8, *mut usize, ErrorOut) -> Status;
        fn grab_result_image_size(*const GrabResult, *mut usize, ErrorOut) -> Status;
        fn grab_result_payload_size(*const GrabResult, *mut usize, ErrorOut) -> Status;
        fn grab_result_buffer_size(*const GrabResult, *mut usize, ErrorOut) -> Status;
        fn grab_result_pixel_type(*const GrabResult, *mut u32, ErrorOut) -> Status;
        fn grab_result_block_id(*const GrabResult, *mut u64, ErrorOut) -> Status;
        fn grab_result_time_stamp(*const GrabResult, *mut u64, ErrorOut) -> Status;
        fn grab_result_number_of_skipped_images(*const GrabResult, *mut i64, ErrorOut) -> Status;

        // --- pixel types ---
        fn get_name_by_pixel_type(u32, i32, *mut *mut c_char, ErrorOut) -> Status;

        // --- node maps ---
        fn node_map_load(*const NodeMap, *const c_char, usize, i32, ErrorOut) -> Status;
        fn node_map_save(*const NodeMap, *const c_char, usize, ErrorOut) -> Status;
        fn node_map_load_from_string(*const NodeMap, *const c_char, usize, i32, ErrorOut) -> Status;
        fn node_map_save_to_string(*const NodeMap, *mut *mut c_char, ErrorOut) -> Status;

        // --- nodes ---
        fn node_get_access(*const NodeMap, *const c_char, usize, i32, *mut i32, ErrorOut) -> Status;
        fn boolean_node_get_value(*const NodeMap, *const c_char, usize, *mut i32, ErrorOut) -> Status;
        fn boolean_node_set_value(*const NodeMap, *const c_char, usize, i32, ErrorOut) -> Status;
        fn integer_node_get_value(*const NodeMap, *const c_char, usize, *mut i64, ErrorOut) -> Status;
        fn integer_node_get_min(*const NodeMap, *const c_char, usize, *mut i64, ErrorOut) -> Status;
        fn integer_node_get_max(*const NodeMap, *const c_char, usize, *mut i64, ErrorOut) -> Status;
        fn integer_node_get_unit(*const NodeMap, *const c_char, usize, *mut *mut c_char, ErrorOut) -> Status;
        fn integer_node_set_value(*const NodeMap, *const c_char, usize, i64, ErrorOut) -> Status;
        fn float_node_get_value(*const NodeMap, *const c_char, usize, *mut f64, ErrorOut) -> Status;
        fn float_node_get_min(*const NodeMap, *const c_char, usize, *mut f64, ErrorOut) -> Status;
        fn float_node_get_max(*const NodeMap, *const c_char, usize, *mut f64, ErrorOut) -> Status;
        fn float_node_get_unit(*const NodeMap, *const c_char, usize, *mut *mut c_char, ErrorOut) -> Status;
        fn float_node_set_value(*const NodeMap, *const c_char, usize, f64, ErrorOut) -> Status;
        fn enum_node_get_value(*const NodeMap, *const c_char, usize, *mut *mut c_char, ErrorOut) -> Status;
        fn enum_node_get_settable_values(*const NodeMap, *const c_char, usize, *mut *mut *mut c_char, *mut usize, ErrorOut) -> Status;
        fn enum_node_set_value(*const NodeMap, *const c_char, usize, *const c_char, usize, ErrorOut) -> Status;
        fn string_node_get_value(*const NodeMap, *const c_char, usize, *mut *mut c_char, ErrorOut) -> Status;
        fn string_node_set_value(*const NodeMap, *const c_char, usize, *const c_char, usize, ErrorOut) -> Status;
        fn command_node_execute(*const NodeMap, *const c_char, usize, i32, ErrorOut) -> Status;
    }
    // Functions that not every platform has, and functions that were added
    // after the first shim of this ABI version. An older shim lacks the latter.
    optional {
        fn wait_object_dup_fd(*const WaitObject, *mut i32, ErrorOut) -> Status;
    }
}

impl ShimApi {
    /// The size of the table up to the first optional function.
    pub(crate) const REQUIRED_SIZE: usize = std::mem::offset_of!(ShimApi, wait_object_dup_fd);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Rust name of the type of a C parameter such as `const char *name`.
    fn rust_type(parameter: &str) -> String {
        if parameter == "char **error" {
            return "ErrorOut".to_string();
        }
        let is_const = parameter.starts_with("const ");
        let declaration = parameter.trim_start_matches("const ");
        let stars = declaration.matches('*').count();
        let base = match declaration.split_whitespace().next().unwrap() {
            "char" => "c_char",
            "uint8_t" => "u8",
            "int32_t" => "i32",
            "uint32_t" => "u32",
            "int64_t" => "i64",
            "uint64_t" => "u64",
            "size_t" => "usize",
            "double" => "f64",
            "pylon_camera" => "Camera",
            "pylon_device_info" => "DeviceInfo",
            "pylon_grab_result" => "GrabResult",
            "pylon_wait_object" => "WaitObject",
            "pylon_node_map" => "NodeMap",
            other => panic!("unknown C type {other}"),
        };
        match (stars, is_const) {
            (0, false) => base.to_string(),
            (_, true) => format!("{}*const {base}", "*mut ".repeat(stars - 1)),
            (_, false) => format!("{}{base}", "*mut ".repeat(stars)),
        }
    }

    /// The table is declared in the header and here. If the two differ, calls
    /// go to the wrong function or with the wrong arguments.
    #[test]
    fn table_is_the_one_in_the_header() {
        let header = include_str!("../libpylon-cabi/include/libpylon-cabi.h");
        let list = header
            .split_once("#define PYLON_SHIM_FUNCTIONS(X)")
            .and_then(|(_, rest)| rest.split_once("#define PYLON_SHIM_FIELD"))
            .unwrap()
            .0
            .replace('\\', " ");
        // Remove the comments and all but single spaces.
        let code: String = list
            .split("/*")
            .enumerate()
            .map(|(i, part)| match i {
                0 => part,
                _ => part.split_once("*/").unwrap().1,
            })
            .collect();
        let code = code.split_whitespace().collect::<Vec<_>>().join(" ");

        check_signatures(&code, SIGNATURES.len());
    }

    /// The live header and Rust bindings can change together. Neither may
    /// change the prefix used by applications and shims built for ABI 2.
    #[test]
    fn abi_2_prefix_is_unchanged() {
        use std::mem::offset_of;

        assert_eq!(crate::EXPECTED_CABI_VERSION, 2);
        assert_eq!(REQUIRED_COUNT, 70);
        assert_eq!(offset_of!(ShimApi, abi_version), 0);
        assert_eq!(offset_of!(ShimApi, struct_size), 4);
        let slot_size = size_of::<unsafe extern "C" fn()>();
        assert_eq!(ShimApi::REQUIRED_SIZE, 8 + 70 * slot_size);
        for (i, &offset) in OFFSETS.iter().enumerate() {
            assert_eq!(offset, 8 + i * slot_size, "offset of {}", SIGNATURES[i].0);
        }
        check_signatures(include_str!("../tests/abi2/slots.inc"), 71);
    }

    fn check_signatures(code: &str, count: usize) {
        let functions: Vec<_> = code.split("X(").skip(1).collect();
        assert_eq!(functions.len(), count);
        assert!(SIGNATURES.len() >= count, "missing ABI functions");
        for (function, (name, args, ret)) in functions.iter().zip(SIGNATURES) {
            // For example `int32_t, camera_open, (pylon_camera *camera, char **error))`
            let [c_ret, c_name, c_params] = function
                .splitn(3, ", ")
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            assert_eq!(c_name, *name);
            let c_params = c_params.trim().trim_matches(['(', ')']);
            let c_args: Vec<_> = match c_params {
                "void" => vec![],
                _ => c_params.split(", ").map(rust_type).collect(),
            };
            assert_eq!(c_args, *args, "arguments of {name}");
            let can_fail = args.last() == Some(&"ErrorOut");
            let expected_ret = match (c_ret, can_fail) {
                ("void", false) => "",
                ("int32_t", true) => "Status",
                ("int32_t", false) => "i32",
                other => panic!("unexpected result of {name}: {other:?}"),
            };
            assert_eq!(*ret, expected_ret, "result of {name}");
        }
    }
}
