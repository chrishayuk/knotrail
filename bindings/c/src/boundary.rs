//! The only unsafe code: bytes in, bytes out, and the call to the host.
#![allow(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
use crate::requests;
use std::{ptr, slice};

/// Some bytes. Whoever wrote them owns them.
#[repr(C)]
pub struct Bytes {
    /// The first byte, or null if there are none.
    pub data: *mut u8,
    /// How many there are.
    pub length: usize,
}
impl Bytes {
    const NONE: Self = Self {
        data: ptr::null_mut(),
        length: 0,
    };
    fn give(bytes: Vec<u8>) -> Self {
        let length = bytes.len();
        let data = Box::into_raw(bytes.into_boxed_slice()).cast();
        Self { data, length }
    }
}
/// The host's function. It gets back the context that came with the call, and
/// a request that is valid until it returns. It writes where its reply is. The
/// host owns that memory and keeps it unchanged until the call that led here
/// returns or asks again. It must not unwind.
pub type Callback =
    unsafe extern "C" fn(context: u64, request: *const u8, length: usize, reply: *mut Bytes);

/// The host for as long as one call lasts.
#[derive(Clone, Copy)]
pub(crate) struct Host {
    callback: Callback,
    context: u64,
}
impl Host {
    /// Empty if the host gave no reply, and none if its length is impossible.
    pub fn ask(&self, request: &[u8]) -> Option<Vec<u8>> {
        let mut reply = Bytes::NONE;
        // SAFETY: only knotrail_call makes a host, from a function that its
        // caller promises to be a [`Callback`]. Before that call returns, the
        // session forgets it, or a panic has locked the session for good. The
        // reply is copied at once, on the same thread.
        unsafe {
            (self.callback)(self.context, request.as_ptr(), request.len(), &mut reply);
            copied(reply.data, reply.length)
        }
    }
}
/// None if nothing can be that long, as when a host gives a negative length.
///
/// # Safety
/// Unless data is null, that many bytes must be readable there, and nobody
/// may write to them meanwhile.
unsafe fn copied(data: *const u8, length: usize) -> Option<Vec<u8>> {
    if data.is_null() || length == 0 {
        return Some(vec![]);
    }
    if length > isize::MAX as usize {
        return None;
    }
    // SAFETY: not null, no longer than a slice may be, and the caller vouches
    // for the rest.
    Some(unsafe { slice::from_raw_parts(data, length) }.to_vec())
}
/// Answer one request. The reply is written to `reply` and belongs to the
/// caller, who gives it back with [`knotrail_free`]. No panic leaves this
/// function.
///
/// Any thread may call it. The callback is used only until it returns, and
/// only on the calling thread. It may be null for requests that run nothing.
/// Without a place for the reply, nothing is done.
///
/// # Safety
/// `request` must point to `length` readable bytes that nobody writes to
/// meanwhile. `callback` must be null or keep to [`Callback`]. `reply` must
/// be null or writable. What was there is overwritten and not freed.
#[no_mangle]
pub unsafe extern "C" fn knotrail_call(
    request: *const u8,
    length: usize,
    callback: Option<Callback>,
    context: u64,
    reply: *mut Bytes,
) {
    if reply.is_null() {
        return;
    }
    // SAFETY: the caller vouches for the request.
    let request = unsafe { copied(request, length) };
    let host = callback.map(|callback| Host { callback, context });
    let answer = Bytes::give(requests::answer(request.as_deref(), host));
    // SAFETY: the caller vouches that this can be written.
    unsafe { reply.write(answer) }
}
/// Free a reply of [`knotrail_call`] and leave it empty, so that a second time
/// does nothing.
///
/// # Safety
/// `reply` must be null or point to a reply that [`knotrail_call`] wrote, or to
/// an empty one, and there must be no other copy of it.
#[no_mangle]
pub unsafe extern "C" fn knotrail_free(reply: *mut Bytes) {
    if reply.is_null() {
        return;
    }
    // SAFETY: the caller vouches for the pointer. A reply that is not null came
    // from Box::into_raw with this length, and is taken out before it is freed.
    unsafe {
        let Bytes { data, length } = reply.replace(Bytes::NONE);
        if !data.is_null() {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(data, length)));
        }
    }
}
