fn main() -> anyhow::Result<()> {
    println!("{}: {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    let shim = pylon_shimload::shim_info()?;
    println!("shim: {:?} (ABI v{})", shim.path, shim.abi_version);
    match &shim.build_info {
        Some(info) => println!("  {info}"),
        None => println!("  (this shim has no build info)"),
    }
    println!("{:?}", pylon_shimload::version()?);
    Ok(())
}
