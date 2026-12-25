#include "bp_win_internal.h"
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
        bool img_anim = daemon->mode == BP_MODE_IMAGE && grain_anim;
        bool static_frame = (daemon->mode == BP_MODE_IMAGE && !img_anim) ||
            (daemon->mode == BP_MODE_SCENE && !grain_anim);
        bool render_frame = daemon->display_count > 0 && !static_frame &&
            (daemon->mode == BP_MODE_SHADER || daemon->mode == BP_MODE_VIDEO || daemon->mode == BP_MODE_SCENE ||
             img_anim || daemon->transition.started_us);
        int64_t fps = grain_anim ? 24 : daemon->fps_limit;
        uint64_t interval = fps > 0 ? 1000000ULL / (uint64_t)fps : 0;
        DWORD timeout = render_frame && (!interval || bp_win_now_us() - last_frame >= interval) ? 0u : INFINITE;
        if (daemon->frame_timer) {
            LARGE_INTEGER due = {0};
            if (duration_sec > 0) {
                int64_t remain = (int64_t)((uint64_t)duration_sec * 10000000ULL) - (int64_t)((bp_win_now_us() - started) / 100u);
                due.QuadPart = remain > 0 ? -remain : -1;
            }
            if (!SetWaitableTimer(daemon->frame_timer, &due, 0, NULL, NULL, 0)) result = BP_ERR_IO;
        }
        HANDLE waits[2] = { daemon->wake_event, daemon->frame_timer };
        DWORD wait = MsgWaitForMultipleObjectsEx(daemon->frame_timer ? 2 : 1, waits, timeout,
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
            if (daemon->mode != BP_MODE_IDLE) (void)bp_win_daemon_apply(daemon);
            else (void)bp_win_daemon_sync_displays(daemon);
        }
        if (daemon->transition.started_us) bp_win_transition_ready(daemon);
        if (daemon->need_policy) { daemon->need_policy = false; bp_win_daemon_refresh_pause(daemon); }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        if (daemon->mode == BP_MODE_IDLE) continue;
        if (render_frame && interval && now - last_frame < interval) continue;
        last_frame = now;
        float time_sec = (float)((now - started) / 1000000.0);
        for (int i = 0; i < daemon->display_count; i++) {
            BpWinDisplay *d = &daemon->displays[i];
            if (d->paused || daemon->mode == BP_MODE_WEB) continue;
            if ((daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) &&
                !d->image_dirty && !bp_win_fx_has_grain(d->fx) && !d->transition_snapshot) continue;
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
            else if (draw == BP_ERR_DEVICE_LOST) { d->device_lost = true; (void)bp_win_daemon_apply(daemon); break; }
        }
    }
    return result;
}
