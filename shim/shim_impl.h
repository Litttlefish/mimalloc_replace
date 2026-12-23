
#include <errno.h>
#include <stddef.h>

typedef BOOL(NTAPI *PFN_RtlFreeHeap)(HANDLE, ULONG, const void *);
typedef size_t(NTAPI *PFN_RtlSizeHeap)(HANDLE, ULONG, const void *);

static HANDLE g_heap = NULL;
static PFN_RtlFreeHeap g_RtlFreeHeap = NULL;
static PFN_RtlSizeHeap g_RtlSizeHeap = NULL;

void mre_init(HANDLE heap, PFN_RtlFreeHeap f, PFN_RtlSizeHeap s)
{
  g_heap = heap;
  g_RtlFreeHeap = f;
  g_RtlSizeHeap = s;
  mi_option_set_default(mi_option_generic_collect, 32768);
}

void mre_auto_process_init(void) { _mi_auto_process_init(); }
void mre_thread_done(void) { mi_thread_done(); }

static mi_decl_cold mi_decl_noinline void *migrate(size_t n, void *p, void *fresh)
{
  size_t ln = g_RtlSizeHeap(g_heap, 0, p);
  if (ln > n)
    ln = n;
  if mi_likely (ln > 0)
    mi_memcpy_aligned(fresh, p, ln);
  g_RtlFreeHeap(g_heap, 0, p);
  return fresh;
}

void *mi_smalloc(size_t n)
{
  return mi_malloc(n);
}

void *mi_scalloc(size_t count, size_t size)
{
  size_t total = size;
  if (count != 1 && mi_unlikely(mi_mul_overflow(count, size, &total)))
  {
    errno = ENOMEM;
    return NULL;
  }
  return mi_zalloc_csize(total); // inlined
}

void mi_sfree(void *p)
{
  if mi_unlikely (p == NULL)
    return;
  if mi_unlikely (!mi_cfree(p))
    g_RtlFreeHeap(g_heap, 0, p);
}

void *mi_srealloc(void *p, size_t n)
{
  if mi_unlikely (p == NULL)
    return mi_malloc(n);
  if mi_unlikely (n == 0)
  {
    if mi_unlikely (!mi_cfree(p))
      g_RtlFreeHeap(g_heap, 0, p);
    return NULL;
  }
  if mi_likely (mi_any_heap_contains(p))
    return mi_realloc(p, n);

  void *fresh = mi_malloc(n);
  if mi_unlikely (fresh == NULL)
    return fresh;
  return migrate(n, p, fresh);
}

size_t mi_smsize(const void *p)
{
  if mi_unlikely (p == NULL)
    return SIZE_MAX;
  if mi_likely (mi_any_heap_contains(p))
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
  if (count != 1 && mi_unlikely(mi_mul_overflow(count, size, &total)))
  {
    errno = ENOMEM;
    return NULL;
  }
  if mi_unlikely (p == NULL)
    return mi_zalloc_csize(total);
  if mi_unlikely (total == 0)
  {
    if mi_unlikely (!mi_cfree(p))
      g_RtlFreeHeap(g_heap, 0, p);
    return NULL;
  }
  if mi_likely (mi_any_heap_contains(p))
    return mi_rezalloc_sized(p, SIZE_MAX, total);

  void *fresh = mi_zalloc_csize(total);
  if mi_unlikely (fresh == NULL)
    return NULL;
  return migrate(total, p, fresh);
}

void *mi_sexpand(void *p, size_t n)
{
  if (mi_any_heap_contains(p))
    return mi_expand(p, n);
  return (n <= mi_smsize(p)) ? p : NULL;
}
