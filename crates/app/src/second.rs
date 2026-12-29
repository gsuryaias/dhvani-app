//! A second copy ends at once. Before it does, it says so to the first, which then shows its window: otherwise
//! opening Dhvani again would seem to do nothing. (Opening the same app again on a Mac does not even start a second
//! copy; the system tells the one that runs.)

use std::io;
use std::path::Path;

/// The first copy's: a thread that waits for a second one and calls `again` for each. It costs nothing until then.
#[cfg(unix)]
pub fn listen(support: &Path, again: impl Fn() + Send + 'static) -> io::Result<()> {
    let path = support.join("open");
    // One left by a copy that has ended: this one holds the lock.
    let _ = std::fs::remove_file(&path);
    let listener = std::os::unix::net::UnixListener::bind(&path)?;
    std::thread::Builder::new()
        .name("dhvani-second".into())
        .spawn(move || {
            // An error ends the thread: better silent than going round without rest.
            while listener.accept().is_ok() {
                again();
            }
        })?;
    Ok(())
}

/// The second copy's. That the first cannot be reached, for example because it is still starting, is no matter.
#[cfg(unix)]
pub fn ring(support: &Path) {
    drop(std::os::unix::net::UnixStream::connect(
        support.join("open"),
    ));
}

/// Windows has no such pipe in the standard library: there the two copies meet at a named event, which needs no
/// folder.
#[cfg(windows)]
pub fn listen(_support: &Path, again: impl Fn() + Send + 'static) -> io::Result<()> {
    dhvani_platform::windows::extras::on_second_copy(again).map_err(io::Error::other)
}

#[cfg(windows)]
pub fn ring(_support: &Path) {
    // Not reached means the first copy is still starting, which is no matter.
    dhvani_platform::windows::extras::ring_first_copy();
}

#[cfg(not(any(unix, windows)))]
pub fn listen(_support: &Path, _again: impl Fn() + Send + 'static) -> io::Result<()> {
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub fn ring(_support: &Path) {}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_second_copy_is_heard_every_time_and_one_alone_hears_nothing() {
        // Short: the path of a socket has little room.
        let folder = std::env::temp_dir().join(format!("dhv-2-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let (heard, listened) = mpsc::channel();
        ring(&folder);
        listen(&folder, move || {
            let _ = heard.send(());
        })
        .expect("listening");
        assert!(listened.recv_timeout(Duration::from_millis(100)).is_err());
        for _ in 0..3 {
            ring(&folder);
            listened
                .recv_timeout(Duration::from_secs(5))
                .expect("heard");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
