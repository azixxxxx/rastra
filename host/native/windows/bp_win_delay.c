#include "bp_win_private.h"
#include <wchar.h>

#define BP_DELAY_SLOTS 24u

typedef struct BpDelaySlot {
    wchar_t name[32];
    HMODULE mod;
} BpDelaySlot;

static SRWLOCK g_delay_lock = SRWLOCK_INIT;
static BpDelaySlot g_delay_slots[BP_DELAY_SLOTS];
static size_t g_delay_count;

// Preload delay-loaded system DLLs strictly from System32 so missing DLLs fail
// cleanly instead of raising unhandled MSVC delay-load SEH exceptions.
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

    AcquireSRWLockExclusive(&g_delay_lock);
    for (size_t i = 0; i < g_delay_count; i++) {
        if (_wcsicmp(g_delay_slots[i].name, name) == 0) {
            bool ok = g_delay_slots[i].mod != NULL;
            ReleaseSRWLockExclusive(&g_delay_lock);
            return ok;
        }
    }
    HMODULE mod = GetModuleHandleW(name);
    if (!mod) mod = LoadLibraryExW(name, NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (mod) {
        // Pin in-process so FreeLibrary can never unload a delay-loaded IAT target.
        HMODULE pinned = NULL;
        if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN, name, &pinned) && pinned) mod = pinned;
    }
    if (mod && g_delay_count < BP_DELAY_SLOTS) {
        wmemcpy(g_delay_slots[g_delay_count].name, name, len + 1u);
        g_delay_slots[g_delay_count].mod = mod;
        g_delay_count++;
    }
    ReleaseSRWLockExclusive(&g_delay_lock);
    return mod != NULL;
}
