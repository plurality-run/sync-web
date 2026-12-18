use super::*;

pub fn obj2str(sc: *mut s7_scheme, obj: *mut s7_cell) -> String {
    unsafe {
        let expr = s7_string(s7_object_to_string(sc, obj, false));
        let cstr = CStr::from_ptr(expr);
        let result = match cstr.to_str() {
            Ok(rust_str) => match s7_is_string(obj) {
                true => format!("\"{}\"", rust_str),
                false => format!("{}", rust_str.to_owned()),
            },
            Err(_) => format!("(error 'encoding-error \"Failed to encode string\")"),
        };
        result
    }
}

pub(super) fn read_one(sc: *mut s7_scheme, expression: impl AsRef<[u8]>) -> Result<s7_pointer, String> {
    let text = CString::new(expression.as_ref()).map_err(|_| "Scheme datum contains a null byte")?;
    unsafe {
        let port = s7_open_input_string(sc, text.as_ptr());
        let port_slot = s7_gc_protect(sc, port);
        let value = s7_read(sc, port);
        let value_slot = s7_gc_protect(sc, value);
        let tail = s7_read(sc, port);
        s7_close_input_port(sc, port);
        s7_gc_unprotect_at(sc, port_slot);
        s7_gc_unprotect_at(sc, value_slot);
        if value == s7_eof_object(sc) || value == s7_undefined(sc) || tail != s7_eof_object(sc) {
            return Err("Expected exactly one Scheme datum".into());
        }
        Ok(value)
    }
}

#[cfg(not(feature = "wasm-kernel"))]
pub(crate) fn parse_scheme_string(text: &str) -> Result<String, String> {
    let error = || "expected one Scheme string".to_string();
    let text = text.trim_ascii();
    let mut body = text.strip_prefix('"').ok_or_else(error)?.bytes();
    loop {
        match body.next() {
            Some(b'"') if body.len() == 0 => break,
            Some(b'"') | None => return Err(error()),
            Some(b'\\') => { body.next().ok_or_else(error)?; }
            Some(_) => {}
        }
    }
    unsafe {
        let sc = s7_init();
        suppress_error_output(sc);
        let result = read_one(sc, text).ok().filter(|&value| s7_is_string(value)).and_then(|value| {
            let bytes = std::slice::from_raw_parts(s7_string(value).cast::<u8>(), s7_string_length(value) as usize);
            std::str::from_utf8(bytes).ok().map(str::to_owned)
        });
        s7_free(sc);
        result.ok_or_else(error)
    }
}
