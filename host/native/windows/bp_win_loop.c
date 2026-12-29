#include "bp_win_private.h"
#include "bp_win_util.h"
#include <stdio.h>

#define BP_WIN_COMPILER_IDLE_MS 2000ULL
#define BP_WIN_TRIM_SETTLE_US 2000000ULL
#define BP_WIN_ACTIVE_TRIM_SETTLE_US 5000000ULL
#define BP_WIN_ACTIVE_POLICY_US 1000000ULL
#define BP_WIN_VIDEO_HEALTH_US 250000ULL
#define BP_WIN_MAX_WAIT_US 3600000000ULL

static int bp_win_display_limit(const BpWinDaemon *daemon) {
    if (!daemon || daemon->display_count <= 0) return 0;
    return daemon->display_count < BP_WIN_MAX_MONITORS ? daemon->display_count : BP_WIN_MAX_MONITORS;
}

static void bp_win_daemon_drain_ipc(BpWinDaemon *daemon) {
    AcquireSRWLockExclusive(&daemon->lock);
    BpWinIpcCall *call = daemon->pending_ipc;
    daemon->pending_ipc = NULL;
    ReleaseSRWLockExclusive(&daemon->lock);
    if (!call) return;
    call->result = bp_win_daemon_handle_request(daemon, call->line, call->line_len,
        call->response, call->response_cap, &call->response_len);
    SetEvent(call->done_event);
    bp_win_ipc_call_release(call);
}

static void bp_win_mark_all_devices_lost(BpWinDaemon *daemon, ID3D11Device *dead) {
    int n = bp_win_display_limit(daemon);
    for (int i = 0; i < n; i++) {
        BpWinDisplay *disp = &daemon->displays[i];
        disp->device_lost = true;
        if (disp->transition_snapshot) {
            ID3D11Texture2D_Release(disp->transition_snapshot);
            disp->transition_snapshot = NULL;
        }
        disp->transition_capture = false;
    }
    daemon->transition.started_us = 0;
    bp_win_transition_shutdown();
    bp_host_preview_release();
    bp_win_shared_device_invalidate(dead);
}

static bool bp_win_loop_is_static_idle(const BpWinDaemon *daemon, uint64_t recover_at_us) {
    if (recover_at_us > 0 || daemon->transition.started_us || daemon->need_reattach ||
        daemon->need_sync) return false;
    bool fx_anim = bp_win_daemon_fx_animated(daemon);
    bool scene_anim = false, any_unpaused = false;
    int n = bp_win_display_limit(daemon);
    for (int i = 0; i < n; i++) {
        const BpWinDisplay *d = &daemon->displays[i];
        if (!d->paused) {
            any_unpaused = true;
            if ((daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) && d->image_dirty) return false;
        }
        if (daemon->mode == BP_MODE_SCENE && bp_win_scene_is_animated(d->scene)) scene_anim = true;
    }
    if (!any_unpaused || n == 0 || daemon->mode == BP_MODE_IDLE ||
        daemon->mode == BP_MODE_WEB) return true;
    bool img_anim = daemon->mode == BP_MODE_IMAGE && fx_anim;
    return (daemon->mode == BP_MODE_IMAGE && !img_anim) ||
        (daemon->mode == BP_MODE_SCENE && !fx_anim && !scene_anim);
}

static void bp_win_clamp_wait(bool *has_deadline, uint64_t *wait_us, uint64_t candidate_us) {
    if (!*has_deadline || candidate_us < *wait_us) {
        *wait_us = candidate_us;
        *has_deadline = true;
    }
}

BpErr bp_win_daemon_run_loop(BpWinDaemon *daemon, uint64_t started, int32_t duration_sec) {
    uint64_t last_frame = started;
    uint64_t recover_at_us = 0;
    uint64_t recover_backoff_us = 100000ULL;
    uint64_t trim_at_us = 0, active_trim_at_us = 0, last_policy_us = started, display_epoch = 0;
    bool trimmed = false, active_trimmed = false;
    BpErr last_draw_err[BP_WIN_MAX_MONITORS] = {0};
    BpErr result = BP_OK;
    while (result == BP_OK && !daemon->stopping) {
        bool fx_anim = bp_win_daemon_fx_animated(daemon);
        bool scene_anim = false, video_frame_server = false;
        bool any_unpaused = false;
        bool any_dirty = false;
        int n_disp = bp_win_display_limit(daemon);
        for (int i = 0; i < n_disp; i++) {
            const BpWinDisplay *d = &daemon->displays[i];
            if (!d->paused) {
                any_unpaused = true;
                if ((daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) &&
                    d->image_dirty) any_dirty = true;
                if (daemon->mode == BP_MODE_VIDEO && bp_win_media_frame_server(d->media))
                    video_frame_server = true;
            }
            if (daemon->mode == BP_MODE_SCENE && bp_win_scene_is_animated(d->scene)) scene_anim = true;
        }
        bool img_anim = daemon->mode == BP_MODE_IMAGE && fx_anim;
        bool static_frame = (daemon->mode == BP_MODE_IMAGE && !img_anim) ||
            (daemon->mode == BP_MODE_SCENE && !fx_anim && !scene_anim);
        bool render_frame = any_unpaused && n_disp > 0 &&
            (daemon->transition.started_us ||
             (!static_frame && daemon->mode != BP_MODE_IDLE && daemon->mode != BP_MODE_WEB));
        int32_t clamped_fps = daemon->fps_limit < 15 ? 15 : (daemon->fps_limit > 120 ? 120 : daemon->fps_limit);
        bool spatial_fx = bp_win_fx_bytes_spatial_animated(daemon->fx_params, daemon->fx_params_len);
        int32_t spatial_fps = clamped_fps < 60 ? clamped_fps : 60;
        int64_t fps = (img_anim || (daemon->mode == BP_MODE_SCENE && fx_anim && !scene_anim))
            ? (spatial_fx ? spatial_fps : 24) : clamped_fps;
        uint64_t interval = (daemon->mode == BP_MODE_VIDEO && !video_frame_server && !daemon->transition.started_us)
            ? BP_WIN_VIDEO_HEALTH_US : (1000000ULL / (uint64_t)fps);
        uint64_t now_wait = bp_win_now_us();
        bool static_idle = bp_win_loop_is_static_idle(daemon, recover_at_us);
        if (!static_idle) {
            trimmed = false;
            trim_at_us = 0;
            if (render_frame && !daemon->transition.started_us && !active_trimmed && active_trim_at_us == 0) {
                active_trim_at_us = now_wait + BP_WIN_ACTIVE_TRIM_SETTLE_US;
            }
        } else {
            active_trim_at_us = 0;
            if (!trimmed && trim_at_us == 0) trim_at_us = now_wait + BP_WIN_TRIM_SETTLE_US;
        }
        bool has_deadline = false;
        uint64_t wait_us = 0;
        if (recover_at_us > 0) {
            bp_win_clamp_wait(&has_deadline, &wait_us, now_wait >= recover_at_us ? 0 : (recover_at_us - now_wait));
        } else if (render_frame) {
            uint64_t elapsed_frame = now_wait >= last_frame ? now_wait - last_frame : 0;
            bp_win_clamp_wait(&has_deadline, &wait_us, elapsed_frame >= interval ? 0 : (interval - elapsed_frame));
            if (daemon->pause_fs) {
                uint64_t elapsed_pol = now_wait >= last_policy_us ? now_wait - last_policy_us : 0;
                bp_win_clamp_wait(&has_deadline, &wait_us,
                    elapsed_pol >= BP_WIN_ACTIVE_POLICY_US ? 0 : (BP_WIN_ACTIVE_POLICY_US - elapsed_pol));
            }
        } else if (any_dirty) {
            bp_win_clamp_wait(&has_deadline, &wait_us, 0);
        }
        if (daemon->need_policy) {
            uint64_t pol_wait = (daemon->policy_due_us == 0 || now_wait >= daemon->policy_due_us)
                ? 0 : (daemon->policy_due_us - now_wait);
            bp_win_clamp_wait(&has_deadline, &wait_us, pol_wait);
        }
        if ((daemon->need_sync || daemon->need_reattach) && daemon->sync_due_us > 0) {
            bp_win_clamp_wait(&has_deadline, &wait_us,
                now_wait >= daemon->sync_due_us ? 0 : (daemon->sync_due_us - now_wait));
        }
        if (daemon->transition.started_us && !any_unpaused) {
            uint64_t end = daemon->transition.started_us +
                (daemon->transition.flywheel_ms + daemon->transition.duration_ms) * 1000ULL;
            bp_win_clamp_wait(&has_deadline, &wait_us, end > now_wait ? end - now_wait : 0);
        }
        if (trim_at_us > 0 && !daemon->need_policy) {
            bp_win_clamp_wait(&has_deadline, &wait_us, now_wait >= trim_at_us ? 0 : (trim_at_us - now_wait));
        }
        uint64_t comp_wait_ms = bp_win_compiler_unload_wait_ms(BP_WIN_COMPILER_IDLE_MS);
        if (comp_wait_ms != UINT64_MAX) {
            uint64_t comp_wait_us = comp_wait_ms > UINT64_MAX / 1000ULL ? UINT64_MAX : comp_wait_ms * 1000ULL;
            bp_win_clamp_wait(&has_deadline, &wait_us, comp_wait_us);
        }
        uint64_t gfx_wait_ms = bp_win_graphics_expire_wait_ms();
        if (gfx_wait_ms != UINT64_MAX) {
            uint64_t gfx_wait_us = gfx_wait_ms > UINT64_MAX / 1000ULL ? UINT64_MAX : gfx_wait_ms * 1000ULL;
            bp_win_clamp_wait(&has_deadline, &wait_us, gfx_wait_us);
        }
        if (duration_sec > 0) {
            uint64_t total_us = (uint64_t)duration_sec * 1000000ULL;
            uint64_t elapsed_run = now_wait >= started ? now_wait - started : 0;
            uint64_t remain_us = elapsed_run >= total_us ? 0 : (total_us - elapsed_run);
            bp_win_clamp_wait(&has_deadline, &wait_us, remain_us);
        }
        if (has_deadline && wait_us > BP_WIN_MAX_WAIT_US) wait_us = BP_WIN_MAX_WAIT_US;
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
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        bp_win_daemon_drain_ipc(daemon);
        if (daemon->stopping) break;
        bool sync_failed = false;
        if (recover_at_us == 0 && (daemon->need_reattach || daemon->need_sync)) {
            uint64_t sync_now = bp_win_now_us();
            if (daemon->sync_due_us == 0 || sync_now >= daemon->sync_due_us) {
                bool force_reattach = daemon->need_reattach;
                daemon->need_sync = false;
                daemon->sync_due_us = 0;
                BpErr sync = bp_win_daemon_sync_displays(daemon);
                if (sync != BP_OK) {
                    sync_failed = true;
                    // Explorer may broadcast TaskbarCreated before WorkerW exists.
                    if (force_reattach || daemon->active_target[0])
                        recover_at_us = bp_win_now_us() + recover_backoff_us;
                    daemon->need_sync = false;
                    daemon->need_reattach = false;
                    fprintf(stderr, "rastra: display sync failed: %d\n", sync);
                } else {
                    recover_at_us = 0;
                    recover_backoff_us = 100000ULL;
                }
            }
        }
        bool epoch_changed = display_epoch != daemon->display_epoch;
        if (epoch_changed) {
            display_epoch = daemon->display_epoch;
            if (!sync_failed) {
                recover_at_us = 0;
                recover_backoff_us = 100000ULL;
            }
            trimmed = false;
            trim_at_us = 0;
            active_trimmed = false;
            active_trim_at_us = 0;
            last_policy_us = bp_win_now_us();
            memset(last_draw_err, 0, sizeof(last_draw_err));
        }
        bool finished = daemon->transition.started_us && bp_win_transition_ready(daemon);
        if (finished) { active_trimmed = false; active_trim_at_us = 0; }
        uint64_t pol_now = bp_win_now_us();
        bool run_policy = false;
        if (daemon->need_policy && (daemon->policy_due_us == 0 || pol_now >= daemon->policy_due_us)) {
            daemon->need_policy = false;
            daemon->policy_due_us = 0;
            run_policy = true;
        } else if (render_frame && daemon->pause_fs &&
                   pol_now >= last_policy_us && pol_now - last_policy_us >= BP_WIN_ACTIVE_POLICY_US) {
            run_policy = true;
        }
        if (run_policy) {
            bp_win_daemon_refresh_pause(daemon);
            last_policy_us = bp_win_now_us();
        }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now >= started && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        bool compiler_unloaded = bp_win_compiler_maybe_unload(BP_WIN_COMPILER_IDLE_MS);
        bool gfx_expired = bp_win_graphics_expire(false);
        if (!bp_win_loop_is_static_idle(daemon, recover_at_us)) {
            trimmed = false; trim_at_us = 0;
            if (render_frame && !daemon->transition.started_us && recover_at_us == 0 &&
                (compiler_unloaded || (!active_trimmed && active_trim_at_us > 0 && now >= active_trim_at_us))) {
                if (daemon->mode != BP_MODE_IMAGE) bp_win_image_cache_trim();
                if (daemon->mode == BP_MODE_VIDEO) bp_win_device_trim_dxgi(); else bp_win_device_trim();
                bp_win_trim_working_set();
                active_trimmed = true; active_trim_at_us = 0;
            }
        } else if (daemon->need_policy) {
            if (compiler_unloaded || gfx_expired) { trimmed = false; if (trim_at_us == 0) trim_at_us = now; }
        } else if (compiler_unloaded || gfx_expired || (!trimmed && trim_at_us > 0 && now >= trim_at_us)) {
            bp_win_graphics_expire(false); bp_win_image_cache_trim();
            if (daemon->mode == BP_MODE_VIDEO) bp_win_device_trim_dxgi(); else bp_win_device_trim();
            bp_win_trim_working_set();
            trimmed = true; trim_at_us = 0;
        }
        if (daemon->mode == BP_MODE_IDLE) { recover_at_us = 0; continue; }
        if (recover_at_us > 0) {
            if (now < recover_at_us) continue;
            BpErr rec = bp_win_daemon_apply(daemon);
            if (rec == BP_OK) {
                recover_at_us = 0;
                recover_backoff_us = 100000ULL;
            } else {
                fprintf(stderr, "rastra: display recovery retry failed: %d\n", rec);
                if (recover_backoff_us < 2000000ULL) recover_backoff_us *= 2ULL;
                recover_at_us = bp_win_now_us() + recover_backoff_us;
                continue;
            }
        }
        if (epoch_changed && !finished) { last_frame = now; continue; }
        int cur_disp = bp_win_display_limit(daemon);
        bool dirty = finished;
        for (int i = 0; i < cur_disp && !dirty; i++) {
            dirty = (daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) &&
                daemon->displays[i].image_dirty;
        }
        if (!dirty && render_frame && now >= last_frame && now - last_frame < interval) continue;
        last_frame = now;
        float time_sec = now >= started ? (float)((now - started) / 1000000.0) : 0.0f;
        bool disp_fx_anim = bp_win_fx_bytes_animated(daemon->fx_params, daemon->fx_params_len);
        for (int i = 0; i < cur_disp; i++) {
            BpWinDisplay *d = &daemon->displays[i];
            if (bp_win_display_is_static(d) || d->paused || daemon->mode == BP_MODE_WEB) continue;
            bool local_fx_anim = bp_win_fx_has_grain(d->fx) || (bp_win_fx_is_active(d->fx) && disp_fx_anim);
            if ((daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE) &&
                !d->image_dirty && !local_fx_anim && !d->transition_snapshot &&
                !(daemon->mode == BP_MODE_SCENE && bp_win_scene_is_animated(d->scene))) continue;
            uint64_t render_start = bp_win_now_us();
            BpErr draw = BP_OK;
            bool video_drawn = false;
            if (daemon->mode == BP_MODE_SHADER && d->shader) draw = bp_win_shader_draw(d->shader, time_sec);
            else if (daemon->mode == BP_MODE_VIDEO && d->media) {
                bp_win_media_on_tick(d->media);
                draw = bp_win_media_draw(d->media, time_sec, &video_drawn);
            } else if (daemon->mode == BP_MODE_SCENE && d->scene) draw = bp_win_scene_draw(d->scene, time_sec);
            else if (daemon->mode == BP_MODE_IMAGE) draw = bp_win_image_draw_time(d, time_sec);
            if (draw == BP_OK && daemon->mode == BP_MODE_VIDEO && !video_drawn) { last_draw_err[i] = BP_OK; continue; }
            if (draw == BP_OK) draw = bp_win_display_present(d);
            if (draw == BP_ERR_TIMEOUT) continue;
            if (draw == BP_OK && (daemon->mode == BP_MODE_IMAGE || daemon->mode == BP_MODE_SCENE)) {
                d->image_dirty = false;
            }
            if (draw == BP_OK) {
                last_draw_err[i] = BP_OK;
                daemon->render_us += bp_win_now_us() - render_start;
                d->presented_time = time_sec;
                daemon->frames++;
                trimmed = false;
                trim_at_us = 0;
            } else if (draw == BP_ERR_DEVICE_LOST) {
                bp_win_mark_all_devices_lost(daemon, d->device);
                BpErr recovery = bp_win_daemon_apply(daemon);
                if (recovery != BP_OK) {
                    fprintf(stderr, "rastra: display recovery failed: %d\n", recovery);
                    recover_backoff_us = 100000ULL;
                    recover_at_us = bp_win_now_us() + recover_backoff_us;
                }
                break;
            } else if (last_draw_err[i] != draw) {
                last_draw_err[i] = draw;
                fprintf(stderr, "rastra: display %d draw failed: %d\n", i, draw);
            }
        }
    }
    return result;
}
