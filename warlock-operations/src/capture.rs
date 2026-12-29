use std::io::{self, Write};

pub(crate) const MAX_CAPTURE: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Capture(Vec<u8>);

impl Capture {
    pub(crate) fn text(self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_CAPTURE {
            return Err(io::Error::other(
                "Warlock output exceeds the capture limit. Narrow the query.",
            ));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
