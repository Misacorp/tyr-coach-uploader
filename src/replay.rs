//! Reads just enough of a recording to know it is one, and that it is complete.

pub const BYTE_LIMIT: u64 = 64 * 1024 * 1024;
const MAGIC: u32 = 0x1ca2_e27f;

#[derive(Debug, PartialEq)]
pub enum State {
    Done,
    /// The game still writes it.
    Live,
    /// Not a recording.
    Other,
}

pub fn state(bytes: &[u8]) -> State {
    match live(bytes) {
        Some(0) => State::Done,
        Some(1) => State::Live,
        _ => State::Other,
    }
}

fn live(bytes: &[u8]) -> Option<u32> {
    let u32_at = |at: usize| {
        let part = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(part.try_into().ok()?))
    };
    // Version 7 added the time of the match and the fields around it.
    if u32_at(0)? != MAGIC || u32_at(4)? < 7 {
        return None;
    }
    let versions = u32_at(8).filter(|&count| count <= 1000)? as usize;
    // Length, network version and changelist come before the name.
    let name = 12 + 20 * versions + 12;
    // The name is text with its length first. Negative means two bytes each.
    let length = u32_at(name)?.cast_signed();
    let units = length.unsigned_abs() as usize;
    if units > 4096 {
        return None;
    }
    u32_at(name + 4 + if length < 0 { 2 * units } else { units })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(version: u32, name: i32, text: usize, live: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [MAGIC, version, 1] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 20 + 12]);
        bytes.extend(name.to_le_bytes());
        bytes.extend(vec![b'a'; text]);
        bytes.extend(live.to_le_bytes());
        bytes
    }

    #[test]
    fn knows_complete_and_unfinished_recordings() {
        assert_eq!(state(&header(7, 5, 5, 0)), State::Done);
        assert_eq!(state(&header(7, -5, 10, 0)), State::Done);
        assert_eq!(state(&header(8, 5, 5, 1)), State::Live);
    }

    #[test]
    fn refuses_everything_else() {
        assert_eq!(state(b"not a recording"), State::Other);
        assert_eq!(state(&header(6, 5, 5, 0)), State::Other);
        assert_eq!(state(&header(7, 5, 5, 2)), State::Other);
        assert_eq!(state(&header(7, i32::MIN, 0, 0)), State::Other);
        assert_eq!(state(&header(7, i32::MAX, 0, 0)), State::Other);
        let whole = header(7, 5, 5, 0);
        for size in 0..whole.len() {
            assert_eq!(state(&whole[..size]), State::Other);
        }
    }
}
