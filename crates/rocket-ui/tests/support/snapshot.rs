use serde_json::Value;

// A populated fixture without submodules. Status and stash
// each require one filter config read and one gitlink scan. The third config
// read is shared by the refresh guard and remote list.
pub const FULL: [&str; 14] = [
    "cat-file",
    "config",
    "config",
    "config",
    "for-each-ref",
    "ls-files",
    "ls-files",
    "rev-list",
    "rev-parse",
    "show-ref",
    "show-ref",
    "show-ref",
    "stash",
    "status",
];

pub fn records(log: &str) -> Vec<Value> {
    let rows: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(rows.iter().all(|r| r["dropped_before"] == 0));
    rows
}

/// Snapshot workers overlap. Compare the exact operations, including repeats,
/// independently of the order the workers started them.
pub fn commands<'a>(rows: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let mut commands: Vec<_> = rows
        .filter(|r| r["event"] == "git_start")
        .map(|r| r["operation"].as_str().unwrap().to_owned())
        .collect();
    commands.sort_unstable();
    commands
}
