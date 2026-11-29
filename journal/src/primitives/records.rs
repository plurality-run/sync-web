use super::slice::trace_active;
#[cfg(not(feature = "wasm-kernel"))]
use crate::persistor::RootExpectation;
#[cfg(feature = "wasm-kernel")]
use super::host::*;
#[cfg(feature = "wasm-kernel")]
use super::support::*;
use crate::*;

pub(crate) fn primitive_s7_sync_record() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            let name = c"sync-record!";
            let allowed = SESSIONS.read().expect("session lock")
                .get(&(sc as usize)).is_some_and(|session| session.sync_let_boundaries.is_empty());
            if !allowed {
                return sync_error(sc, "sync-record! requires the host-local evaluator");
            }
            let record = match s7_word_arg(sc, s7::s7_car(args), name, 1) {
                Ok(word) => word,
                Err(error) => return error,
            };
            let rest = s7::s7_cdr(args);
            if s7::s7_is_null(sc, rest) {
                let node = match observe(sc, record) {
                    Ok(node) => node,
                    Err(error) => return error,
                };
                return s7::s7_make_c_object(sc, SYNC_NODE_TAG, sync_heap_make(node));
            }
            let node_arg = |obj, position| {
                if !sync_is_node(obj) {
                    return Err(s7::s7_wrong_type_arg_error(sc, name.as_ptr(), position, obj, c"a sync-node".as_ptr()));
                }
                let node = sync_heap_read(s7::s7_c_object_value(obj));
                Ok((node != NULL).then_some(node))
            };
            let value = match node_arg(s7::s7_car(rest), 2) {
                Ok(value) => value,
                Err(error) => return error,
            };
            let tail = s7::s7_cdr(rest);
            let expected = if s7::s7_is_null(sc, tail) {
                None
            } else {
                match node_arg(s7::s7_car(tail), 3) {
                    Ok(node) => Some(node),
                    Err(error) => return error,
                }
            };
            if record == NULL && value.is_none() {
                return sync_error(sc, "cannot delete the root record");
            }
            update(sc, record, value, expected)
        }
    }
    Primitive::new(code, c"sync-record!", c"(sync-record! id [value [expected]]) read or replace a retained record", 1, 2, false)
}

#[cfg(not(feature = "wasm-kernel"))]
unsafe fn observe(sc: *mut s7::s7_scheme, record: Word) -> Result<Word, s7::s7_pointer> {
    match PERSISTOR.root_pin(record) {
        Ok(Some((node, pin))) => {
            SESSIONS.write().expect("session lock").get_mut(&(sc as usize))
                .expect("active session").record_pins.push(pin);
            Ok(node)
        }
        Ok(None) => Ok(NULL),
        Err(error) => Err(unsafe { sync_error(sc, &error.0) }),
    }
}

#[cfg(feature = "wasm-kernel")]
unsafe fn observe(sc: *mut s7::s7_scheme, record: Word) -> Result<Word, s7::s7_pointer> {
    unsafe {
        let response = kernel_capability(sc, 8, &record, false);
        s7_word_arg(sc, response, c"sync-record!", 1)
    }
}

#[cfg(not(feature = "wasm-kernel"))]
unsafe fn update(sc: *mut s7::s7_scheme, record: Word, value: Option<Word>, expected: Option<Option<Word>>) -> s7::s7_pointer {
    if trace_active(sc) {
        return unsafe { sync_error(sc, "External operations are not allowed in sync-slice") };
    }
    mark_external_called(sc);
    match PERSISTOR.root_set(record, value, expected.map_or(RootExpectation::Any, RootExpectation::Exact), Some(&session_persistor_for(sc))) {
        Ok(result) => unsafe { s7::s7_make_boolean(sc, result) },
        Err(error) => unsafe { sync_error(sc, &error.0) },
    }
}

#[cfg(feature = "wasm-kernel")]
unsafe fn update(sc: *mut s7::s7_scheme, record: Word, value: Option<Word>, expected: Option<Option<Word>>) -> s7::s7_pointer {
    let mut request = vec![match expected { None => 0, Some(None) => 1, Some(Some(_)) => 2 }];
    request.extend(record);
    request.extend(value.unwrap_or(NULL));
    if let Some(Some(node)) = expected {
        request.extend(node);
    }
    if let Some(node) = value {
        request.extend(session_persistor_for(sc).encode_graph(node));
    }
    unsafe { kernel_capability(sc, 9, &request, true) }
}

#[cfg(not(feature = "wasm-kernel"))]
pub(crate) fn primitive_s7_sync_all() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, _args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            let mut list = s7::s7_list(sc, 0);

            for record in PERSISTOR.root_list().into_iter().rev() {
                list = s7::s7_cons(sc, word_to_s7_byte_vector(sc, &record), list)
            }

            list
        }
    }

    Primitive::new(
        code,
        c"sync-all",
        c"(sync-all) list all synchronic record IDs in ascending order",
        0,
        0,
        false,
    )
}

#[cfg(not(feature = "wasm-kernel"))]
pub(crate) fn primitive_s7_sync_call() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            if trace_active(sc) {
                return sync_error(sc, "External operations are not allowed in sync-slice");
            }
            mark_external_called(sc);

            let message_expr = s7::s7_car(args);
            let blocking = s7::s7_cadr(args);

            if !s7::s7_is_boolean(blocking) {
                return s7::s7_wrong_type_arg_error(
                    sc,
                    c"sync-call".as_ptr(),
                    2,
                    blocking,
                    c"a boolean".as_ptr(),
                );
            }

            let record = match s7::s7_is_null(sc, s7::s7_cddr(args)) {
                true => {
                    let session = SESSIONS.read().expect("Failed to acquire sessions lock");
                    session
                        .get(&(sc as usize))
                        .expect("Session number not found in sessions map")
                        .record
                }
                false => match s7_word_arg(sc, s7::s7_caddr(args), c"sync-call", 3) {
                    Ok(record) => record,
                    Err(error) => return error,
                },
            };

            match PERSISTOR.root_get(record) {
                Ok(_) => {
                    let message = obj2str(sc, message_expr);
                    let scenario = SESSIONS
                        .read()
                        .expect("Failed to acquire sessions lock")
                        .get(&(sc as usize))
                        .and_then(|session| session.scenario.clone());
                    if s7::s7_boolean(sc, blocking) {
                        let result = JOURNAL.evaluate_record_with_context(
                            record,
                            message.as_str(),
                            scenario,
                        );
                        let c_result = CString::new(format!("(quote {})", result))
                            .expect("Failed to create C string from journal evaluation result");
                        s7::s7_eval_c_string(sc, c_result.as_ptr())
                    } else {
                        if scenario.is_some() {
                            JOURNAL.evaluate_record_with_context(
                                record,
                                message.as_str(),
                                scenario,
                            );
                        } else {
                            tokio::spawn(async move {
                                JOURNAL.evaluate_record(record, message.as_str());
                            });
                        }
                        s7::s7_make_boolean(sc, true)
                    }
                }
                Err(_) => s7::s7_error(
                    sc,
                    s7::s7_make_symbol(sc, c"sync-web-error".as_ptr()),
                    s7::s7_list(
                        sc,
                        1,
                        s7::s7_make_string(sc, c"record ID does not exist".as_ptr()),
                    ),
                ),
            }
        }
    }

    Primitive::new(
        code,
        c"sync-call",
        c"(sync-call query blocking? id) query the provided record ID or self if ID not provided",
        2,
        1,
        false,
    )
}

#[cfg(feature = "wasm-kernel")]
pub(crate) fn primitive_s7_sync_all() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, _args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe { kernel_capability(sc, 3, &[], false) }
    }
    Primitive::new(
        code,
        c"sync-all",
        c"(sync-all) list all synchronic record IDs in ascending order",
        0,
        0,
        false,
    )
}
#[cfg(feature = "wasm-kernel")]
pub(crate) fn primitive_s7_sync_call() -> Primitive {
    unsafe extern "C" fn code(sc: *mut s7::s7_scheme, args: s7::s7_pointer) -> s7::s7_pointer {
        unsafe {
            let blocking = s7::s7_cadr(args);
            if !s7::s7_is_boolean(blocking) {
                return s7::s7_wrong_type_arg_error(
                    sc,
                    c"sync-call".as_ptr(),
                    2,
                    blocking,
                    c"a boolean".as_ptr(),
                );
            }
            let record = if s7::s7_is_null(sc, s7::s7_cddr(args)) {
                SESSIONS
                    .read()
                    .expect("sessions lock")
                    .get(&(sc as usize))
                    .expect("session")
                    .record
            } else {
                match s7_word_arg(sc, s7::s7_caddr(args), c"sync-call", 3) {
                    Ok(word) => word,
                    Err(error) => return error,
                }
            };
            let message = obj2str(sc, s7::s7_car(args));
            let is_blocking = s7::s7_boolean(sc, blocking);
            let mut request = vec![u8::from(is_blocking)];
            request.extend(record);
            request.extend(message.as_bytes());
            if !is_blocking {
                return kernel_capability(sc, 4, &request, true);
            }
            let response = match kernel_capability_bytes(sc, 4, &request, true) {
                Ok(response) => response,
                Err(error) => return error,
            };
            let Ok(output) = CString::new(response) else {
                return sync_error(sc, "native call returned invalid data");
            };
            s7::s7_eval_c_string(sc, output.as_ptr())
        }
    }
    Primitive::new(
        code,
        c"sync-call",
        c"(sync-call query blocking? id) query the provided record ID or self if ID not provided",
        2,
        1,
        false,
    )
}
