/*
 * Escrow Native Runtime Library (escrow_rt.c)
 *
 * Linked with Cranelift-emitted `.obj` files to produce standalone native executables.
 * Provides heap allocation for Buffer / string / struct values, formatted printing,
 * assertions, and an optional `ESCROW_DEBUG_HEAP=1` sanity checker mirroring Stage 5's
 * `SimulatedHeap` (detecting use-after-free, double-free, and exit memory leaks).
 */

#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char *data;
    size_t len;
    size_t cap;
} EscrowBuf;

typedef struct {
    char *data;
    size_t len;
} EscrowStr;

/* ============================================================================
 * Optional Debug Heap Tracker (enabled when ESCROW_DEBUG_HEAP=1)
 * ============================================================================ */

typedef struct {
    void *ptr;
    const char *kind;
    int is_freed;
} TrackedAlloc;

static int g_debug_inited = 0;
static int g_debug_heap = 0;
static TrackedAlloc *g_tracked = NULL;
static size_t g_tracked_len = 0;
static size_t g_tracked_cap = 0;
static size_t g_total_allocs = 0;
static size_t g_total_frees = 0;

static void init_debug_heap(void) {
    if (!g_debug_inited) {
        const char *env = getenv("ESCROW_DEBUG_HEAP");
        g_debug_heap = (env != NULL && env[0] == '1');
        g_debug_inited = 1;
    }
}

static void debug_track_alloc(void *ptr, const char *kind) {
    init_debug_heap();
    if (!g_debug_heap) return;

    /* Reuse slot if allocator recycled the same address after a previous free. */
    for (size_t i = 0; i < g_tracked_len; i++) {
        if (g_tracked[i].ptr == ptr) {
            g_tracked[i].kind = kind;
            g_tracked[i].is_freed = 0;
            g_total_allocs++;
            return;
        }
    }
    if (g_tracked_len == g_tracked_cap) {
        size_t new_cap = g_tracked_cap ? g_tracked_cap * 2 : 64;
        g_tracked = (TrackedAlloc *)realloc(g_tracked, new_cap * sizeof(TrackedAlloc));
        if (!g_tracked) {
            fprintf(stderr, "escrow_rt: out of memory in debug tracker\n");
            exit(102);
        }
        g_tracked_cap = new_cap;
    }
    g_tracked[g_tracked_len].ptr = ptr;
    g_tracked[g_tracked_len].kind = kind;
    g_tracked[g_tracked_len].is_freed = 0;
    g_tracked_len++;
    g_total_allocs++;
}

static void debug_check_live(void *ptr, const char *op) {
    init_debug_heap();
    if (!g_debug_heap) return;
    for (size_t i = 0; i < g_tracked_len; i++) {
        if (g_tracked[i].ptr == ptr) {
            if (g_tracked[i].is_freed) {
                fprintf(stderr, "ICE001 (native): use-after-free during %s on %s %p\n",
                        op, g_tracked[i].kind, ptr);
                exit(101);
            }
            return;
        }
    }
    fprintf(stderr, "ICE001 (native): invalid pointer %p during %s\n", ptr, op);
    exit(101);
}

static void debug_track_free(void *ptr) {
    init_debug_heap();
    if (!g_debug_heap) return;
    for (size_t i = 0; i < g_tracked_len; i++) {
        if (g_tracked[i].ptr == ptr) {
            if (g_tracked[i].is_freed) {
                fprintf(stderr, "ICE002 (native): double-free detected on %s %p\n",
                        g_tracked[i].kind, ptr);
                exit(101);
            }
            g_tracked[i].is_freed = 1;
            g_total_frees++;
            return;
        }
    }
    fprintf(stderr, "ICE002 (native): free of unknown pointer %p\n", ptr);
    exit(101);
}

void escrow_rt_finish(void) {
    init_debug_heap();
    if (!g_debug_heap) return;
    size_t leaked = 0;
    for (size_t i = 0; i < g_tracked_len; i++) {
        if (!g_tracked[i].is_freed) {
            fprintf(stderr, "ICE003 (native): leaked %s allocation at %p\n",
                    g_tracked[i].kind, g_tracked[i].ptr);
            leaked++;
        }
    }
    free(g_tracked);
    g_tracked = NULL;
    if (leaked > 0) {
        fprintf(stderr, "ICE003 (native): %zu allocation(s) leaked at exit (allocs=%zu, frees=%zu)\n",
                leaked, g_total_allocs, g_total_frees);
        exit(101);
    }
}

/* ============================================================================
 * Generic Struct Heap Allocator
 * ============================================================================ */

void *escrow_alloc(int64_t size) {
    size_t n = size > 0 ? (size_t)size : 1;
    void *ptr = calloc(1, n);
    if (!ptr) {
        fprintf(stderr, "escrow_rt: out of memory allocating %zu bytes\n", n);
        exit(102);
    }
    debug_track_alloc(ptr, "struct");
    return ptr;
}

void escrow_free(void *ptr) {
    if (!ptr) return;
    debug_track_free(ptr);
    free(ptr);
}

/* ============================================================================
 * Buffer Runtime
 * ============================================================================ */

void *escrow_buf_new(int64_t cap) {
    if (cap < 0) {
        fprintf(stderr, "escrow_rt: negative buffer capacity %" PRId64 "\n", cap);
        exit(101);
    }
    EscrowBuf *b = (EscrowBuf *)malloc(sizeof(EscrowBuf));
    if (!b) exit(102);
    size_t c = (size_t)cap;
    b->data = (char *)malloc(c + 1);
    if (!b->data) exit(102);
    b->data[0] = '\0';
    b->len = 0;
    b->cap = c;
    debug_track_alloc(b, "Buffer");
    return b;
}

void escrow_buf_write(void *buf_ptr, void *str_ptr) {
    debug_check_live(buf_ptr, "write(buf)");
    debug_check_live(str_ptr, "write(str)");
    EscrowBuf *b = (EscrowBuf *)buf_ptr;
    EscrowStr *s = (EscrowStr *)str_ptr;
    size_t needed = b->len + s->len;
    if (needed > b->cap) {
        size_t new_cap = b->cap ? b->cap : 16;
        while (new_cap < needed) new_cap *= 2;
        char *grown = (char *)realloc(b->data, new_cap + 1);
        if (!grown) exit(102);
        b->data = grown;
        /* Keep logical reported capacity untouched if smaller? No, mirror VM (cap stays initial). */
    } else if (needed > b->len) {
        /* fits in existing allocation */
    }
    if (s->len > 0) {
        memcpy(b->data + b->len, s->data, s->len);
        b->len += s->len;
        b->data[b->len] = '\0';
    }
}

int64_t escrow_buf_len(void *buf_ptr) {
    debug_check_live(buf_ptr, "len(buf)");
    EscrowBuf *b = (EscrowBuf *)buf_ptr;
    return (int64_t)b->len;
}

void escrow_buf_free(void *buf_ptr) {
    if (!buf_ptr) return;
    debug_track_free(buf_ptr);
    EscrowBuf *b = (EscrowBuf *)buf_ptr;
    free(b->data);
    free(b);
}

/* ============================================================================
 * String Runtime
 * ============================================================================ */

void *escrow_str_new(const char *data, int64_t len) {
    EscrowStr *s = (EscrowStr *)malloc(sizeof(EscrowStr));
    if (!s) exit(102);
    size_t n = len > 0 ? (size_t)len : 0;
    s->data = (char *)malloc(n + 1);
    if (!s->data) exit(102);
    if (n > 0) memcpy(s->data, data, n);
    s->data[n] = '\0';
    s->len = n;
    debug_track_alloc(s, "string");
    return s;
}

int64_t escrow_str_len(void *str_ptr) {
    debug_check_live(str_ptr, "len(str)");
    EscrowStr *s = (EscrowStr *)str_ptr;
    return (int64_t)s->len;
}

int8_t escrow_str_eq(void *a_ptr, void *b_ptr) {
    debug_check_live(a_ptr, "str_eq(a)");
    debug_check_live(b_ptr, "str_eq(b)");
    EscrowStr *a = (EscrowStr *)a_ptr;
    EscrowStr *b = (EscrowStr *)b_ptr;
    if (a->len != b->len) return 0;
    return memcmp(a->data, b->data, a->len) == 0 ? 1 : 0;
}

void escrow_str_free(void *str_ptr) {
    if (!str_ptr) return;
    debug_track_free(str_ptr);
    EscrowStr *s = (EscrowStr *)str_ptr;
    free(s->data);
    free(s);
}

/* ============================================================================
 * Printing & Assertions (output matches Stage 5 interpreter byte-for-byte)
 * ============================================================================ */

static void print_escaped_string(const char *data, size_t len) {
    putchar('"');
    for (size_t i = 0; i < len; i++) {
        unsigned char c = (unsigned char)data[i];
        switch (c) {
            case '"':  fputs("\\\"", stdout); break;
            case '\\': fputs("\\\\", stdout); break;
            case '\n': fputs("\\n", stdout); break;
            case '\r': fputs("\\r", stdout); break;
            case '\t': fputs("\\t", stdout); break;
            default:   putchar(c); break;
        }
    }
    putchar('"');
}

void escrow_print_inline_cstr(const char *s) {
    fputs(s, stdout);
}

void escrow_print_inline_int(int64_t v) {
    printf("%" PRId64, v);
}

void escrow_print_inline_bool(int8_t v) {
    fputs(v ? "true" : "false", stdout);
}

void escrow_print_inline_str(void *str_ptr) {
    debug_check_live(str_ptr, "print(str)");
    EscrowStr *s = (EscrowStr *)str_ptr;
    fwrite(s->data, 1, s->len, stdout);
}

void escrow_print_inline_buf(void *buf_ptr) {
    debug_check_live(buf_ptr, "print(buf)");
    EscrowBuf *b = (EscrowBuf *)buf_ptr;
    printf("Buffer(cap=%zu, ", b->cap);
    print_escaped_string(b->data, b->len);
    putchar(')');
}

void escrow_print_newline(void) {
    putchar('\n');
}

void escrow_print_int(int64_t v) {
    escrow_print_inline_int(v);
    putchar('\n');
}

void escrow_print_bool(int8_t v) {
    escrow_print_inline_bool(v);
    putchar('\n');
}

void escrow_print_str(void *str_ptr) {
    escrow_print_inline_str(str_ptr);
    putchar('\n');
}

void escrow_print_buf(void *buf_ptr) {
    escrow_print_inline_buf(buf_ptr);
    putchar('\n');
}

void escrow_assert(int8_t cond) {
    if (!cond) {
        fprintf(stderr, "escrow_rt: assertion failed\n");
        exit(101);
    }
}
