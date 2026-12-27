//! Gives the launcher its icon and its version details.

mod resources;

fn main() {
    println!("cargo:rerun-if-changed=resources.rs");
    resources::embed("scorpion.ico", "Scorpion AIO Launcher", "Scorpion AIO Launcher.exe");
}
