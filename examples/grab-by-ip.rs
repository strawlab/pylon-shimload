//! Grabs images from a GigE camera that is given by its IP address, over a network
//! that may be slow or lose packets, such as a VPN.

use anyhow::{Context, ensure};
use pylon_shimload::{GrabOptions, GrabResult, InstantCamera, TimeoutHandling};

const USAGE: &str = "usage: grab-by-ip IP [IMAGES] [MBIT_PER_S]";
/// In bytes, with the IP and UDP headers. Ethernet can take 1500, a VPN less.
const PACKET_SIZE: i64 = 1300;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let ip = args.next().context(USAGE)?.parse().context(USAGE)?;
    let images = args.next().map_or(Ok(10), |a| a.parse()).context(USAGE)?;
    let mbit_per_s = args.next().map_or(Ok(20.0), |a| a.parse()).context(USAGE)?;

    let camera = pylon_shimload::create_device_by_ip(ip)?;
    println!("Using device {}", camera.device_info()?.model_name()?);
    camera.open()?;

    // Leave the camera as it was, also after an error.
    let nodes = camera.node_map()?;
    let old_mode = nodes.enum_node("AcquisitionMode")?.value()?;
    let old_packet_size = nodes.integer_node("GevSCPSPacketSize")?.value()?;
    let old_gap = nodes.integer_node("GevSCPD")?.value()?;
    let result = grab(&camera, images, mbit_per_s);
    camera.stop_grabbing()?;
    nodes.enum_node("AcquisitionMode")?.set_value(&old_mode)?;
    nodes
        .integer_node("GevSCPSPacketSize")?
        .set_value(old_packet_size)?;
    nodes.integer_node("GevSCPD")?.set_value(old_gap)?;
    result
}

fn grab(camera: &InstantCamera, images: u32, mbit_per_s: f64) -> anyhow::Result<()> {
    let nodes = camera.node_map()?;
    nodes
        .integer_node("GevSCPSPacketSize")?
        .set_value(PACKET_SIZE)?;

    // A gap after each packet gives the wanted rate. Every camera has a longest gap,
    // so it may send faster than wanted.
    let ticks_per_s = nodes.integer_node("GevTimestampTickFrequency")?.value()? as f64;
    let mut gap = nodes.integer_node("GevSCPD")?;
    let wanted_gap = PACKET_SIZE as f64 * 8.0 / (mbit_per_s * 1e6) * ticks_per_s;
    gap.set_value((wanted_gap as i64).min(gap.max()?))?;

    // Take one image at a time. The camera can send lost packets again only until it
    // begins with the next image.
    nodes
        .enum_node("AcquisitionMode")?
        .set_value("SingleFrame")?;

    // Wait longer for packets, in ms. The defaults are for a fast network.
    let stream_nodes = camera.stream_grabber_node_map()?;
    stream_nodes.integer_node("PacketTimeout")?.set_value(200)?;
    stream_nodes
        .integer_node("FrameRetention")?
        .set_value(10_000)?;

    let mut grab_result = GrabResult::new()?;
    for i in 1..=images {
        camera.start_grabbing(&GrabOptions::default().count(1))?;
        let came = camera.retrieve_result(15_000, &mut grab_result, TimeoutHandling::Return)?;
        ensure!(
            came,
            "image {i} did not come in time, is the network too slow?"
        );
        ensure!(
            grab_result.grab_succeeded()?,
            "image {i}: {}",
            grab_result.error_description()?
        );
        let (width, height) = (grab_result.width()?, grab_result.height()?);
        println!(
            "Image {i}: {width}x{height}, first byte {}",
            grab_result.buffer()?[0]
        );
        camera.stop_grabbing()?;
    }
    Ok(())
}
