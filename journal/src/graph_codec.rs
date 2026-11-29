//! Private per-node framing shared by the kernel and host.

use crate::{SIZE, Word};

const BRANCH: u8 = 1;
const LEAF: u8 = 2;
const STUMP: u8 = 3;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Node<'a> {
    Branch(Word, Word, Word),
    Leaf(&'a [u8]),
    Stump(Word),
}

#[cfg(any(feature = "wasm-kernel", test))]
pub(crate) fn encode(out: &mut Vec<u8>, word: Word, node: Node<'_>) {
    out.push(match node {
        Node::Branch(..) => BRANCH,
        Node::Leaf(_) => LEAF,
        Node::Stump(_) => STUMP,
    });
    out.extend(word);
    match node {
        Node::Branch(left, right, digest) => {
            out.extend(left);
            out.extend(right);
            out.extend(digest);
        }
        Node::Leaf(content) => {
            out.extend(
                u32::try_from(content.len())
                    .expect("leaf exceeds kernel response")
                    .to_be_bytes(),
            );
            out.extend(content);
        }
        Node::Stump(digest) => out.extend(digest),
    }
}

#[cfg(any(not(feature = "wasm-kernel"), test))]
pub(crate) fn decode<'a>(
    bytes: &'a [u8],
    offset: &mut usize,
) -> Result<(Word, Node<'a>), &'static str> {
    let kind = bytes[*offset];
    *offset += 1;
    let take_word = |offset: &mut usize| -> Result<Word, &'static str> {
        let end = offset.checked_add(SIZE).ok_or("graph overflow")?;
        let word = bytes
            .get(*offset..end)
            .ok_or("truncated graph")?
            .try_into()
            .map_err(|_| "word")?;
        *offset = end;
        Ok(word)
    };
    let word = take_word(offset)?;
    let node = match kind {
        BRANCH => Node::Branch(take_word(offset)?, take_word(offset)?, take_word(offset)?),
        LEAF => {
            let end = offset.checked_add(4).ok_or("graph overflow")?;
            let length = u32::from_be_bytes(
                bytes
                    .get(*offset..end)
                    .ok_or("leaf length")?
                    .try_into()
                    .unwrap(),
            ) as usize;
            *offset = end;
            let end = offset.checked_add(length).ok_or("leaf overflow")?;
            let content = bytes.get(*offset..end).ok_or("truncated leaf")?;
            *offset = end;
            Node::Leaf(content)
        }
        STUMP => Node::Stump(take_word(offset)?),
        _ => return Err("invalid graph node kind"),
    };
    Ok((word, node))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: Word = [0x11; 32];
    fn fixtures() -> [(Vec<u8>, Node<'static>); 3] {
        [
            (
                [&[1][..], &[0x11; 32], &[0x22; 32], &[0x33; 32], &[0x44; 32]].concat(),
                Node::Branch([0x22; 32], [0x33; 32], [0x44; 32]),
            ),
            (
                [&[2][..], &[0x11; 32], &[0, 0, 0, 3, 0, 0xff, 0x41]].concat(),
                Node::Leaf(&[0, 0xff, 0x41]),
            ),
            (
                [&[3][..], &[0x11; 32], &[0x55; 32]].concat(),
                Node::Stump([0x55; 32]),
            ),
        ]
    }

    #[test]
    fn encode_fixed_node_bytes() {
        for (bytes, node) in fixtures() {
            let mut out = Vec::new();
            encode(&mut out, WORD, node);
            assert_eq!(out, bytes);
        }
    }

    #[test]
    fn decode_fixed_node_bytes() {
        for (mut bytes, node) in fixtures() {
            let length = bytes.len();
            bytes.push(0xff);
            let mut offset = 0;
            assert_eq!(decode(&bytes, &mut offset), Ok((WORD, node)));
            assert_eq!(offset, length);
        }
    }

    #[test]
    fn decode_preserves_error_order() {
        assert_eq!(decode(&[0xff], &mut 0), Err("truncated graph"));
        assert_eq!(decode(&[0xff; 33], &mut 0), Err("invalid graph node kind"));
        let [(branch, _), (leaf, _), (stump, _)] = fixtures();
        assert_eq!(decode(&branch[..128], &mut 0), Err("truncated graph"));
        assert_eq!(decode(&leaf[..36], &mut 0), Err("leaf length"));
        assert_eq!(decode(&leaf[..39], &mut 0), Err("truncated leaf"));
        assert_eq!(decode(&stump[..64], &mut 0), Err("truncated graph"));
    }
}
