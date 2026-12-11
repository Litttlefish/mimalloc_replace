#![no_std]
#![no_main]

use core::{alloc::Layout, ffi::*, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{self, LibraryLoader::*},
    },
    core::*,
};

struct SelfAllocator;
unsafe impl core::alloc::GlobalAlloc for SelfAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { mi_malloc_aligned(layout.size(), layout.align()).cast() }
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { mi_zalloc_aligned(layout.size(), layout.align()).cast() }
    }
    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { mi_free_sized_aligned(ptr.cast(), layout.size(), layout.align()) }
    }
    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        unsafe { mi_realloc_aligned(ptr.cast(), new_size, layout.align()).cast() }
    }
}

#[global_allocator]
static GLOBAL: SelfAllocator = SelfAllocator; // of course we allocate ourselves

unsafe extern "C" {
    safe fn mi_any_heap_contains(p: *const c_void) -> bool;

    unsafe fn mi_cfree(p: *mut c_void) -> bool;
    unsafe fn mi_free_sized_aligned(p: *mut c_void, s: usize, a: usize);

    unsafe fn mi_strdup(s: *const c_char) -> *mut c_char;
    unsafe fn mi_wcsdup(s: *const c_ushort) -> *mut c_ushort;
    unsafe fn mi_dupenv_s(b: *mut *mut c_uchar, s: *mut usize, n: *const c_char) -> c_int;
    unsafe fn mi_wdupenv_s(b: *mut *mut c_ushort, s: *mut usize, n: *const c_ushort) -> c_int;

    unsafe fn mi_usable_size(p: *const c_void) -> usize;

    unsafe fn mi_malloc_aligned(n: usize, a: usize) -> *mut c_void;
    unsafe fn mi_zalloc_aligned(n: usize, a: usize) -> *mut c_void;
    unsafe fn mi_realloc_aligned(p: *mut c_void, n: usize, a: usize) -> *mut c_void;
    unsafe fn mi_rezalloc_aligned_sized(
        p: *mut c_void,
        old: usize,
        new: usize,
        a: usize,
    ) -> *mut c_void;
    unsafe fn mi_malloc_aligned_at(n: usize, a: usize, o: usize) -> *mut c_void;
    unsafe fn mi_zalloc_aligned_at(n: usize, a: usize, o: usize) -> *mut c_void;
    unsafe fn mi_realloc_aligned_at(p: *mut c_void, n: usize, a: usize, o: usize) -> *mut c_void;
    unsafe fn mi_rezalloc_aligned_at_sized(
        p: *mut c_void,
        old: usize,
        new: usize,
        a: usize,
        o: usize,
    ) -> *mut c_void;
}

static mut HEAP: HANDLE = null_mut();
windows_link::link!("ntdll.dll" "system" fn RtlFreeHeap(heap: HANDLE, flags: u32, p: *const c_void) -> BOOL);
windows_link::link!("ntdll.dll" "system" fn RtlSizeHeap(heap: HANDLE, flags: u32, p: *const c_void) -> usize);
windows_link::link!("ntdll.dll" "system" fn NtCreateThreadEx(handle: *mut HANDLE, access: u32, objattrib: *mut c_void, process: HANDLE, routine: *mut (), args: *mut c_void, create_flags: u32, zero_bits: usize, stack_size: usize, max_stack_size: usize, attrib_list: *mut c_void) -> NTSTATUS);

#[cfg(feature = "full")]
mod full {
    use super::*;
    use windows_sys::Win32::System::Memory::*;
    unsafe extern "C" {
        unsafe fn mi_szalloc(n: usize) -> *mut c_void;
        unsafe fn mi_realloc(p: *mut c_void, n: usize) -> *mut c_void;
        unsafe fn mi_expand(p: *mut c_void, n: usize) -> *mut c_void;
        unsafe fn mi_rezalloc_sized(p: *mut c_void, old: usize, new: usize) -> *mut c_void;
    }
    windows_link::link!("kernelbase.dll" "system" fn RaiseException(code: u32, flags: u32, argn: u32, args: *const usize) -> !);
    windows_link::link!("ntdll.dll" "system" fn RtlValidateHeap(heap: HANDLE, flags: u32, p: *const c_void) -> BOOL);
    macro_rules! yeet {
        ($p:expr,$flags:expr) => {
            if $p.is_null() {
                if $flags & HEAP_GENERATE_EXCEPTIONS == 0 {
                    return $p;
                } else {
                    core::hint::cold_path();
                    RaiseException(STATUS_NO_MEMORY as u32, 0, 0, core::ptr::null())
                }
            } else {
                $p
            }
        };
    }
    unsafe extern "system" fn checked_alloc(_: HANDLE, flags: u32, n: usize) -> *mut c_void {
        unsafe {
            yeet!(
                if flags & HEAP_ZERO_MEMORY == 0 {
                    mi_smalloc
                } else {
                    mi_szalloc
                }(n),
                flags
            )
        }
    }
    unsafe extern "system" fn checked_free(heap: HANDLE, flags: u32, p: *mut c_void) -> BOOL {
        unsafe {
            if likely_stable::unlikely(p.is_null()) || likely_stable::likely(mi_cfree(p)) {
                TRUE
            } else {
                core::hint::cold_path();
                RtlFreeHeap(heap, flags, p)
            }
        }
    }
    unsafe extern "system" fn checked_size(heap: HANDLE, flags: u32, p: *mut c_void) -> usize {
        if likely_stable::unlikely(p.is_null()) {
            usize::MAX
        } else if likely_stable::likely(mi_any_heap_contains(p)) {
            unsafe { mi_usable_size(p) }
        } else {
            core::hint::cold_path();
            unsafe { RtlSizeHeap(heap, flags, p) }
        }
    }
    unsafe extern "system" fn checked_validate(heap: HANDLE, flags: u32, p: *const c_void) -> BOOL {
        if likely_stable::likely(mi_any_heap_contains(p)) {
            TRUE
        } else {
            core::hint::cold_path();
            unsafe { RtlValidateHeap(heap, flags, p) }
        }
    }
    unsafe extern "system" fn checked_realloc(
        heap: HANDLE,
        flags: u32,
        p: *mut c_void,
        n: usize,
    ) -> *mut c_void {
        unsafe {
            if likely_stable::unlikely(p.is_null()) {
                yeet!(
                    if flags & HEAP_ZERO_MEMORY == 0 {
                        mi_smalloc
                    } else {
                        mi_szalloc
                    }(n),
                    flags
                )
            } else {
                if likely_stable::likely(mi_any_heap_contains(p)) {
                    if flags & HEAP_REALLOC_IN_PLACE_ONLY != 0 {
                        mi_expand(p, n)
                    } else if flags & HEAP_ZERO_MEMORY != 0 {
                        mi_rezalloc_sized(p, usize::MAX, n)
                    } else {
                        mi_realloc(p, n)
                    }
                } else {
                    core::hint::cold_path();
                    let ln = RtlSizeHeap(heap, flags & 1, p);
                    if flags & HEAP_REALLOC_IN_PLACE_ONLY != 0 {
                        if n > ln {
                            yeet!(null_mut::<c_void>(), flags)
                        } else {
                            p
                        }
                    } else {
                        let new = yeet!(
                            if flags & HEAP_ZERO_MEMORY == 0 {
                                mi_smalloc
                            } else {
                                mi_szalloc
                            }(n),
                            flags
                        );
                        core::ptr::copy_nonoverlapping(p, new, n.min(ln));
                        RtlFreeHeap(heap, flags & 1, p);
                        new
                    }
                }
            }
        }
    }
    pub fn hook_iat(session: &mut neohook::DetourTransaction) {
        for module in neohook::enumerate_modules() {
            let imports = match unsafe { neohook::enumerate_imports(module.base) } {
                Ok(v) => v,
                Err(_) => continue,
            };
            for import in imports {
                match import.name.as_deref() {
                    Some(name @ "HeapAlloc") => {
                        session
                            .attach_iat(module.base, &import.dll, name, checked_alloc as _)
                            .ok();
                    }
                    Some(name @ "HeapFree") => {
                        session
                            .attach_iat(module.base, &import.dll, name, checked_free as _)
                            .ok();
                    }
                    Some(name @ "HeapSize") => {
                        session
                            .attach_iat(module.base, &import.dll, name, checked_size as _)
                            .ok();
                    }
                    Some(name @ "HeapReAlloc") => {
                        session
                            .attach_iat(module.base, &import.dll, name, checked_realloc as _)
                            .ok();
                    }
                    Some(name @ "HeapValidate") => {
                        session
                            .attach_iat(module.base, &import.dll, name, checked_validate as _)
                            .ok();
                    }
                    _ => (),
                }
            }
        }
    }
}

const PTR_SIZE: usize = size_of::<*const c_void>();
#[inline(always)]
fn restore_base(p: *const c_void) -> *const c_void {
    unsafe {
        *(p.cast::<*const c_void>()
            .map_addr(|p| (p & !(PTR_SIZE - 1)) - PTR_SIZE))
    }
}

#[inline]
unsafe fn custom_aligned_msize(p: *const c_void, a: usize, o: usize) -> usize {
    if likely_stable::likely(!p.is_null()) {
        unsafe {
            RtlSizeHeap(HEAP, 0, restore_base(p))
                - (o.wrapping_neg() & (PTR_SIZE - 1))
                - (a.max(PTR_SIZE) - 1)
                - PTR_SIZE
        }
    } else {
        usize::MAX
    }
}

#[inline(always)]
unsafe fn custom_aligned_free(p: *const c_void) {
    unsafe {
        RtlFreeHeap(HEAP, 0, restore_base(p));
    }
}

macro_rules! boilerplate {
    (fn $name:ident($($pname:ident:$ptype:ty),*) -> $ret:ty
        where mi=$mi:ident, check_ptr=$check_expr:expr, size=$size_fn:ident($($size:expr),*),free=$free_fn:ident,
            cold_mi=$cold_mi:ident($check:ident$(,$cold_arg:ident)*)) => {
        unsafe extern "C" fn $name($($pname:$ptype),*) -> $ret {
            unsafe {
                if likely_stable::likely(mi_any_heap_contains($check_expr)) || $check_expr.is_null() {
                    $mi($($pname),*)
                } else {
                    core::hint::cold_path();
                    if likely_stable::unlikely($check == 0) {
                        $free_fn($check_expr);
                        null_mut()
                    } else {
                        let allocated = $cold_mi($check,$($cold_arg),*);
                        if likely_stable::likely(!allocated.is_null()) {
                            core::ptr::copy_nonoverlapping($check_expr, allocated, $size_fn($($size),*).min($check));
                            $free_fn($check_expr);
                        }
                        allocated
                    }
                }
            }
        }
    };
    (fn $name:ident($p:ident:$ptr:ty,$c:ident:$cty:ty,$n:ident:$nty:ty,$($pname:ident:$ptype:ty),*) -> $ret:ty
        where mi=$mi:ident, size=$size_fn:ident($($size:expr),*),free=$free_fn:ident,
            cold_mi=$cold_mi:ident($cold_count:expr$(,$cold_arg:ident)*)) => {
        unsafe extern "C" fn $name($p:$ptr,$c:$cty,$n:$nty,$($pname:$ptype),*) -> $ret {
            unsafe {
                if let Some(alloc_size) = $cold_count{
                    if likely_stable::likely(mi_any_heap_contains($p)) || $p.is_null() {
                        $mi($p,usize::MAX,alloc_size,$($pname),*)
                    } else {
                        core::hint::cold_path();
                        if likely_stable::unlikely($n==0||$c==0) {
                            $free_fn($p);
                            null_mut()
                        } else {
                            let allocated = $cold_mi(alloc_size,$($cold_arg),*);
                            if likely_stable::likely(!allocated.is_null()) {
                                core::ptr::copy_nonoverlapping($p, allocated, $size_fn($($size),*).min(alloc_size));
                                $free_fn($p);
                            }
                            allocated
                        }
                    }
                } else {
                    null_mut()
                }
            }
        }
    };
}

unsafe extern "C" {
    unsafe fn mre_init(nt_heap: *mut c_void, free_heap: *mut (), size_heap: *mut ());
    unsafe fn mre_auto_process_init();
    unsafe fn mre_thread_done();

    unsafe fn mi_smalloc(n: usize) -> *mut c_void;
    unsafe fn mi_scalloc(c: usize, n: usize) -> *mut c_void;
    unsafe fn mi_srealloc(p: *mut c_void, n: usize) -> *mut c_void;
    unsafe fn mi_sexpand(p: *mut c_void, n: usize) -> *mut c_void;
    unsafe fn mi_sfree(p: *mut c_void);

    unsafe fn mi_smsize(p: *const c_void) -> usize;
    unsafe fn mi_srecalloc(p: *mut c_void, c: usize, n: usize) -> *mut c_void;
}

unsafe extern "C" fn mi_sfree_aligned(p: *mut c_void) {
    if likely_stable::likely(!p.is_null()) {
        unsafe {
            if likely_stable::unlikely(!mi_cfree(p)) {
                custom_aligned_free(p);
            }
        }
    }
}

unsafe extern "C" fn mi_smsize_aligned(p: *const c_void, a: usize, o: usize) -> usize {
    if likely_stable::likely(mi_any_heap_contains(p)) {
        unsafe { mi_usable_size(p) }
    } else {
        unsafe { custom_aligned_msize(p, a, o) }
    }
}

boilerplate! {
    fn mi_srealloc_aligned(p: *mut c_void, n: usize, a: usize) -> *mut c_void
    where mi = mi_realloc_aligned, check_ptr = p, size = custom_aligned_msize(p, a, 0), free = custom_aligned_free, cold_mi = mi_malloc_aligned(n, a)
}
boilerplate! {
    fn mi_srecalloc_aligned(p: *mut c_void, c: usize, n: usize, a: usize) -> *mut c_void
    where mi = mi_rezalloc_aligned_sized, size = custom_aligned_msize(p, a, 0), free = custom_aligned_free, cold_mi = mi_zalloc_aligned(c.checked_mul(n), a)
}

boilerplate! {
    fn mi_srealloc_aligned_at(p: *mut c_void, n: usize, a: usize, o: usize) -> *mut c_void
    where mi = mi_realloc_aligned_at, check_ptr = p, size = custom_aligned_msize(p, a, o), free = custom_aligned_free, cold_mi = mi_malloc_aligned_at(n, a, o)
}
boilerplate! {
    fn mi_srecalloc_aligned_at(p: *mut c_void, c: usize, n: usize, a: usize, o: usize) -> *mut c_void
    where mi = mi_rezalloc_aligned_at_sized, size = custom_aligned_msize(p, a, o), free = custom_aligned_free, cold_mi = mi_zalloc_aligned_at(c.checked_mul(n), a, o)
}

macro_rules! acquire {
    ($module:expr, $func:literal) => {
        GetProcAddress($module, $func.as_ptr().cast()).unwrap() as _
    };
}

extern "system" fn start(_: *mut c_void) -> u32 {
    unsafe {
        let mut session = neohook::DetourTransaction::begin();
        let module = GetModuleHandleW(w!("ucrtbase"));
        debug_assert!(!module.is_null(), "ucrtbase.dll not found in process");
        HEAP = System::Memory::GetProcessHeap();
        mre_init(HEAP, RtlFreeHeap as _, RtlSizeHeap as _);
        #[cfg(feature = "full")]
        full::hook_iat(&mut session);
        #[cfg(target_pointer_width = "64")]
        {
            session
                .attach_patch(acquire!(module, c"_malloc_base"), mi_smalloc as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_o__malloc_base"), mi_smalloc as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_calloc_base"), mi_scalloc as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_o__calloc_base"), mi_scalloc as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_free_base"), mi_sfree as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_o__free_base"), mi_sfree as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_realloc_base"), mi_srealloc as _)
                .unwrap();
            session
                .attach_patch(acquire!(module, c"_o__realloc_base"), mi_srealloc as _)
                .unwrap();
        }

        session
            .attach_patch(acquire!(module, c"malloc"), mi_smalloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o_malloc"), mi_smalloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"calloc"), mi_scalloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o_calloc"), mi_scalloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"realloc"), mi_srealloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o_realloc"), mi_srealloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"free"), mi_sfree as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o_free"), mi_sfree as _)
            .unwrap();

        session
            .attach_patch(acquire!(module, c"_strdup"), mi_strdup as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__strdup"), mi_strdup as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_wcsdup"), mi_wcsdup as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__wcsdup"), mi_wcsdup as _)
            .unwrap();

        session
            .attach_patch(acquire!(module, c"_dupenv_s"), mi_dupenv_s as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__dupenv_s"), mi_dupenv_s as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_wdupenv_s"), mi_wdupenv_s as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__wdupenv_s"), mi_wdupenv_s as _)
            .unwrap();

        session
            .attach_patch(acquire!(module, c"_expand"), mi_sexpand as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__expand"), mi_sexpand as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_msize"), mi_smsize as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__msize"), mi_smsize as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_recalloc"), mi_srecalloc as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__recalloc"), mi_srecalloc as _)
            .unwrap();

        session
            .attach_patch(acquire!(module, c"_aligned_malloc"), mi_malloc_aligned as _)
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_malloc"),
                mi_malloc_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_aligned_realloc"),
                mi_srealloc_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_realloc"),
                mi_srealloc_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_aligned_recalloc"),
                mi_srecalloc_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_recalloc"),
                mi_srecalloc_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_aligned_msize"), mi_smsize_aligned as _)
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_msize"),
                mi_smsize_aligned as _,
            )
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_aligned_free"), mi_sfree_aligned as _)
            .unwrap();
        session
            .attach_patch(acquire!(module, c"_o__aligned_free"), mi_sfree_aligned as _)
            .unwrap();

        session
            .attach_patch(
                acquire!(module, c"_aligned_offset_malloc"),
                mi_malloc_aligned_at as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_offset_malloc"),
                mi_malloc_aligned_at as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_aligned_offset_realloc"),
                mi_srealloc_aligned_at as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_offset_realloc"),
                mi_srealloc_aligned_at as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_aligned_offset_recalloc"),
                mi_srecalloc_aligned_at as _,
            )
            .unwrap();
        session
            .attach_patch(
                acquire!(module, c"_o__aligned_offset_recalloc"),
                mi_srecalloc_aligned_at as _,
            )
            .unwrap();
        // session.update_all_threads();
        core::mem::forget(session.commit().expect("transaction failed"));
    }
    0
}

unsafe extern "system" fn spawn(r#fn: *mut ()) -> i32 {
    let mut handle = null_mut();
    unsafe {
        NtCreateThreadEx(
            &raw mut handle,
            System::Threading::THREAD_ALL_ACCESS,
            null_mut(),
            System::Threading::GetCurrentProcess(),
            r#fn,
            if r#fn == spawn as _ {
                start as _
            } else {
                null_mut()
            },
            if r#fn == spawn as _ { 2 } else { 0 }, // 2 = THREAD_CREATE_FLAGS_SKIP_THREAD_ATTACH | 0x20 = THREAD_CREATE_FLAGS_SKIP_LOADER_INIT
            0,
            0,
            0,
            null_mut(),
        );
        CloseHandle(handle)
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn raw_main(_: HINSTANCE, reason: u32, _: *mut c_void) -> BOOL {
    match reason {
        1 => unsafe {
            mre_auto_process_init();
            spawn(spawn as _);
            let mut handle = null_mut();
            GetModuleHandleExW(1 | 4, start as _, &mut handle)
        },
        3 => unsafe {
            mre_thread_done();
            TRUE
        },
        _ => TRUE,
    }
}
