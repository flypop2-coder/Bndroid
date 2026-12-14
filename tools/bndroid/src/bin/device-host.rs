//! Single-AVD supervisor for the host launcher. No network listener or
//! unsolicited ADB connection. The parent holds the private request pipe.
#![forbid(unsafe_code)]
use anyhow::{Result, bail};
use bndroid_tools::avd::{self, Sdk};

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd] if cmd == "discover" => println!("{}", serde_json::to_string(&Sdk::discover()?)?),
        [cmd] if cmd == "serve" => avd::serve()?,
        _ => bail!("device-host discover | serve"),
    }
    Ok(())
}
