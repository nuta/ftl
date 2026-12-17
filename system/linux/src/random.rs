use crate::types::errno::Errno;
use crate::user::UserBufMut;

/// Fills the buffer with random bytes.
pub fn read(buf: &mut [u8]) -> Result<(), Errno> {
    ftl::random::read(buf)?;
    Ok(())
}

pub fn read_into(buf: &mut UserBufMut<'_>) -> Result<usize, Errno> {
    let mut chunk = [0; 256];
    let mut total = 0;
    while !buf.is_empty() {
        read(&mut chunk)?;
        total += buf.write(&chunk)?;
    }

    Ok(total)
}
