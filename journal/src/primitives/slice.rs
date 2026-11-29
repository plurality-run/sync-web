use crate::cache::{ResolvedNode, resolve_node_with};
use crate::evaluator::{self as s7, Primitive};
use crate::persistor::{MemoryPersistor, Persistor};
use crate::{
    NULL, SIZE, SYNC_NODE_TAG, Word, session_persistor_for, sync_heap_make, sync_heap_read,
    sync_is_node,
};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::CString;

#[derive(Default)]
struct TracedEdges {
    left: Option<Word>,
    right: Option<Word>,
}

#[derive(Default)]
struct SliceTrace {
    edges: HashMap<Word, TracedEdges>,
    caught_error: bool,
}

thread_local! {
    static SLICE_TRACES: RefCell<HashMap<usize, Vec<SliceTrace>>> =
        RefCell::new(HashMap::new());
}

pub(super) fn trace_pair(sc: *mut s7::s7_scheme, node: Word, left: Word, right: Word) {
    SLICE_TRACES.with(|traces| {
        if let Some(trace) = traces
            .borrow_mut()
            .get_mut(&(sc as usize))
            .and_then(|stack| stack.last_mut())
        {
            let edges = trace.edges.entry(node).or_default();
            edges.left = Some(left);
            edges.right = Some(right);
        }
    });
}

pub(super) fn trace_child(sc: *mut s7::s7_scheme, node: Word, child: Word, left: bool) {
    SLICE_TRACES.with(|traces| {
        if let Some(trace) = traces
            .borrow_mut()
            .get_mut(&(sc as usize))
            .and_then(|stack| stack.last_mut())
        {
            let edges = trace.edges.entry(node).or_default();
            if left {
                edges.left = Some(child);
            } else {
                edges.right = Some(child);
            }
        }
    });
}

// Each active slice trace also marks a read-only query scope.
pub(super) fn trace_active(sc: *mut s7::s7_scheme) -> bool {
    SLICE_TRACES.with(|traces| {
        traces
            .borrow()
            .get(&(sc as usize))
            .is_some_and(|stack| !stack.is_empty())
    })
}

fn trace_start(sc: *mut s7::s7_scheme) {
    SLICE_TRACES.with(|traces| {
        traces
            .borrow_mut()
            .entry(sc as usize)
            .or_default()
            .push(SliceTrace::default());
    });
}

fn trace_finish(sc: *mut s7::s7_scheme) -> SliceTrace {
    SLICE_TRACES.with(|traces| {
        let mut traces = traces.borrow_mut();
        let stack = traces
            .get_mut(&(sc as usize))
            .expect("Slice trace stack is empty");
        let trace = stack.pop().expect("Slice trace stack is empty");
        if stack.is_empty() {
            traces.remove(&(sc as usize));
        }
        trace
    })
}

fn node_digest(persistor: &MemoryPersistor, word: Word) -> Result<Word, String> {
    if word == NULL {
        return Ok(NULL);
    }
    match resolve_node_with(persistor, word) {
        Some(ResolvedNode::Branch((_, _, digest), _)) => Ok(digest),
        Some(ResolvedNode::Leaf(_, _)) => Ok(word),
        Some(ResolvedNode::Stump(digest, _)) => Ok(digest),
        None => Err("Serialization contains an unavailable node".to_string()),
    }
}

fn make_branch(persistor: &MemoryPersistor, left: Word, right: Word) -> Result<Word, String> {
    let left_digest = node_digest(persistor, left)?;
    let right_digest = node_digest(persistor, right)?;
    let mut joined = [0_u8; SIZE * 2];
    joined[..SIZE].copy_from_slice(&left_digest);
    joined[SIZE..].copy_from_slice(&right_digest);
    persistor
        .branch_set(left, right, Word::from(Sha256::digest(joined)))
        .map_err(|_| "Serialization could not construct a pair".to_string())
}

fn cut_node(persistor: &MemoryPersistor, word: Word) -> Result<Word, String> {
    persistor
        .stump_set(node_digest(persistor, word)?)
        .map_err(|_| "Serialization could not construct a stub".to_string())
}

fn partial_tree(
    persistor: &MemoryPersistor,
    trace: &SliceTrace,
    root: Word,
) -> Result<Word, String> {
    if !matches!(
        resolve_node_with(persistor, root),
        Some(ResolvedNode::Branch(_, _))
    ) {
        return Ok(root);
    }

    let mut partial = HashMap::new();
    let mut scheduled = HashSet::new();
    let mut stack = vec![(root, false)];
    while let Some((word, expanded)) = stack.pop() {
        if partial.contains_key(&word) {
            continue;
        }
        let (left, right) = match resolve_node_with(persistor, word) {
            Some(ResolvedNode::Branch((left, right, _), _)) => (left, right),
            Some(_) if word != root => {
                partial.insert(word, word);
                continue;
            }
            _ => return Err("Serialization query referenced an unavailable node".to_string()),
        };
        let edges = trace.edges.get(&word);
        if !expanded {
            if !scheduled.insert(word) {
                continue;
            }
            stack.push((word, true));
            for child in [
                edges.and_then(|edges| edges.right),
                edges.and_then(|edges| edges.left),
            ]
            .into_iter()
            .flatten()
            {
                if child != NULL
                    && matches!(
                        resolve_node_with(persistor, child),
                        Some(ResolvedNode::Branch(_, _))
                    )
                    && !partial.contains_key(&child)
                {
                    stack.push((child, false));
                }
            }
            continue;
        }

        let partial_child = |original: Word, traced: Option<Word>| -> Result<Word, String> {
            match traced {
                None => cut_node(persistor, original),
                Some(child) if child == NULL => Ok(NULL),
                Some(child) => match resolve_node_with(persistor, child) {
                    Some(ResolvedNode::Branch(_, _)) => {
                        partial.get(&child).copied().ok_or_else(|| {
                            "Serialization query contains a cyclic node graph".to_string()
                        })
                    }
                    Some(ResolvedNode::Leaf(_, _) | ResolvedNode::Stump(_, _)) => Ok(child),
                    None => Err("Serialization query referenced an unavailable node".to_string()),
                },
            }
        };
        let left = partial_child(left, edges.and_then(|edges| edges.left))?;
        let right = partial_child(right, edges.and_then(|edges| edges.right))?;
        partial.insert(word, make_branch(persistor, left, right)?);
    }
    partial
        .remove(&root)
        .ok_or_else(|| "Serialization could not construct the partial tree".to_string())
}

unsafe fn byte_vector(sc: *mut s7::s7_scheme, bytes: &[u8]) -> s7::s7_pointer {
    unsafe {
        let value = s7::s7_make_byte_vector(sc, bytes.len() as s7::s7_int, 1, std::ptr::null_mut());
        for (index, byte) in bytes.iter().enumerate() {
            s7::s7_byte_vector_set(value, index as s7::s7_int, *byte);
        }
        value
    }
}

// Preserve the existing Scheme error tag and messages from the original trace builder.
unsafe fn slice_error(sc: *mut s7::s7_scheme, message: &str) -> s7::s7_pointer {
    unsafe {
        let message =
            CString::new(message).unwrap_or_else(|_| CString::new("Serialization error").unwrap());
        s7::s7_error(
            sc,
            s7::s7_make_symbol(sc, c"serialization-error".as_ptr()),
            s7::s7_list(sc, 1, s7::s7_make_string(sc, message.as_ptr())),
        )
    }
}

pub(super) fn primitive_s7_sync_slice() -> Primitive {
    unsafe extern "C" fn catch_error(
        sc: *mut s7::s7_scheme,
        args: s7::s7_pointer,
    ) -> s7::s7_pointer {
        SLICE_TRACES.with(|traces| {
            traces
                .borrow_mut()
                .get_mut(&(sc as usize))
                .unwrap()
                .last_mut()
                .unwrap()
                .caught_error = true;
        });
        args
    }

    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            let node = s7::s7_car(args);
            let query = s7::s7_cadr(args);
            if !sync_is_node(node) {
                return s7::s7_wrong_type_arg_error(
                    sc,
                    c"sync-slice".as_ptr(),
                    1,
                    node,
                    c"a sync node".as_ptr(),
                );
            }
            if !s7::s7_is_procedure(query) {
                return s7::s7_wrong_type_arg_error(
                    sc,
                    c"sync-slice".as_ptr(),
                    2,
                    query,
                    c"a procedure".as_ptr(),
                );
            }
            let word = sync_heap_read(s7::s7_c_object_value(node));
            let env = s7::s7_gc_protect_via_stack(
                sc,
                s7::s7_sublet(sc, s7::s7_rootlet(sc), s7::s7_nil(sc)),
            );
            for (name, value) in [(c"%query", query), (c"%node", node)] {
                s7::s7_varlet(sc, env, s7::s7_make_symbol(sc, name.as_ptr()), value);
            }
            let handler = s7::s7_gc_protect_via_stack(
                sc,
                s7::s7_make_function(
                    sc,
                    c"slice-catch".as_ptr(),
                    Some(catch_error),
                    0,
                    0,
                    true,
                    c"".as_ptr(),
                ),
            );
            s7::s7_varlet(sc, env, s7::s7_make_symbol(sc, c"%catch".as_ptr()), handler);
            trace_start(sc);
            let result = s7::s7_gc_protect_via_stack(
                sc,
                s7::s7_eval_c_string_with_environment(
                    sc,
                    c"(catch #t (lambda () (%query %node)) %catch)".as_ptr(),
                    env,
                ),
            );
            let trace = trace_finish(sc);
            if trace.caught_error {
                return s7::s7_error(sc, s7::s7_car(result), s7::s7_cadr(result));
            }
            let persistor = session_persistor_for(sc);
            let partial = match partial_tree(&persistor, &trace, word) {
                Ok(partial) => partial,
                Err(message) => return slice_error(sc, &message),
            };
            let slice = word_to_s7(sc, &persistor, partial);
            s7::s7_list(sc, 2, slice, result)
        }
    }
    Primitive::new(
        code,
        c"sync-slice",
        c"(sync-slice node query) return the selected node and query result",
        2,
        0,
        false,
    )
}

unsafe fn word_to_s7(
    sc: *mut s7::s7_scheme,
    persistor: &MemoryPersistor,
    word: Word,
) -> s7::s7_pointer {
    unsafe {
        if word == NULL {
            return s7::s7_make_c_object(sc, SYNC_NODE_TAG, sync_heap_make(NULL));
        }
        match resolve_node_with(persistor, word) {
            Some(ResolvedNode::Leaf(content, _)) => byte_vector(sc, &content),
            _ => s7::s7_make_c_object(sc, SYNC_NODE_TAG, sync_heap_make(word)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_traces_are_isolated_and_cleaned_up() {
        let sc = std::ptr::dangling_mut::<s7::s7_scheme>();
        let outer = [1; SIZE];
        let inner = [2; SIZE];
        trace_start(sc);
        trace_pair(sc, outer, [3; SIZE], [4; SIZE]);
        trace_start(sc);
        trace_child(sc, inner, [5; SIZE], true);

        let nested = trace_finish(sc);
        assert!(nested.edges.contains_key(&inner));
        assert!(!nested.edges.contains_key(&outer));
        assert!(trace_active(sc));

        let enclosing = trace_finish(sc);
        assert!(enclosing.edges.contains_key(&outer));
        assert!(!enclosing.edges.contains_key(&inner));
        assert!(!trace_active(sc));
    }
}
