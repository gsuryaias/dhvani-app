//! Logout, shutdown and `kill` send SIGTERM, which by default ends the process there and then. Text that is
//! only promised on the clipboard dies with it, so the app has to be told and end in its own way. And a process that
//! ends while it holds a key down leaves it down for every app, so what is held is let go first.

use std::io;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_signal, DispatchObject, DispatchQoS, DispatchQueue, DispatchSource,
    GlobalQueueIdentifier,
};

use super::held;

/// Calls `then` on the main thread, from its run loop, when SIGTERM comes, instead of the process ending.
/// A second SIGTERM ends it at once, even with the main thread stuck.
///
/// Call it once, early.
pub fn on_terminate(then: impl Fn() + Send + 'static) -> io::Result<()> {
    on_terminate_telling(then, |_| {})
}

/// [`on_terminate`], which also tells `after` how many held keys the second signal let go: for the check of that.
#[doc(hidden)]
pub fn on_terminate_telling(
    then: impl Fn() + Send + 'static,
    after: impl Fn(usize) + Send + 'static,
) -> io::Result<()> {
    watch(libc::SIGTERM, DispatchQueue::main(), move |_| {
        tracing::info!("asked to end");
        then();
    });
    // The second is counted on a queue of its own, which a stuck main thread does not hold up.
    let seen = AtomicUsize::new(0);
    watch(libc::SIGTERM, &aside(), move |times| {
        if seen.fetch_add(times, Ordering::SeqCst) + times >= 2 {
            end_as(libc::SIGTERM, &after);
        }
    });
    // After the watches, so that a signal in between ends the process as it always did and is not swallowed.
    outlive(libc::SIGTERM)
}

/// For the test tools: on SIGINT, on SIGHUP and, `with_sigterm`, on SIGTERM, lets go of every key that is held, tells
/// `after` how many there were, and ends as the signal would have. A tool that takes SIGTERM its own way, through
/// [`on_terminate`], asks without it.
///
/// Call it before the first key is pressed.
#[doc(hidden)]
pub fn let_go_when_told_to_end(
    with_sigterm: bool,
    after: impl Fn(usize) + Send + Sync + 'static,
) -> io::Result<()> {
    let after = Arc::new(after);
    let term = with_sigterm.then_some(libc::SIGTERM);
    for signal in [libc::SIGINT, libc::SIGHUP].into_iter().chain(term) {
        let after = after.clone();
        watch(signal, &aside(), move |_| {
            end_as(signal, |count| after(count))
        });
        outlive(signal)?;
    }
    Ok(())
}

/// Lets go of what is held, and ends the process by `signal`.
fn end_as(signal: libc::c_int, after: impl FnOnce(usize)) {
    let count = held::let_go_of_all();
    held::settle();
    after(count);
    // SAFETY: signal(2) and kill(2): the default action of these signals is to end the process, and the signal goes
    // to this process alone. Sent to the process, not raised: a queue's own thread may have it blocked.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::kill(libc::getpid(), signal);
    }
}

fn aside() -> dispatch2::DispatchRetained<DispatchQueue> {
    DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInitiated,
    ))
}

/// Nothing is done in signal context. This is here only so that the signal does not end the process: unlike
/// ignoring it, a handler is not passed on to programs started from here.
extern "C" fn nothing(_: libc::c_int) {}

/// From now on `signal` does nothing but be seen by the watches.
fn outlive(signal: libc::c_int) -> io::Result<()> {
    // SAFETY: sigaction(2). The structure is zeroed, which is a valid value of it, and its mask emptied; the
    // handler does nothing, so it is safe in signal context; no old action is asked for.
    let done = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = nothing as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(signal, &action, ptr::null_mut())
    };
    match done {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// A dispatch source that runs `handler` on `queue`, with how many times the signal came since the last run.
fn watch(signal: libc::c_int, queue: &DispatchQueue, handler: impl Fn(usize) + Send + 'static) {
    let kind = ptr::addr_of!(_dispatch_source_type_signal).cast_mut();
    // SAFETY: dispatch/source.h: a signal source takes the signal number as its handle and no mask. The type is
    // the constant libdispatch exports for it, which it only reads.
    let source =
        unsafe { DispatchSource::new(kind, signal.unsigned_abs() as usize, 0, Some(queue)) };
    // It watches for as long as the process lives: releasing it would end that.
    let source: &'static DispatchSource = Box::leak(Box::new(source));
    let block = RcBlock::new(move || handler(source.data()));
    // SAFETY: the block is valid, and dispatch_source_set_event_handler copies it. It runs on `queue` only, one run
    // at a time, and what it holds is Send.
    unsafe { source.set_event_handler_with_block(RcBlock::as_ptr(&block)) };
    source.activate();
}
