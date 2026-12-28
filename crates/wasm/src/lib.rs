//! Plain C functions for the browser: JSON text in, text out.
//!
//! The page calls [`alloc`], writes UTF-8 into the buffer, then calls one of
//! the others. Results start at the returned address, their length is in
//! [`result_len`], and they stay valid until the next call.

use auto_metro_map::{lay_out, svg, Map, Network, Options};
use std::cell::RefCell;

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    RESULT.with(|r| r.borrow().len())
}

/// Takes `{"network": …, "options": …}` and returns the map, or `{"error": "…"}`.
///
/// # Safety
/// `input` must come from [`alloc`] with the same `len`, and is freed here.
#[no_mangle]
pub unsafe extern "C" fn layout(input: *mut u8, len: usize) -> *const u8 {
    #[derive(serde::Deserialize)]
    struct Request {
        network: Network,
        #[serde(default)]
        options: Options,
    }
    let bytes = take(input, len);
    let run = || -> Result<Map, String> {
        let request: Request = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        lay_out(&request.network, &request.options).map_err(|e| e.to_string())
    };
    respond(match run() {
        Ok(map) => serde_json::to_vec(&map).unwrap_or_default(),
        Err(message) => serde_json::json!({ "error": message }).to_string().into_bytes(),
    })
}

/// Takes a map and returns SVG.
///
/// # Safety
/// `input` must come from [`alloc`] with the same `len`, and is freed here.
#[no_mangle]
pub unsafe extern "C" fn render(input: *mut u8, len: usize) -> *const u8 {
    let bytes = take(input, len);
    let map: Map = serde_json::from_slice(&bytes).unwrap_or_default();
    respond(svg::render(&map, &svg::Theme::default()).into_bytes())
}

unsafe fn take(input: *mut u8, len: usize) -> Vec<u8> {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(input, len)).into_vec()
}

fn respond(bytes: Vec<u8>) -> *const u8 {
    RESULT.with(|r| {
        *r.borrow_mut() = bytes;
        r.borrow().as_ptr()
    })
}
