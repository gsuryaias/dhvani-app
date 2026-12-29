//! Panic messages can quote what was being worked on, and here that is what was said. The default report prints
//! them, also for a panic that is caught afterwards.

use std::path::Path;

/// From now on a panic on any thread prints where it happened and not its message. Call it first in a program that
/// decodes speech. It replaces the panic report of the whole process, so a library never calls it by itself.
pub fn quiet_panics() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let at = info.location().map(|l| (l.file(), l.line()));
        eprintln!("{}", report(thread.name(), at));
    }));
}

/// The last two parts of the file's path: a dependency's full path holds the user's name.
fn report(thread: Option<&str>, at: Option<(&str, u32)>) -> String {
    let thread = thread.unwrap_or("unnamed");
    let Some((file, line)) = at else {
        return format!("panic on thread {thread}");
    };
    let mut parts: Vec<&str> = Path::new(file)
        .components()
        .rev()
        .take(2)
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    parts.reverse();
    format!("panic on thread {thread} at {}:{line}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::report;

    #[test]
    fn says_where_and_nothing_else() {
        // A made-up path under a home folder, as a dependency's would be.
        let file = "/somewhere/a-users-name/.cargo/registry/src/index/dep-1.0/src/lib.rs";
        assert_eq!(
            report(Some("dhvani-speech"), Some((file, 12))),
            "panic on thread dhvani-speech at src/lib.rs:12"
        );
        assert_eq!(report(None, None), "panic on thread unnamed");
    }
}
