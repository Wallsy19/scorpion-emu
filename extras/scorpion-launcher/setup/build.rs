//! Gives the setup its icon and its version details.

#[path = "../resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=../resources.rs");
    println!("cargo:rerun-if-changed=../target/release/scorpion-launcher.exe");
    resources::embed("../scorpion.ico", "Scorpion AIO Launcher Setup", "Scorpion.AIO.Launcher.Setup.exe");
}
