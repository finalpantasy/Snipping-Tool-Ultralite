use snipping_tool_ul::pin::remove_stale_pin_files;

struct Folder(std::path::PathBuf);
impl Folder {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ul-pin-sweep-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn sweep_removes_pin_files_of_dead_processes_only() {
    let dir = Folder::new("dead");
    let own = std::process::id();
    let dead = dir.0.join("snipping_tool_ul_pin_99999_1700000000000_0.png");
    let live = dir.0.join("snipping_tool_ul_pin_88888_1700000000000_3.png");
    let mine = dir
        .0
        .join(format!("snipping_tool_ul_pin_{own}_1700000000000_1.png"));
    let unrelated = dir.0.join("holiday.png");
    let lookalike = dir.0.join("snipping_tool_ul_pin_77777_notes.png");
    let other_ext = dir.0.join("snipping_tool_ul_pin_99999_1700000000000_1.txt");
    for path in [&dead, &live, &mine, &unrelated, &lookalike, &other_ext] {
        std::fs::write(path, b"x").unwrap();
    }
    // Every id except 88888 is reported dead, own id included.
    remove_stale_pin_files(&dir.0, |pid| pid == 88888);
    assert!(!dead.exists(), "dead process's pin file must go");
    assert!(live.exists(), "a running instance's pin file must stay");
    assert!(mine.exists(), "this process's pin file must stay");
    assert!(unrelated.exists());
    assert!(lookalike.exists());
    assert!(other_ext.exists());
}

#[test]
fn sweep_of_a_missing_folder_is_a_no_op() {
    let dir = Folder::new("missing");
    remove_stale_pin_files(&dir.0.join("nope"), |_| false);
}
