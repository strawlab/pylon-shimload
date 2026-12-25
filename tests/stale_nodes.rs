//! A parameter node that outlives its node map returns an error.
//!
//! These tests need a shim and a camera, so they are ignored by default. With
//! an emulated camera (`PYLON_CAMEMU=1`), run them with
//! `cargo test --test stale_nodes -- --ignored`.

use pylon_shimload::{
    GrabOptions, GrabResult, PylonError, PylonResult, TimeoutHandling, create_first_device,
};

fn is_stale<T>(result: PylonResult<T>) -> bool {
    matches!(result, Err(PylonError::StaleNode))
}

#[test]
#[ignore = "needs a shim and a camera"]
fn node_of_a_dropped_camera_is_stale() -> PylonResult<()> {
    let camera = create_first_device()?;
    camera.open()?;
    let node = camera.node_map()?.integer_node("Width")?;
    assert!(node.value()? > 0);

    drop(camera);
    assert!(is_stale(node.value()));
    assert!(is_stale(node.max()));
    assert_eq!(node.name(), "Width");
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn node_is_stale_if_its_camera_is_dropped_on_another_thread() -> PylonResult<()> {
    let camera = create_first_device()?;
    camera.open()?;
    let node = camera.node_map()?.integer_node("Width")?;

    std::thread::spawn(move || drop(camera)).join().unwrap();
    assert!(is_stale(node.value()));
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn closing_the_camera_does_not_make_a_node_stale() -> PylonResult<()> {
    let camera = create_first_device()?;
    camera.open()?;
    let node = camera.node_map()?.integer_node("Width")?;

    camera.close()?;
    // pylon refuses to read the node of a closed camera.
    assert!(matches!(
        node.value(),
        Err(PylonError::ShimCallFailed { .. })
    ));
    Ok(())
}

/// The node need not exist in the chunk data, as it does not with an emulated
/// camera. pylon then reports an error for it, until the node is stale.
#[test]
#[ignore = "needs a shim and a camera"]
fn chunk_data_node_is_stale_if_its_grab_result_is_reused_or_dropped() -> PylonResult<()> {
    let camera = create_first_device()?;
    camera.open()?;
    camera.start_grabbing(&GrabOptions::default().count(2))?;
    let mut grab_result = GrabResult::new()?;
    let retrieve = |grab_result: &mut GrabResult| {
        camera.retrieve_result(5000, grab_result, TimeoutHandling::ThrowException)
    };
    let chunk_node = |grab_result: &GrabResult| {
        grab_result
            .chunk_data_node_map()?
            .integer_node("ChunkTimestamp")
    };

    retrieve(&mut grab_result)?;
    let first = chunk_node(&grab_result)?;
    assert!(!is_stale(first.value()));

    retrieve(&mut grab_result)?;
    assert!(is_stale(first.value()));
    let second = chunk_node(&grab_result)?;
    assert!(!is_stale(second.value()));

    drop(grab_result);
    assert!(is_stale(second.value()));
    Ok(())
}
