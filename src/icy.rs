// SPDX-License-Identifier: GPL-3.0-or-later
//! Song titles that internet radio servers mix into the audio bytes.

use std::io::{self, Read};

pub struct TitleReader<R> {
    inner: R,
    interval: Option<usize>,
    until_title: usize,
    title: Option<String>,
}

impl<R: Read> TitleReader<R> {
    pub fn new(inner: R, interval: Option<usize>) -> Self {
        let interval = interval.filter(|bytes| *bytes > 0);
        Self { inner, interval, until_title: interval.unwrap_or(0), title: None }
    }

    /// The newest title, once.
    pub fn take_title(&mut self) -> Option<String> {
        self.title.take()
    }
}

impl<R: Read> Read for TitleReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let Some(interval) = self.interval else { return self.inner.read(out) };
        if self.until_title == 0 {
            self.read_title()?;
            self.until_title = interval;
        }
        let wanted = out.len().min(self.until_title);
        let read = self.inner.read(&mut out[..wanted])?;
        self.until_title -= read;
        Ok(read)
    }
}

impl<R: Read> TitleReader<R> {
    /// A title block is a length byte, counted in 16 bytes, and that much text. Zero means the
    /// title has not changed.
    fn read_title(&mut self) -> io::Result<()> {
        let mut length = [0];
        self.inner.read_exact(&mut length)?;
        let mut text = vec![0; usize::from(length[0]) * 16];
        self.inner.read_exact(&mut text)?;
        let text = String::from_utf8_lossy(&text);
        if let Some((_, rest)) = text.split_once("StreamTitle='")
            && let Some((title, _)) = rest.split_once("';")
        {
            self.title = Some(title.to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
