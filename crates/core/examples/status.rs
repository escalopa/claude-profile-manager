//! Read-only: prints the detected install, profiles and running instances.
//! `cargo run -p cpm-core --example status`
fn main() -> cpm_core::Result<()> {
    let m = cpm_core::system()?;
    println!("home:    {}", m.home().display());
    println!("install: {:?}", m.install());
    for v in m.list()? {
        println!(
            "profile: {:<10} running={:?} data={}",
            v.slug(),
            v.running.iter().map(|i| i.pid).collect::<Vec<_>>(),
            v.data_dir.display()
        );
    }
    let s = m.status()?;
    println!("instances: {:?}", s.instances);
    println!("suspects:  {:?}", s.suspects);
    Ok(())
}
