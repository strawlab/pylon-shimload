fn main() -> anyhow::Result<()> {
    println!("pylon-shimload: {}", pylon_shimload::CRATE_VERSION);
    let shim = pylon_shimload::shim_info()?;
    println!("shim: {:?} (ABI v{})", shim.path, shim.abi_version);
    println!("  {}", shim.build_info);
    println!("pylon: {}", pylon_shimload::version()?);
    Ok(())
}
