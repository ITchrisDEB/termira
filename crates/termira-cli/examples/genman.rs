fn main() {
    let dir = std::env::args().nth(1).expect("dir");
    std::fs::create_dir_all(&dir).unwrap();
    for (n, c) in termira_cli::man::pages() {
        std::fs::write(format!("{dir}/{n}"), c).unwrap();
    }
}
