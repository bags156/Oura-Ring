fn main() {
    let dir = "/tmp/dumpdemo"; let _ = std::fs::create_dir_all(dir);
    let db = format!("{dir}/oura.db"); let j = format!("{dir}/journal.db");
    ringcore::write_demo_data(db.clone(), 30, -6.0).unwrap();
    std::fs::write("/tmp/view.json", ringcore::app_view_json(db, j, -6.0, 60)).unwrap();
}
