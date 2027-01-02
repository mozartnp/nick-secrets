const ENTER: &[u8] = b"\x1b[?1049h";
const LEAVE: &[u8] = b"\x1b[?1049l";
const HIDE: &[u8] = b"\x1b[?25l";
const SHOW: &[u8] = b"\x1b[?25h\x1b[";

/// A visible cursor ends a frame only after both coordinates and the final H.
fn visible_end(bytes: &[u8]) -> Option<usize> {
    let mut rest = bytes.strip_prefix(SHOW)?;
    for separator in [b';', b'H'] {
        let digits = rest.iter().position(|b| !b.is_ascii_digit())?;
        if digits == 0 || rest[digits] != separator {
            return None;
        }
        rest = &rest[digits + 1..];
    }
    Some(bytes.len() - rest.len())
}

/// How many bytes of `out` make up whole frames: outside the alternate screen, all of them.
pub fn complete_len(out: &[u8]) -> usize {
    let mut end = None;
    for (i, byte) in out.iter().enumerate().rev() {
        if *byte != 0x1b {
            continue;
        }
        let tail = &out[i..];
        if tail.starts_with(LEAVE) {
            break;
        }
        if tail.starts_with(ENTER) {
            return end.unwrap_or(i + ENTER.len());
        }
        if end.is_none() {
            end = if tail.starts_with(HIDE) {
                Some(i + HIDE.len())
            } else {
                visible_end(tail).map(|len| i + len)
            };
        }
    }
    out.len()
}
