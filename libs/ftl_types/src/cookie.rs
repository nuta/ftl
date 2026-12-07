use crate::error::ErrorCode;

const ERROR_SHIFT: u32 = usize::BITS - 8;
const ERROR_MASK: usize = 0x7f;

pub const COOKIE_MAX: usize = (1 << ERROR_SHIFT) - 1;

pub fn encode(cookie: usize, result: Result<(), ErrorCode>) -> usize {
    let code = match result {
        Ok(()) => 0,
        Err(err) => (-(err as isize)) as usize,
    };

    (code << ERROR_SHIFT) | cookie
}

pub fn decode(raw: usize) -> (usize, Result<(), ErrorCode>) {
    let cookie = raw & COOKIE_MAX;
    let code = (raw >> ERROR_SHIFT) & ERROR_MASK;
    if code == 0 {
        return (cookie, Ok(()));
    }

    let err = ErrorCode::from_usize((-(code as isize)) as usize);
    (cookie, Err(err))
}
