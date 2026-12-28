#include "bp_win_private.h"
#include <stdio.h>
#include <wchar.h>

#define BP_DELAY_SLOTS 24u

typedef struct BpDelaySlot {
    wchar_t name[32];
    HMODULE mod;
} BpDelaySlot;

static SRWLOCK g_delay_lock = SRWLOCK_INIT;
static BpDelaySlot g_delay_slots[BP_DELAY_SLOTS];
static size_t g_delay_count;

// Preload delay-loaded system DLLs strictly from System32 outside the lock
// so DllMain can never invert lock order with g_delay_lock.
bool bp_win_dll_ready(const wchar_t *name) {
    if (!name || !*name) return false;
    size_t len = wcslen(name);
    if (len >= 32u) return false;
    AcquireSRWLockShared(&g_delay_lock);
    for (size_t i = 0; i < g_delay_count; i++) {
        if (_wcsicmp(g_delay_slots[i].name, name) == 0) {
            bool ok = g_delay_slots[i].mod != NULL;
            ReleaseSRWLockShared(&g_delay_lock);
            return ok;
        }
    }
    ReleaseSRWLockShared(&g_delay_lock);

    HMODULE mod = NULL;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN, name, &mod) || !mod) {
        mod = LoadLibraryExW(name, NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!mod) {
            fprintf(stderr, "rastra: delay-load %ls failed: %lu\n", name, (unsigned long)GetLastError());
            return false;
        }
        HMODULE pinned = NULL;
        if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            (LPCWSTR)mod, &pinned) && pinned) mod = pinned;
        else fprintf(stderr, "rastra: pin %ls failed: %lu\n", name, (unsigned long)GetLastError());
    }

    AcquireSRWLockExclusive(&g_delay_lock);
    for (size_t i = 0; i < g_delay_count; i++) {
        if (_wcsicmp(g_delay_slots[i].name, name) == 0) {
            ReleaseSRWLockExclusive(&g_delay_lock);
            return true;
        }
    }
    if (g_delay_count < BP_DELAY_SLOTS) {
        wmemcpy(g_delay_slots[g_delay_count].name, name, len + 1u);
        g_delay_slots[g_delay_count].mod = mod;
        g_delay_count++;
    }
    ReleaseSRWLockExclusive(&g_delay_lock);
    return true;
}
