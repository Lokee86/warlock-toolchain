/// Conservative lexical estimate for LotusScript and unrecognized extensions.
pub(super) fn estimate(source: &str, ext: &str) -> usize {
    let lotus = matches!(ext.to_ascii_lowercase().as_str(), "ls" | "lss");
    let mut rest = source.as_bytes();
    let mut score = 1;
    while let Some((&first, tail)) = rest.split_first() {
        rest = match first {
            b'\'' if lotus => skip_line(tail),
            b'/' if !lotus && tail.starts_with(b"/") => skip_line(tail),
            b'/' if !lotus && tail.starts_with(b"*") => tail[1..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(&[][..], |n| &tail[n + 3..]),
            b'"' | b'\'' | b'`' => skip_string(tail, first, lotus),
            _ if first.is_ascii_alphabetic() || first == b'_' => {
                let (extra, tail) = word(rest, lotus);
                score += extra;
                tail
            }
            _ => {
                let (extra, skip) = operator(rest, lotus);
                score += extra;
                &tail[skip..]
            }
        };
    }
    score
}

fn word(rest: &[u8], lotus: bool) -> (usize, &[u8]) {
    let len = rest
        .iter()
        .take_while(|&&c| c.is_ascii_alphanumeric() || c == b'_')
        .count();
    if lotus && rest[..len].eq_ignore_ascii_case(b"end") {
        // The If in End If closes an existing branch.
        let tail = rest[len..].trim_ascii_start();
        let stop = tail.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        return (0, &tail[stop..]);
    }
    (usize::from(keyword(&rest[..len], lotus)), &rest[len..])
}

fn operator(rest: &[u8], lotus: bool) -> (usize, usize) {
    if lotus {
        return (0, 0);
    }
    match rest {
        [b'?', b'?' | b'.', ..] => (0, 1),
        [b'?', ..] => (1, 0),
        [b'&', b'&', ..] | [b'|', b'|', ..] => (1, 1),
        _ => (0, 0),
    }
}

fn keyword(word: &[u8], lotus: bool) -> bool {
    if lotus {
        matches!(
            &*word.to_ascii_lowercase(),
            b"if" | b"elseif" | b"for" | b"while" | b"case" | b"and" | b"or"
        )
    } else {
        matches!(word, b"if" | b"for" | b"while" | b"case" | b"catch")
    }
}

fn skip_line(bytes: &[u8]) -> &[u8] {
    bytes
        .iter()
        .position(|&b| b == b'\n')
        .map_or(&[], |n| &bytes[n + 1..])
}

fn skip_string(mut bytes: &[u8], quote: u8, lotus: bool) -> &[u8] {
    while let Some((&first, tail)) = bytes.split_first() {
        if first == quote {
            return tail;
        }
        bytes = if !lotus && first == b'\\' && quote != b'`' {
            tail.get(1..).unwrap_or_default()
        } else {
            tail
        };
    }
    bytes
}
