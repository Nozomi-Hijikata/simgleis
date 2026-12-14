//! USB HID usages for the US ANSI keyboard. 50 is the non-US key.
pub fn key(ch: u8) -> (u32, bool) {
    for (shift, row) in [
        b"abcdefghijklmnopqrstuvwxyz1234567890",
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()",
    ]
    .iter()
    .enumerate()
    {
        if let Some(index) = row.iter().position(|&x| x == ch) {
            return (4 + index as u32, shift == 1);
        }
    }
    if ch == b' ' {
        return (44, false);
    }
    for (shift, row) in [br#"-=[]\;'`,./"#, br#"_+{}|:"~<>?"#].iter().enumerate() {
        if let Some(index) = row.iter().position(|&x| x == ch) {
            return (
                [45, 46, 47, 48, 49, 51, 52, 53, 54, 55, 56][index],
                shift == 1,
            );
        }
    }
    unreachable!("validated printable ASCII")
}
#[test]
fn unique_printable_keys() {
    let keys: std::collections::HashSet<_> = (32..=126).map(key).collect();
    assert_eq!(keys.len(), 95);
    assert_eq!(key(b'A'), (4, true));
    assert_eq!(key(b'0'), (39, false));
}
