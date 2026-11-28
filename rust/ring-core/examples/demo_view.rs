//! Write a 30-day demo database and dump the app's view-model JSON, for working on
//! the UI or the scores without a ring:
//!
//!     cargo run --release --example demo_view   # → /tmp/view.json
fn main() {
    let dir = std::env::temp_dir().join("ringcore-demo");
    let _ = std::fs::create_dir_all(&dir);
    let db = dir.join("oura.db").to_string_lossy().into_owned();
    let journal = dir.join("journal.db").to_string_lossy().into_owned();
    ringcore::write_demo_data(db.clone(), 30, -6.0).unwrap();
    let out = std::env::temp_dir().join("view.json");
    std::fs::write(&out, ringcore::app_view_json(db, journal, -6.0, 60)).unwrap();
    println!("{}", out.display());
}
