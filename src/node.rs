//! Node maps and their nodes.

use crate::ffi::{self, CameraNodeMap, NodeMapRef, NodeType, op};
use crate::{GrabResult, InstantCamera, PylonError, PylonResult};

/// The GenICam node map of a camera or a grab result.
///
/// A node map and the nodes that it returns borrow the camera or the grab
/// result, so they cannot be used after it is dropped:
///
/// ```compile_fail,E0505
/// # fn main() -> pylon_shimload::PylonResult<()> {
/// let camera = pylon_shimload::create_first_device()?;
/// camera.open()?;
/// let width = camera.node_map().integer_node("Width");
/// drop(camera);
/// width.value()?; // error: cannot move out of `camera` because it is borrowed
/// # Ok(())
/// # }
/// ```
///
/// A node of [`GrabResult::chunk_data_node_map`] also cannot be kept while the
/// grab result is used for the next image:
///
/// ```compile_fail,E0502
/// # use pylon_shimload::{GrabResult, InstantCamera, PylonResult, TimeoutHandling};
/// # fn f(camera: &InstantCamera, result: &mut GrabResult) -> PylonResult<()> {
/// let time = result.chunk_data_node_map().integer_node("ChunkTimestamp");
/// camera.retrieve_result(1000, result, TimeoutHandling::ThrowException)?;
/// time.value()?; // error: cannot borrow `*result` as mutable
/// # Ok(())
/// # }
/// ```
///
/// Creating a map or a typed node does not call pylon. You can create a node
/// before opening the camera. Each pylon operation looks up the node by name and
/// type. For a missing node, access checks return `Ok(false)` and reading the
/// value fails with [`ErrorKind::NotFound`](crate::ErrorKind::NotFound).
///
/// ```no_run
/// # fn main() -> pylon_shimload::PylonResult<()> {
/// let camera = pylon_shimload::create_first_device()?;
/// let width = camera.node_map().integer_node("Width");
/// camera.open()?;
/// println!("{}", width.value()?);
/// # Ok(())
/// # }
/// ```
#[must_use]
#[derive(Clone, Copy)]
pub struct NodeMap<'parent> {
    raw: NodeMapRef<'parent>,
}

impl std::fmt::Debug for NodeMap<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut map = f.debug_tuple("NodeMap");
        match self.raw {
            NodeMapRef::Camera(_, which) => map.field(&which),
            NodeMapRef::ChunkData(_) => map.field(&"ChunkData"),
        }
        .finish()
    }
}

impl InstantCamera {
    fn camera_node_map(&self, which: CameraNodeMap) -> NodeMap<'_> {
        NodeMap {
            raw: NodeMapRef::Camera(&self.handle, which),
        }
    }

    /// Returns the camera node map.
    pub fn node_map(&self) -> NodeMap<'_> {
        self.camera_node_map(CameraNodeMap::Device)
    }
    /// Returns the transport-layer node map.
    pub fn tl_node_map(&self) -> NodeMap<'_> {
        self.camera_node_map(CameraNodeMap::TransportLayer)
    }
    /// Returns the stream-grabber node map. Its nodes can be used only while the
    /// camera is open.
    pub fn stream_grabber_node_map(&self) -> NodeMap<'_> {
        self.camera_node_map(CameraNodeMap::StreamGrabber)
    }
    /// Returns the event-grabber node map. Its nodes can be used only while the
    /// camera is open.
    pub fn event_grabber_node_map(&self) -> NodeMap<'_> {
        self.camera_node_map(CameraNodeMap::EventGrabber)
    }
    /// Returns the instant-camera node map.
    pub fn instant_camera_node_map(&self) -> NodeMap<'_> {
        self.camera_node_map(CameraNodeMap::InstantCamera)
    }
}

impl GrabResult {
    /// Returns the chunk-data node map for this result.
    pub fn chunk_data_node_map(&self) -> NodeMap<'_> {
        NodeMap {
            raw: NodeMapRef::ChunkData(&self.handle),
        }
    }
}

impl<'parent> NodeMap<'parent> {
    /// Loads feature settings from a file.
    /// Returns [`PylonError::NonUtf8Path`] if the path is not valid UTF-8.
    pub fn load<P: AsRef<std::path::Path>>(&self, path: P, validate: bool) -> PylonResult<()> {
        self.raw
            .load(op!(node_map_load), path_to_str(path.as_ref())?, validate)
    }
    /// Saves feature settings to a file, in the format described at
    /// [`save_to_string`](Self::save_to_string).
    /// Returns [`PylonError::NonUtf8Path`] if the path is not valid UTF-8.
    pub fn save<P: AsRef<std::path::Path>>(&self, path: P) -> PylonResult<()> {
        self.raw.save(path_to_str(path.as_ref())?)
    }
    /// Loads feature settings from a serialized string.
    pub fn load_from_string(&self, features: &str, validate: bool) -> PylonResult<()> {
        self.raw
            .load(op!(node_map_load_from_string), features, validate)
    }
    /// Serializes the node map into a string.
    ///
    /// The format is that of pylon's `.pfs` files and depends on the version of
    /// pylon. Pylon 7.3 writes the name and the value of a feature, separated by a
    /// tab. Pylon 26.11 writes the selectors that the value belongs to in between:
    ///
    /// ```text
    /// TriggerMode\t{TriggerSelector=FrameBurstStart}\tOff
    /// ```
    ///
    /// where `\t` is a tab.
    pub fn save_to_string(&self) -> PylonResult<String> {
        self.raw.save_to_string()
    }

    /// Returns a boolean node by name.
    pub fn boolean_node(&self, name: &str) -> BooleanNode<'parent> {
        BooleanNode(self.raw.node(name))
    }
    /// Returns an integer node by name.
    pub fn integer_node(&self, name: &str) -> IntegerNode<'parent> {
        IntegerNode(self.raw.node(name))
    }
    /// Returns a floating-point node by name.
    pub fn float_node(&self, name: &str) -> FloatNode<'parent> {
        FloatNode(self.raw.node(name))
    }
    /// Returns an enum node by name.
    pub fn enum_node(&self, name: &str) -> EnumNode<'parent> {
        EnumNode(self.raw.node(name))
    }
    /// Returns a command node by name.
    pub fn command_node(&self, name: &str) -> CommandNode<'parent> {
        CommandNode(self.raw.node(name))
    }
    /// Returns a string node by name.
    pub fn string_node(&self, name: &str) -> StringNode<'parent> {
        StringNode(self.raw.node(name))
    }
}

/// Defines a type of node with the methods that all of them have.
macro_rules! node_type {
    ($(#[$doc:meta])* $name:ident, $node_type:ident) => {
        $(#[$doc])*
        ///
        /// It borrows the camera or grab result it comes from, see [`NodeMap`].
        #[must_use]
        #[derive(Clone)]
        pub struct $name<'parent>(ffi::Node<'parent>);

        impl std::fmt::Debug for $name<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_tuple(stringify!($name)).field(&self.name()).finish()
            }
        }

        impl $name<'_> {
            /// Returns the node name.
            pub fn name(&self) -> &str {
                &self.0.name
            }

            /// Returns whether the node can be read now. This is `false` if there
            /// is no node of this name and type.
            pub fn is_readable(&self) -> PylonResult<bool> {
                Ok(self.0.access(NodeType::$node_type)?.0)
            }

            /// Returns whether the node can be written, or a command be executed,
            /// now. This is `false` if there is no node of this name and type.
            pub fn is_writable(&self) -> PylonResult<bool> {
                Ok(self.0.access(NodeType::$node_type)?.1)
            }
        }
    };
}

node_type! {
    /// Boolean-valued GenICam parameter.
    BooleanNode, Boolean
}

impl BooleanNode<'_> {
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<bool> {
        Ok(self.0.get(op!(boolean_node_get_value))? != 0)
    }
    /// Sets the current value.
    pub fn set_value(&self, value: bool) -> PylonResult<()> {
        self.0.set(op!(boolean_node_set_value), value.into())
    }
}

node_type! {
    /// Integer-valued GenICam parameter.
    IntegerNode, Integer
}

impl IntegerNode<'_> {
    /// Returns the engineering unit string.
    pub fn unit(&self) -> PylonResult<String> {
        self.0.get_string(op!(integer_node_get_unit))
    }
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<i64> {
        self.0.get(op!(integer_node_get_value))
    }
    /// Returns the minimum allowed value.
    pub fn min(&self) -> PylonResult<i64> {
        self.0.get(op!(integer_node_get_min))
    }
    /// Returns the maximum allowed value.
    pub fn max(&self) -> PylonResult<i64> {
        self.0.get(op!(integer_node_get_max))
    }
    /// Sets the current value.
    pub fn set_value(&self, value: i64) -> PylonResult<()> {
        self.0.set(op!(integer_node_set_value), value)
    }
}

node_type! {
    /// Floating-point GenICam parameter.
    FloatNode, Float
}

impl FloatNode<'_> {
    /// Returns the engineering unit string.
    pub fn unit(&self) -> PylonResult<String> {
        self.0.get_string(op!(float_node_get_unit))
    }
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<f64> {
        self.0.get(op!(float_node_get_value))
    }
    /// Returns the minimum allowed value.
    pub fn min(&self) -> PylonResult<f64> {
        self.0.get(op!(float_node_get_min))
    }
    /// Returns the maximum allowed value.
    pub fn max(&self) -> PylonResult<f64> {
        self.0.get(op!(float_node_get_max))
    }
    /// Sets the current value.
    pub fn set_value(&self, value: f64) -> PylonResult<()> {
        self.0.set(op!(float_node_set_value), value)
    }
}

node_type! {
    /// Enum-valued GenICam parameter.
    EnumNode, Enum
}

impl EnumNode<'_> {
    /// Returns the currently selected entry.
    pub fn value(&self) -> PylonResult<String> {
        self.0.get_string(op!(enum_node_get_value))
    }
    /// Returns the values currently accepted by the node.
    pub fn settable_values(&self) -> PylonResult<Vec<String>> {
        self.0.settable_values()
    }
    /// Selects a new enum entry by name.
    pub fn set_value(&self, value: &str) -> PylonResult<()> {
        self.0.set_string(op!(enum_node_set_value), value)
    }
}

node_type! {
    /// String-valued GenICam parameter, for example `DeviceUserID`.
    StringNode, String
}

impl StringNode<'_> {
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<String> {
        self.0.get_string(op!(string_node_get_value))
    }
    /// Sets the current value.
    pub fn set_value(&self, value: &str) -> PylonResult<()> {
        self.0.set_string(op!(string_node_set_value), value)
    }
}

node_type! {
    /// Command-like GenICam parameter.
    CommandNode, Command
}

impl CommandNode<'_> {
    /// Executes the command.
    pub fn execute(&self, verify: bool) -> PylonResult<()> {
        self.0.set(op!(command_node_execute), verify.into())
    }
}

fn path_to_str(path: &std::path::Path) -> PylonResult<&str> {
    path.to_str().ok_or_else(|| PylonError::NonUtf8Path {
        path: path.to_owned(),
    })
}
