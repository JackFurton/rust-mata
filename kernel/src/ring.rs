//! A fixed-capacity byte queue.

pub struct Ring<const N: usize> {
    bytes: [u8; N],
    head: usize,
    len: usize,
}

impl<const N: usize> Ring<N> {
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            head: 0,
            len: 0,
        }
    }

    pub fn free(&self) -> usize {
        N - self.len
    }

    pub fn front(&self) -> Option<u8> {
        (self.len > 0).then(|| self.bytes[self.head])
    }

    /// `false`, and the byte is dropped, if the queue is full.
    pub fn push(&mut self, byte: u8) -> bool {
        if self.len == N {
            return false;
        }
        self.bytes[(self.head + self.len) % N] = byte;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<u8> {
        let byte = self.front()?;
        self.head = (self.head + 1) % N;
        self.len -= 1;
        Some(byte)
    }
}
