//! Standard output buffered the way C's stdio buffers it, so that when
//! both streams go to one file or pipe (the mirror's logs) the lines come
//! in the same order as reprepro's: stdout fully buffered unless it is a
//! terminal, flushed when the buffer fills and at exit; stderr unbuffered.

use std::io::{IsTerminal, Write};
use std::sync::Mutex;

/// glibc's buffer for files and pipes (st_blksize).
const BUFFER: usize = 4096;

static OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Write `text` to standard output.
pub fn write(text: &str) {
    let mut stdout = std::io::stdout();
    if stdout.is_terminal() {
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
        return;
    }
    let mut buf = OUT.lock().unwrap_or_else(|e| e.into_inner());
    if buf.len() + text.len() > BUFFER {
        let _ = stdout.write_all(&buf);
        let _ = stdout.flush();
        buf.clear();
    }
    if text.len() >= BUFFER {
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    } else {
        buf.extend_from_slice(text.as_bytes());
    }
}

/// Write what is still buffered; call before exiting.
pub fn flush() {
    let mut buf = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(&buf);
    let _ = stdout.flush();
    buf.clear();
}

/// `print!` through the buffer.
#[macro_export]
macro_rules! out {
    ($($t:tt)*) => { $crate::out::write(&format!($($t)*)) };
}

/// `println!` through the buffer.
#[macro_export]
macro_rules! outln {
    () => { $crate::out::write("\n") };
    ($($t:tt)*) => { $crate::out::write(&format!("{}\n", format!($($t)*))) };
}
