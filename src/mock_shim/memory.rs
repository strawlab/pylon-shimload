//! Own the memory behind each return value until the corresponding free call.
//! The device list owns only its array. A string list also owns its strings.

use std::ffi::{CStr, c_char};
use std::ptr::null_mut;
use std::sync::Arc;

use super::{DeviceInfo, ErrorOut, Kind, State, Status, state};

#[derive(Default)]
pub(super) enum List {
    #[default]
    Normal,
    Empty,
    Null,
    NullElement,
}

#[derive(Default)]
pub(super) enum Property {
    #[default]
    Normal,
    Value(&'static CStr),
    Null,
    Error(Status, Option<&'static CStr>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Free {
    String,
    Strings(usize),
    Devices,
}

pub(super) enum Allocation {
    String(Arc<CStr>),
    Strings {
        pointers: Vec<*mut c_char>,
        _values: Vec<Arc<CStr>>,
    },
    Devices(Vec<*mut DeviceInfo>),
}

// SAFETY: the raw pointers are read-only ABI values. They refer to immutable
// strings owned here or opaque handles kept alive by the same locked State.
// Moving the vectors between threads neither moves nor mutates their contents.
unsafe impl Send for Allocation {}

impl Allocation {
    fn address(&self) -> usize {
        match self {
            Self::String(value) => value.as_ptr().addr(),
            Self::Strings { pointers, .. } => pointers.as_ptr().addr(),
            Self::Devices(list) => list.as_ptr().addr(),
        }
    }

    fn deallocator(&self) -> Free {
        match self {
            Self::String(_) => Free::String,
            Self::Strings { pointers, .. } => Free::Strings(pointers.len()),
            Self::Devices(_) => Free::Devices,
        }
    }
}

impl State {
    pub(super) fn string(&mut self, value: &CStr) -> *mut c_char {
        let value: Arc<CStr> = value.into();
        let ptr = value.as_ptr().cast_mut();
        self.allocations.push(Allocation::String(value));
        ptr
    }

    pub(super) fn free(&mut self, address: usize, called: Free) {
        let Some(index) = self.allocations.iter().position(|a| a.address() == address) else {
            self.violations
                .push(format!("unknown or already freed allocation in {called:?}"));
            return;
        };
        let expected = self.allocations[index].deallocator();
        if called != expected {
            self.violations
                .push(format!("called {called:?}, expected {expected:?}"));
            return;
        }
        self.allocations.swap_remove(index);
    }
}

pub(super) unsafe extern "C" fn free_string(ptr: *mut c_char) {
    state().free(ptr.addr(), Free::String);
}

pub(super) unsafe extern "C" fn free_strings(ptr: *mut *mut c_char, len: usize) {
    state().free(ptr.addr(), Free::Strings(len));
}

pub(super) unsafe extern "C" fn free_device_list(ptr: *mut *mut DeviceInfo) {
    state().free(ptr.addr(), Free::Devices);
}

// As in the shim, the caller provides writable output pointers. Even empty
// lists have a real allocation. Nulls simulate malformed successful replies.
pub(super) unsafe extern "C" fn enumerate_devices(
    out: *mut *mut *mut DeviceInfo,
    len: *mut usize,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let mode = std::mem::take(&mut s.list);
    if matches!(mode, List::Null) {
        unsafe {
            out.write(null_mut());
            len.write(1);
        }
        return 0;
    }
    let mut devices: Vec<*mut DeviceInfo> = Vec::with_capacity(3);
    if !matches!(mode, List::Empty) {
        for i in 0..3 {
            if i == 1 && matches!(mode, List::NullElement) {
                devices.push(null_mut());
            } else if let Some(ptr) = s.create(Kind::DeviceInfo) {
                devices.push(ptr);
            } else {
                for ptr in devices.into_iter().filter(|p| !p.is_null()) {
                    s.destroy(ptr, Kind::DeviceInfo);
                }
                return 2;
            }
        }
    }
    unsafe {
        out.write(devices.as_mut_ptr());
        len.write(devices.len());
    }
    s.allocations.push(Allocation::Devices(devices));
    0
}

pub(super) unsafe extern "C" fn device_info_get_property_names(
    info: *const DeviceInfo,
    out: *mut *mut *mut c_char,
    len: *mut usize,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    if s.lookup(info, Kind::DeviceInfo).is_none() {
        return 1;
    }
    let mode = std::mem::take(&mut s.list);
    if matches!(mode, List::Null) {
        unsafe {
            out.write(null_mut());
            len.write(1);
        }
        return 0;
    }
    let mut pointers = Vec::with_capacity(3);
    let mut values = Vec::new();
    if !matches!(mode, List::Empty) {
        for name in [c"ModelName", c"SerialNumber", c"Vendor\xff"] {
            if pointers.len() == 1 && matches!(mode, List::NullElement) {
                pointers.push(null_mut());
                continue;
            }
            let value: Arc<CStr> = name.into();
            pointers.push(value.as_ptr().cast_mut());
            values.push(value);
        }
    }
    unsafe {
        out.write(pointers.as_mut_ptr());
        len.write(pointers.len());
    }
    s.allocations.push(Allocation::Strings {
        pointers,
        _values: values,
    });
    0
}

pub(super) unsafe extern "C" fn device_info_get_property_value(
    info: *const DeviceInfo,
    _: *const c_char,
    _: usize,
    out: *mut *mut c_char,
    error: ErrorOut,
) -> Status {
    let mut s = state();
    if s.lookup(info, Kind::DeviceInfo).is_none() {
        return 1;
    }
    if let Some(pause) = s.pause_property.take() {
        drop(s);
        if pause.wait().is_none() {
            return 1;
        }
        s = state();
    }
    let ptr = match std::mem::take(&mut s.property) {
        Property::Normal => s.string(c"Mock camera"),
        Property::Value(value) => s.string(value),
        Property::Null => null_mut(),
        Property::Error(status, message) => {
            if let Some(message) = message {
                unsafe { error.write(s.string(message)) };
            }
            return status;
        }
    };
    unsafe { out.write(ptr) };
    0
}
