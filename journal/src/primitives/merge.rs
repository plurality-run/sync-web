use super::support::*;
use crate::cache::{ResolvedNode, resolve_node_with};
use crate::*;

fn merge(persistor: &MemoryPersistor, left: Word, right: Word) -> Result<Word, &'static str> {
    enum Frame {
        Visit(Word, Word),
        Join(Word, Word, Word, (Word, Word), (Word, Word)),
    }
    fn digest(word: Word, node: &ResolvedNode) -> Word {
        match node {
            ResolvedNode::Branch((_, _, digest), _) | ResolvedNode::Stump(digest, _) => *digest,
            ResolvedNode::Leaf(..) => word,
        }
    }
    let mut work = vec![Frame::Visit(left, right)];
    let mut merged = HashMap::new();
    while let Some(frame) = work.pop() {
        match frame {
            Frame::Visit(a, b) => {
                if merged.contains_key(&(a, b)) {
                    continue;
                }
                if a == b {
                    merged.insert((a, b), a);
                    continue;
                }
                let lookup =
                    |word| resolve_node_with(persistor, word).ok_or("Unavailable merge node");
                if a == NULL || b == NULL {
                    let other = if a == NULL { b } else { a };
                    if !matches!(lookup(other)?, ResolvedNode::Stump(NULL, _)) {
                        return Err("Cannot merge different commitments");
                    }
                    merged.insert((a, b), NULL);
                    continue;
                }
                let (first, second) = (lookup(a)?, lookup(b)?);
                let commitment = digest(a, &first);
                if commitment != digest(b, &second) {
                    return Err("Cannot merge different commitments");
                }
                match (first, second) {
                    (ResolvedNode::Stump(..), _) => {
                        merged.insert((a, b), b);
                    }
                    (_, ResolvedNode::Stump(..)) => {
                        merged.insert((a, b), a);
                    }
                    (
                        ResolvedNode::Branch((al, ar, _), _),
                        ResolvedNode::Branch((bl, br, _), _),
                    ) => {
                        work.push(Frame::Join(a, b, commitment, (al, bl), (ar, br)));
                        work.push(Frame::Visit(ar, br));
                        work.push(Frame::Visit(al, bl));
                    }
                    _ => return Err("Cannot merge incompatible node material"),
                }
            }
            Frame::Join(a, b, commitment, left, right) => {
                let node = persistor
                    .branch_set(merged[&left], merged[&right], commitment)
                    .map_err(|_| "Could not construct merged node")?;
                merged.insert((a, b), node);
            }
        }
    }
    Ok(merged[&(left, right)])
}

pub(crate) fn primitive_s7_sync_merge() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            let persistor = session_persistor_for(sc);
            let read = |value, index| {
                if sync_is_node(value) {
                    Ok(sync_heap_read(s7::s7_c_object_value(value)))
                } else if s7::s7_is_byte_vector(value) {
                    let bytes = (0..s7::s7_vector_length(value))
                        .map(|i| s7::s7_byte_vector_ref(value, i))
                        .collect();
                    persistor
                        .leaf_set(bytes)
                        .map_err(|_| sync_error(sc, "Could not store merge leaf"))
                } else {
                    Err(s7::s7_wrong_type_arg_error(
                        sc,
                        c"sync-merge".as_ptr(),
                        index,
                        value,
                        c"a sync node or byte-vector".as_ptr(),
                    ))
                }
            };
            let left = match read(s7::s7_car(args), 1) {
                Ok(word) => word,
                Err(err) => return err,
            };
            let right = match read(s7::s7_cadr(args), 2) {
                Ok(word) => word,
                Err(err) => return err,
            };
            match merge(&persistor, left, right) {
                Ok(word) if word == left && s7::s7_is_byte_vector(s7::s7_car(args)) => {
                    s7::s7_car(args)
                }
                Ok(word) if word == right && s7::s7_is_byte_vector(s7::s7_cadr(args)) => {
                    s7::s7_cadr(args)
                }
                Ok(word) => s7::s7_make_c_object(sc, SYNC_NODE_TAG, sync_heap_make(word)),
                Err(message) => sync_error(sc, message),
            }
        }
    }
    Primitive::new(
        code,
        c"sync-merge",
        c"(sync-merge left right) union available material of equal commitments",
        2,
        0,
        false,
    )
}
