use super::digest;

/// Every line up to three blocks long, each byte changed in turn, the
/// line one byte shorter and the line with its halves swapped: no two
/// digests alike, whatever part of the line (a few bytes, a word, two
/// words, a block, the middle, the last block over the one before) the
/// byte is read in, and whatever the order of its parts.
#[test]
fn a_digest_tells_apart_lines_that_differ_in_one_byte_or_in_length() {
    let line: Vec<u8> = (b'a'..=b'z').cycle().take(48).collect();
    for len in 2..=line.len() {
        let text = &line[..len];
        let swapped = [&text[len / 2..], &text[..len / 2]].concat();
        let mut seen = vec![digest(text), digest(&text[..len - 1])];
        seen.push(digest(&swapped));
        for at in 0..len {
            let mut changed = text.to_vec();
            changed[at] ^= 0x20;
            seen.push(digest(&changed));
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), len + 3, "{len}");
    }
}
