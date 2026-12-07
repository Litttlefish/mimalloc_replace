
#include <errno.h>
#include <stddef.h>

typedef BOOL(NTAPI *PFN_RtlFreeHeap)(HANDLE, ULONG, const void *);
typedef size_t(NTAPI *PFN_RtlSizeHeap)(HANDLE, ULONG, const void *);
typedef void *(NTAPI *PFN_RtlReAllocateHeap)(HANDLE, ULONG, void *, size_t);

static HANDLE g_heap = NULL;
static PFN_RtlFreeHeap g_RtlFreeHeap = NULL;
static PFN_RtlSizeHeap g_RtlSizeHeap = NULL;

void mre_init(HANDLE heap, PFN_RtlFreeHeap f, PFN_RtlSizeHeap s)
{
  g_heap = heap;
  g_RtlFreeHeap = f;
  g_RtlSizeHeap = s;
}

void mre_auto_process_init(void) { _mi_auto_process_init(); }
void mre_thread_done(void) { mi_thread_done(); }

// mi_malloc / mi_zalloc_csize / mi_free / mi_realloc 都在本 TU 内，会被内联。

void *mi_smalloc(size_t n)
{
  return mi_malloc(n);
}

void *mi_scalloc(size_t count, size_t size)
{
  size_t total = size;
  if (count != 1 && mi_mul_overflow(count, size, &total))
  {
    errno = ENOMEM;
    return NULL;
  }
  return mi_zalloc_csize(total); // inlined
}

void mi_sfree(void *p)
{
  if (p == NULL)
    return;
  if (!mi_cfree(p))
    g_RtlFreeHeap(g_heap, 0, p);
}

void *mi_srealloc(void *p, size_t n)
{
  if (p == NULL)
    return mi_malloc(n);
  if (n == 0)
  {
    if (!mi_cfree(p))
      g_RtlFreeHeap(g_heap, 0, p);
    return NULL;
  }
  if (mi_any_heap_contains(p))
    return mi_realloc(p, n);

  void *fresh = mi_malloc(n);
  if (fresh == NULL)
    return fresh;
  size_t ln = g_RtlSizeHeap(g_heap, 0, p);
  if (ln > n)
    ln = n;
  if (ln > 0)
    mi_memcpy_aligned(fresh, p, ln);
  g_RtlFreeHeap(g_heap, 0, p);
  return fresh;
}

size_t mi_smsize(const void *p)
{
  if (p == NULL)
    return SIZE_MAX;
  if (mi_any_heap_contains(p))
    return mi_usable_size(p);
  else
    return g_RtlSizeHeap(g_heap, 0, p);
}

// mi_zalloc_csize 是 mimalloc.h 里的 static inline：<= MI_SMALL_SIZE_MAX 时走
// mi_wzalloc_small（wsize 直通），否则退回 mi_zalloc，Rust 侧拿不到这个分派

void *mi_szalloc(size_t n)
{
  return mi_zalloc_csize(n);
}

void *mi_srecalloc(void *p, size_t count, size_t size)
{
  size_t total = size;
  if (count != 1 && mi_mul_overflow(count, size, &total))
  {
    errno = ENOMEM;
    return NULL;
  }
  if (p == NULL)
    return mi_zalloc_csize(total);
  if (total == 0)
  {
    if (!mi_cfree(p))
      g_RtlFreeHeap(g_heap, 0, p);
    return NULL;
  }
  if (mi_any_heap_contains(p))
    return mi_rezalloc_sized(p, SIZE_MAX, total);

  void *fresh = mi_zalloc_csize(total);
  if (fresh == NULL)
    return NULL;
  size_t ln = g_RtlSizeHeap(g_heap, 0, p);
  if (ln > total)
    ln = total;
  if (ln > 0)
    mi_memcpy_aligned(fresh, p, ln);
  g_RtlFreeHeap(g_heap, 0, p);
  return fresh;
}

void *mi_sexpand(void *p, size_t n)
{
  return (n <= mi_smsize(p)) ? p : NULL;
}
