//! Which names the code of a method uses: what it calls, makes, reads and changes. The instructions are those of
//! ECMA-335 partition III; only their lengths matter here, and the few that name something.

/// What an instruction does with what it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum How {
    Call,
    /// Makes an object, by its constructor.
    New,
    Read,
    Write,
    /// Takes the place of a field, to read or change it from elsewhere.
    Lend,
    /// A text that is written in the code.
    Text,
}

/// Each instruction that names something, with the number that says what.
pub fn uses(code: &[u8]) -> Vec<(How, u32)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&first) = code.get(at) {
        at += 1;
        let number = |at: usize| code.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let (how, length) = match first {
            0x28 | 0x6f => (Some(How::Call), 4),
            0x73 => (Some(How::New), 4),
            0x72 => (Some(How::Text), 4),
            0x7b | 0x7e => (Some(How::Read), 4),
            0x7c | 0x7f => (Some(How::Lend), 4),
            0x7d | 0x80 => (Some(How::Write), 4),
            0x0e..=0x13 | 0x1f | 0x2b..=0x37 | 0xde => (None, 1),
            0x20
            | 0x22
            | 0x27
            | 0x29
            | 0x38..=0x44
            | 0x70
            | 0x71
            | 0x74
            | 0x75
            | 0x79
            | 0x81
            | 0x8c
            | 0x8d
            | 0x8f
            | 0xa3..=0xa5
            | 0xc2
            | 0xc6
            | 0xd0
            | 0xdd => (None, 4),
            0x21 | 0x23 => (None, 8),
            // A jump table: how many, then as many places.
            0x45 => match number(at) {
                Some(n) => (None, (n as usize).min(code.len()).saturating_mul(4) + 4),
                None => break,
            },
            0xfe => {
                let Some(&second) = code.get(at) else { break };
                at += 1;
                match second {
                    // A method handed on to be called later.
                    0x06 | 0x07 => (Some(How::Call), 4),
                    0x09..=0x0e => (None, 2),
                    0x12 | 0x19 => (None, 1),
                    0x15 | 0x16 | 0x1c => (None, 4),
                    _ => (None, 0),
                }
            }
            _ => (None, 0),
        };
        if let Some(how) = how
            && let Some(token) = number(at)
        {
            out.push((how, token));
        }
        at = at.saturating_add(length);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_named_past_other_instructions() {
        // ldc.i4 with something that looks like a call in it, then stfld and call.
        let code = [0x20, 0x28, 0x28, 0x28, 0x28, 0x7d, 1, 0, 0, 4, 0x28, 2, 0, 0, 6, 0x45, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(uses(&code), [(How::Write, 0x0400_0001), (How::Call, 0x0600_0002)]);
    }
}
