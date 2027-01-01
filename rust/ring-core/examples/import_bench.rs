//! Time an import + calibration of a large synthetic Oura export:
//!     cargo run --release --example import_bench -- 1000
fn main() {
    let days: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let dir = std::env::temp_dir().join("ringcore-bench");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let zip = dir.join("export.zip").to_string_lossy().into_owned();
    let t = std::time::Instant::now();
    ringcore::write_demo_export(zip.clone(), days, 1, 0.0).unwrap();
    println!("wrote {days}-day export ({} KB) in {:?}", std::fs::metadata(&zip).unwrap().len() / 1024, t.elapsed());
    let journal = dir.join("journal.db").to_string_lossy().into_owned();
    let t = std::time::Instant::now();
    let rep = ringcore::oura_import(journal, dir.join("none.db").to_string_lossy().into_owned(), zip, 0.0).unwrap();
    println!("import + calibration in {:?} ({} bytes of report)", t.elapsed(), rep.len());
}
