//! Minimal Rust bindings over the C adapter for `ParOMapBinding`.

use std::os::raw::c_void;

/// 16-byte fixed-size key, layout-compatible with the C++ `Key16`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Key16 {
    pub bytes: [u8; 16],
}

#[repr(C)]
struct RawBinding {
    _private: [u8; 0],
}

extern "C" {
    fn par_omap_binding_new() -> *mut RawBinding;
    fn par_omap_binding_free(b: *mut RawBinding);
    fn par_omap_binding_init_empty(b: *mut RawBinding, size: u32, cores: u32);
    fn par_omap_binding_insert_batch(
        b: *mut RawBinding,
        n: u32,
        keys: *const Key16,
        vals: *const u64,
        flags: *mut bool,
    );
    fn par_omap_binding_find_batch(
        b: *mut RawBinding,
        n: u32,
        keys: *const Key16,
        vals: *mut u64,
        flags: *mut bool,
    );
}

/// Safe-ish wrapper over the C++ ParOMap binding.
pub struct ParOMapBinding {
    raw: *mut RawBinding,
    _marker: std::marker::PhantomData<*mut c_void>,
}

unsafe impl Send for ParOMapBinding {}

impl ParOMapBinding {
    /// Allocates an uninitialized binding; call `init_empty` before use.
    pub unsafe fn new() -> Self {
        Self {
            raw: par_omap_binding_new(),
            _marker: std::marker::PhantomData,
        }
    }

    pub unsafe fn init_empty(&mut self, size: u32, cores: u32) {
        par_omap_binding_init_empty(self.raw, size, cores);
    }

    pub unsafe fn insert_batch(
        &mut self,
        n: u32,
        keys: *const Key16,
        vals: *const u64,
        flags: *mut bool,
    ) {
        par_omap_binding_insert_batch(self.raw, n, keys, vals, flags);
    }

    pub unsafe fn find_batch(
        &mut self,
        n: u32,
        keys: *const Key16,
        vals: *mut u64,
        flags: *mut bool,
    ) {
        par_omap_binding_find_batch(self.raw, n, keys, vals, flags);
    }
}

impl Drop for ParOMapBinding {
    fn drop(&mut self) {
        unsafe { par_omap_binding_free(self.raw) }
    }
}
