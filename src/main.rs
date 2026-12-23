//! Periscope binary entry point.

fn main() {
    let _ = periscope::settings::AppConfig::load();
    println!("periscope");
}
