# Mimalloc Replace

English | [中文](./readme-zh_CN.md)

`mimalloc-replace` is an injection module that dynamically hooks the default allocator of the Windows UCRT, forwarding corresponding calls to the built-in mimalloc allocator and using reallocation functions to migrate active data from the UCRT heap into the mimalloc heap.

## Motivation

mimalloc itself provides `mimalloc-redirect.dll` and `minject.exe`, which can replace allocation functions at startup by modifying the program’s IAT. Generally this approach is efficient enough, but for programs like games that update frequently and demand extreme ease of injection, IAT modification becomes less flexible.

While DLL injection combined with inline hooking can conveniently take over the allocator, it introduces the problem of how to deal with memory already allocated before the hook was installed.

If you simply route `free` or `realloc` to mimalloc, mimalloc will try to release memory allocated by the UCRT, causing a crash.

A common solution is to maintain dual heaps – determine which heap a pointer belongs to and then call the corresponding release function. In mimalloc v3, heap ownership checks run in `O(1)` time and do not introduce excessive overhead. However, active memory that existed before the injection will never be merged into the mimalloc heap. Moreover, the conditional branch on every deallocation can affect CPU branch prediction, potentially hurting performance in extreme scenarios.

`mimalloc-replace` creatively exploits the semantics of `realloc` so that the reallocation process dynamically moves active data from the old heap to the mimalloc heap as the program runs. With a single move plus a branch-prediction cost, it eliminates the lingering problem of dual-heap coexistence.

## Core Features

**Plug and play** – Injection immediately completes the takeover. No configuration, simple.

**DllMain safe (hope so)** - Hooking within deadlock-free thread created with `ntdll`'s `NtCreateThreadEx` function instead of hanging threads/applying hooks directly within `DllMain`.

**Smart pointer ownership detection** – Uses mimalloc’s `mi_any_heap_contains` function (constant-time) to check whether a pointer lives inside a mimalloc heap. If yes, mimalloc handles it; if not, the migration / free logic is triggered.

**Lazy data migration** – When a reallocation operation (`realloc`, `recalloc`, etc.) is called on an old-heap pointer, the module will:

1. Call the original UCRT `_msize` to obtain the old memory size.
2. Allocate a new block of the requested size from the mimalloc heap.
3. Copy the old data to the new heap according to the semantics of `realloc`/`recalloc` (using `copy_nonoverlapping`).
4. Call the corresponding original UCRT free function to free the old memory.
5. Return the new mimalloc pointer.

Additionally, the original `_expand` function has been slightly modified in line with its semantics to accelerate reallocation:

1. Check the original memory block size.
2. If it is an expansion, directly reject it and return null, forcing it to use the movable reallocation route to migrate to the mimalloc heap.
3. If it is a shrinkage and the original memory block size is less than `0x4000` (the maximum size of a single block in the LFH heap), return the original pointer.
4. If neither, attempt to call `RtlReAllocateHeap` for in-place shrinkage.

As the program runs, active data from the old heap is gradually “digested” and migrated into mimalloc.

**Insensitive to injection timing** – Unlike traditional allocator replacement solutions, `mimalloc-replace` does not require takeover to be completed early in the process startup.

Because the module continuously migrates active objects from the old heap along subsequent `realloc / _expand / recalloc` paths, even if injected in the middle or late stages of program execution, the active data in the old UCRT heap will gradually converge into the mimalloc heap as the program runs.

In long-running scenarios, its final memory state will gradually approach that of a "native mimalloc process".

**Anti-unload protection** – At `DLL_PROCESS_ATTACH`, the module pins its own reference via `GetModuleHandleExW`, preventing the injected DLL from being accidentally unloaded while the process is running.

**Full UCRT API coverage** – Not only basic `malloc`/`free`, but also complete hooks for `_aligned_*` series, `_expand`, `_msize`, `strdup`/`wcsdup`/`mbsdup`, and other UCRT extension functions.

**Self-hosting allocation** – The module’s own memory allocations directly use the built-in mimalloc allocator, so no deadlocks can occur.

**No Trampoline** – Imitating original functions based on UCRT source code, leveraging low-level ntdll functions.

**Restoring original mimalloc behaviour** – Initializes the global process heap at startup and correctly calls `mi_thread_done` via TLS callback on thread exit to ensure timely reclamation of thread resources.

**Custom module entry point** – Uses the `entry` linker option to specify a custom entry point, ensuring hooks are installed as early as possible.

## Covered API List

**Basic allocation**:
`malloc`, `calloc`, `realloc`, `free`

**Strings / environment**:
`_strdup`, `_mbsdup`(shares same address with `_strdup`), `_wcsdup`, `_dupenv_s`, `_wdupenv_s`

**Heap information / expansion**:
`_expand`, `_msize`, `_recalloc`

**Aligned allocation**:
`_aligned_malloc`, `_aligned_realloc`, `_aligned_recalloc`, `_aligned_msize`, `_aligned_free`

**Aligned allocation with offset**:
`_aligned_offset_malloc`, `_aligned_offset_realloc`, `_aligned_offset_recalloc`

And their `_o_` variants (used for `ucrt.osmode.lib`)

## Usage

Generic DLL injection tools are sufficient.

For games, the author personally recommends using **Special K**, loading this module as a Plugin with **Early** priority so that it injects and takes over memory as early as possible.

## Limitations and Notes

**Non-total migration** – Only old memory that is touched by reallocation functions (like `realloc`) is migrated. If a block of old memory is only ever read after injection, it will remain on the UCRT heap until the process exits.

Given that the UCRT heap’s global lock no longer meaningfully affects performance at that point, such lazy memory can perfectly well stay on the UCRT heap.

**Personal build modifications** – The author's release binaries are compiled with the following changes to mimalloc:

1. Platform / vectorization support is enabled. Users need to ensure their CPU supports **AVX2** features (for 32-bit programs, **SSE4.2** features), which correspond to **haswell** platform, roughly 2013 and later.
2. `MI_SKIP_COLLECT_ON_EXIT` is enabled, so memory is not actively reclaimed on process exit; the OS handles it instead.  
   P.S. This is actually useless here because `mimalloc-replace` never calls `mi_process_done`, so there is no exit-time reclamation anyway. Think of it more as a declaration of intent.

If you have different requirements, please modify `build.rs` and rebuild.

## About Initialisation

In the author's personal build, `MI_WIN_INIT_USE_RAW_DLLMAIN` is enabled. This makes mimalloc attempt two things:

1. Register a `_pRawDllMain` based on the CRT’s default initialisation callback. However, because `entry` specifies a custom entry point, the CRT’s default initialisation function will not run anyway.
2. Register a TLS callback, but because my compiler does not enable Microsoft extension pragmas, this part will be completely ignored; even if it were left in by compiling with MSVC, it would not function because the module is a DLL.

Therefore we can safely arrange mimalloc initialisation and register TLS callbacks for thread reclamation inside our own dllmain function.

## DLC Content

This repository also contains a simple Zig build file that can be used to compile mimalloc into a DLL import library suitable for use with `mimalloc-redirect.dll`. It also enables `AVX2 / SSE4.2` features, `MI_SKIP_COLLECT_ON_EXIT`, and `MI_WIN_INIT_USE_RAW_DLLMAIN` by default, and ignores TLS registration.

## Full Build Flag

Some programs are written non-compliantly (for example, some old applications using msvcrt) and use their own private `free` to release memory allocated from the UCRT heap. This is fine in the original setup: the system will find the corresponding content and release it. However, after adding this module, it can instead cause crashes. In such cases, use the `full` build (corresponding to the `full` compile feature). This build actively hooks the `HeapAlloc`/`HeapFree` and related functions exported by already-loaded modules at load time and performs ownership checks, thereby avoiding such crashes.

In addition, it also takes over these private heaps.

Apart from the above cases and some x86 programs, there is generally no need to use the `full` build.

## Disclaimer

This project is for experimentation, learning and exchange purposes only.

Please note:

- Hooking behaviour may trigger anti-cheat detection in some games.
- UCRT internal mechanisms and memory behaviour may vary between Windows versions.
- Use responsibly – at your own risk.
