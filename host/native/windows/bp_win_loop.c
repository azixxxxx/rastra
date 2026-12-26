#include "bp_win_private.h"
#include <stdio.h>

static void bp_win_daemon_drain_ipc(BpWinDaemon *daemon) {
    AcquireSRWLockExclusive(&daemon->lock);
    BpWinIpcCall *call = daemon->pending_ipc; daemon->pending_ipc = NULL;
    ReleaseSRWLockExclusive(&daemon->lock);
    if (!call) return;
    call->result = bp_win_daemon_handle_request(daemon, call->line, call->line_len,
        call->response, call->response_cap, &call->response_len);
    SetEvent(call->done_event); bp_win_ipc_call_release(call);
}

BpErr bp_win_daemon_run_loop(BpWinDaemon *daemon, uint64_t started, int32_t duration_sec) {
    uint64_t last_frame = started;
    BpErr result = BP_OK;
    while (result == BP_OK && !daemon->stopping) {
        bool grain_anim = daemon->display_count > 0 && bp_win_fx_has_grain(daemon->displays[0].fx);
        bool scene_anim = false;
        if (daemon->mode == BP_MODE_SCENE) {
            for (int i = 0; i < daemon->display_count; i++) {
                if (bp_win_scene_is_animated(daemon->displays[i].scene)) { scene_anim = true; break; }
            }
        }
        bool img_anim = daemon->mode == BP_MODE_IMAGE && grain_anim;
        bool static_frame = (daemon->mode == BP_MODE_IMAGE && !img_anim) ||
            (daemon->mode == BP_MODE_SCENE && !grain_anim && !scene_anim);
        bool render_frame = daemon->display_count > 0 && (daemon->transition.started_us ||
            (!static_frame && daemon->mode != BP_MODE_IDLE && daemon->mode != BP_MODE_WEB));
        int32_t clamped_fps = daemon->fps_limit < 15 ? 15 : (daemon->fps_limit > 120 ? 120 : daemon->fps_limit);
        int64_t fps = (img_anim || (daemon->mode == BP_MODE_SCENE && grain_anim && !scene_anim)) ? 24 : clamped_fps;
        uint64_t interval = 1000000ULL / (uint64_t)fps;
        uint64_t now_wait = bp_win_now_us();
        bool has_deadline = false;
        uint64_t wait_us = 0;
        if (render_frame) {
            uint64_t elapsed_frame = now_wait >= last_frame ? now_wait - last_frame : 0;
            wait_us = elapsed_frame >= interval ? 0 : (interval - elapsed_frame);
            has_deadline = true;
        }
        if (duration_sec > 0) {
            uint64_t total_us = (uint64_t)duration_sec * 1000000ULL;
            uint64_t elapsed_run = now_wait >= started ? now_wait - started : 0;
            uint64_t remain_us = elapsed_run >= total_us ? 0 : (total_us - elapsed_run);
            if (!has_deadline || remain_us < wait_us) wait_us = remain_us;
            has_deadline = true;
        }
        DWORD timeout = (has_deadline && wait_us == 0) ? 0u : INFINITE;
        DWORD wait_count = 1;
        HANDLE waits[2] = { daemon->wake_event, daemon->frame_timer };
        if (daemon->frame_timer) {
            if (has_deadline && wait_us > 0) {
                LARGE_INTEGER due;
                due.QuadPart = -(int64_t)(wait_us * 10ULL);
                if (SetWaitableTimer(daemon->frame_timer, &due, 0, NULL, NULL, 0)) wait_count = 2;
                else timeout = (DWORD)((wait_us + 999ULL) / 1000ULL);
            } else {
                CancelWaitableTimer(daemon->frame_timer);
            }
        } else if (has_deadline && wait_us > 0) {
            timeout = (DWORD)((wait_us + 999ULL) / 1000ULL);
        }
        DWORD wait = MsgWaitForMultipleObjectsEx(wait_count, waits, timeout,
            QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        if (wait == WAIT_FAILED) { result = BP_ERR_IO; break; }
        MSG msg;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) { daemon->stopping = true; break; }
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        bp_win_daemon_drain_ipc(daemon);
        if (daemon->stopping) break;
        if (daemon->need_reattach || daemon->need_sync) {
            daemon->need_sync = false;
            BpErr sync = bp_win_daemon_sync_displays(daemon);
            if (sync != BP_OK) {
                daemon->need_reattach = false;
                fprintf(stderr, "rastra: display sync failed: %d\n", sync);
            }
        }
        bool finished = daemon->transition.started_us && bp_win_transition_ready(daemon);
        if (daemon->need_policy) { daemon->need_policy = false; bp_win_daemon_refresh_pause(daemon); }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        if (daemon->mode == BP_MODE_IDLE) continue;
        // An IPC wake can complete a transition or switch to static before the next tick.
        bool dirty = finished;
        for (int i = 0; i < daemon->display_count && !dirty; i++)
            dirty = (daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) && daemon->displays[i].image_dirty;
        if (!dirty && render_frame && now - last_frame < interval) continue;
        last_frame = now;
        float time_sec = (float)((now - started) / 1000000.0);
        for (int i = 0; i < daemon->display_count; i++) {
            BpWinDisplay *d = &daemon->displays[i];
            if (d->paused || daemon->mode == BP_MODE_WEB) continue;
            if ((daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) &&
                !d->image_dirty && !bp_win_fx_has_grain(d->fx) && !d->transition_snapshot &&
                !(daemon->mode == BP_MODE_SCENE && bp_win_scene_is_animated(d->scene))) continue;
            uint64_t render_start = bp_win_now_us();
            BpErr draw = BP_OK; bool video_drawn = false;
            if (daemon->mode == BP_MODE_SHADER && d->shader) draw = bp_win_shader_draw(d->shader, time_sec);
            else if (daemon->mode == BP_MODE_VIDEO && d->media) {
                bp_win_media_on_tick(d->media); draw = bp_win_media_draw(d->media, time_sec, &video_drawn);
            } else if (daemon->mode == BP_MODE_SCENE && d->scene) draw = bp_win_scene_draw(d->scene, time_sec);
            else if (daemon->mode == BP_MODE_IMAGE) draw = bp_win_image_draw_time(d, time_sec);
            if (draw == BP_OK && (daemon->mode != BP_MODE_VIDEO || video_drawn)) draw = bp_win_display_present(d);
            if (draw == BP_OK && (daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE)) d->image_dirty = false;
            if (draw == BP_OK) { daemon->render_us += bp_win_now_us() - render_start; daemon->frames++; }
            else if (draw == BP_ERR_DEVICE_LOST) {
                d->device_lost = true;
                BpErr recovery = bp_win_daemon_apply(daemon);
                if (recovery != BP_OK) fprintf(stderr, "rastra: display recovery failed: %d\n", recovery);
                break;
            }
        }
    }
    return result;
}
