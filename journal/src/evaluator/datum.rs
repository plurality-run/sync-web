use super::*;

const TAG: i64 = 1;

pub(crate) unsafe fn is_datum(value: s7_pointer) -> bool {
    unsafe { s7_is_c_object(value) && s7_c_object_type(value) == TAG }
}

pub(crate) unsafe fn payload(value: s7_pointer) -> s7_pointer {
    unsafe { s7_c_object_value(value).cast() }
}

pub(crate) unsafe fn wrap(sc: *mut s7_scheme, list: s7_pointer) -> s7_pointer {
    unsafe { s7_make_c_object(sc, TAG, list.cast()) }
}

unsafe extern "C" fn make(sc: *mut s7_scheme, args: s7_pointer) -> s7_pointer {
    unsafe {
        let list = s7_car(args);
        if s7_is_proper_list(sc, list) {
            wrap(sc, list)
        } else {
            s7_wrong_type_arg_error(sc, c"sync-datum".as_ptr(), 1, list, c"a proper list".as_ptr())
        }
    }
}

unsafe extern "C" fn predicate(sc: *mut s7_scheme, args: s7_pointer) -> s7_pointer {
    unsafe { s7_make_boolean(sc, is_datum(s7_car(args))) }
}

unsafe extern "C" fn access(sc: *mut s7_scheme, args: s7_pointer) -> s7_pointer {
    unsafe {
        let value = s7_car(args);
        if is_datum(value) {
            payload(value)
        } else {
            s7_wrong_type_arg_error(sc, c"sync-datum->list".as_ptr(), 1, value, c"a sync-datum".as_ptr())
        }
    }
}

unsafe extern "C" fn mark(_sc: *mut s7_scheme, value: s7_pointer) -> s7_pointer {
    unsafe { s7_mark(payload(value)) };
    value
}

unsafe extern "C" fn equal(sc: *mut s7_scheme, args: s7_pointer) -> s7_pointer {
    unsafe {
        let other = s7_cadr(args);
        s7_make_boolean(sc, is_datum(other) && s7_is_equal(sc, payload(s7_car(args)), payload(other)))
    }
}

unsafe extern "C" fn print(sc: *mut s7_scheme, args: s7_pointer) -> s7_pointer {
    unsafe {
        let list = obj2str(sc, payload(s7_car(args)));
        let text = format!("#sync{list}");
        s7_make_string_with_length(sc, text.as_ptr().cast(), text.len() as i64)
    }
}

pub(super) unsafe fn install(sc: *mut s7_scheme, has_node: bool) {
    unsafe {
        if !has_node {
            s7_make_c_type(sc, c"unused-sync-node".as_ptr());
        }
        assert_eq!(s7_make_c_type(sc, c"sync-datum".as_ptr()), TAG);
        s7_c_type_set_gc_mark(sc, TAG, Some(mark));
        s7_c_type_set_is_equal(sc, TAG, Some(equal));
        s7_c_type_set_to_string(sc, TAG, Some(print));
        s7_define_function(sc, c"sync-datum".as_ptr(), Some(make), 1, 0, false,
            c"(sync-datum list) wrap a proper list".as_ptr());
        s7_define_function(sc, c"sync-datum?".as_ptr(), Some(predicate), 1, 0, false,
            c"(sync-datum? value) test for a native datum".as_ptr());
        s7_define_function(sc, c"sync-datum->list".as_ptr(), Some(access), 1, 0, false,
            c"(sync-datum->list datum) get the wrapped list".as_ptr());
        // The Scheme read procedure preserves the active reader's stack, including nested literals.
        s7_eval_c_string(sc, c"(set! *#readers* (cons (cons #\\s (let ((wrap sync-datum) (read read) (peek peek-char)) (lambda (token) (and (string=? token \"sync\") (eqv? (peek) #\\() (wrap (read)))))) *#readers*))".as_ptr());
    }
}
