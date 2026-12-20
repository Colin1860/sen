fn main() -> anyhow::Result<()> {
    println!("sen {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}
