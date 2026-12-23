//! Callback wiring for the workbench window.
//!
//! Every `ui.on_*` registration lives here, grouped by the part of the window it
//! serves. `main` keeps process setup, the background task pump and the event
//! loop; the handlers borrow `App` through the shared `Rc<RefCell<App>>` they are
//! given and upgrade a weak window handle, so they stay independent of each other.

use crate::*;
use std::cell::RefCell;
use std::rc::Rc;

fn fork_fast_chat_session(
    state: &mut App,
    ui: &AppWindow,
    max_turn_id: Option<i32>,
) {
    state.save_active_local_blocks();
    let active_key = state.active_key.clone();
    let chat_model = state.effective_chat_model().to_string();
    let chat_effort = state.effective_chat_effort().to_string();
    let approval_mode = state.settings.approval_mode.clone();
    let known_models = state.kilo_free_models.clone();
    let cached_models = state.cached_acp_models.clone();

    let (ws, snapshot_blocks, mut fc_hist, later_user_turns) = {
        let rt = state.active_rt();
        let blocks: Vec<TranscriptBlock> = rt
            .blocks
            .iter()
            .filter(|b| match max_turn_id {
                Some(max_tid) => b.turn_id == 0 || b.turn_id <= max_tid,
                None => true,
            })
            .cloned()
            .collect();
        let later = match max_turn_id {
            Some(max_tid) => rt
                .blocks
                .iter()
                .filter(|b| b.kind == 0 && b.turn_id > max_tid)
                .count(),
            None => 0,
        };
        let hist = rt
            .fast_chat
            .as_ref()
            .map(|fc| fc.export_history())
            .unwrap_or_else(|| {
                state
                    .store
                    .sessions
                    .iter()
                    .find(|s| s.id == active_key)
                    .map(|s| s.fast_chat_history.clone())
                    .unwrap_or_default()
            });
        (rt.cwd.clone(), blocks, hist, later)
    };
    if later_user_turns > 0 {
        drop_last_user_turns_from_history(&mut fc_hist, later_user_turns);
    }

    let protected = state.protected_session_ids();
    let ws_str = ws.display().to_string();
    let idx = state
        .store
        .create_in_workspace_protected(&ws_str, &protected);
    state.active = idx;
    let new_id = state
        .store
        .sessions
        .get(idx)
        .map(|s| s.id.clone())
        .unwrap_or_default();
    state.active_key = new_id.clone();
    state.set_session_workspace_mode(&new_id, true);
    if let Some(sess) = state.store.sessions.iter_mut().find(|s| s.id == new_id) {
        sess.fast_chat_history = fc_hist.clone();
    }

    state.work_seq += 1;
    let fork_block_id = format!("fork_{}", state.work_seq);
    let max_tid = snapshot_blocks.iter().map(|b| b.turn_id).max().unwrap_or(0);
    let mut new_rt = SessionRuntime::new(new_id.clone(), ws, false);
    new_rt.blocks = snapshot_blocks;
    new_rt.current_turn_id = max_tid;
    new_rt.ui_mode = "chat".to_string();
    new_rt.supports_steering = false;
    new_rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
    new_rt.config.models = cached_models;
    new_rt.config.current_model = chat_model.clone();
    new_rt.config.current_effort = chat_effort.clone();
    if !fc_hist.is_empty() {
        ensure_fast_chat_handle(
            &mut new_rt,
            &chat_model,
            &chat_effort,
            &approval_mode,
            &known_models,
            &fc_hist,
        );
    }
    push_block_rt(
        &mut new_rt,
        TranscriptBlock {
            id: fork_block_id,
            kind: 7,
            title: String::new(),
            subtitle: String::new(),
            file_path: String::new(),
            body: match max_turn_id {
                Some(t) => format!("Branched Fast Chat conversation at turn {t}"),
                None => "Branched Fast Chat conversation".to_string(),
            },
            expanded: false,
            running: false,
            failed: false,
            diff_added: 0,
            diff_removed: 0,
            turn_id: 0,
        },
    );
    state.runtimes.insert(new_id.clone(), new_rt);
    state.ensure_tab_open(&new_id);
    state.record_history(&new_id);
    state.save_active_local_blocks();
    state.persist_sessions();
    state.transcript_fingerprint.set(None);
    sync_config_to_ui(ui, state);
    sync_active_session_bar(ui, state);
}

pub fn wire_navigation(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Navigation, Tabs & Code/Chat Mode ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_go_home(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_settings_open(false);
        let reuse_idx = {
            let state = app.borrow();
            let active_rt = state.active_rt();
            if active_rt.blocks.is_empty() && !active_rt.turns.active {
                Some(state.active)
            } else {
                let ws_str = state.settings.workspace().display().to_string();
                state.store.sessions.iter().position(|s| {
                    !s.archived
                        && s.cwd.eq_ignore_ascii_case(&ws_str)
                        && s.name.trim() == "New chat"
                        && s.messages.is_empty()
                })
            }
        };
        if let Some(idx) = reuse_idx {
            let mut state = app.borrow_mut();
            if idx != state.active {
                switch_to_session(&mut state, &ui, idx, true);
            }
            drop(state);
            ui.set_composer_focus_tick(ui.get_composer_focus_tick() + 1);
            ui.set_status("Home".into());
            refresh(&ui, &app.borrow());
        } else {
            ui.invoke_new_session();
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_nav_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.nav_cursor > 0 {
            state.nav_cursor -= 1;
            if let Some(sid) = state.nav_history.get(state.nav_cursor).cloned() {
                if let Some(idx) = state.store.sessions.iter().position(|s| s.id == sid) {
                    switch_to_session(&mut state, &ui, idx, false);
                }
            }
        }
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_nav_forward(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.nav_cursor + 1 < state.nav_history.len() {
            state.nav_cursor += 1;
            if let Some(sid) = state.nav_history.get(state.nav_cursor).cloned() {
                if let Some(idx) = state.store.sessions.iter().position(|s| s.id == sid) {
                    switch_to_session(&mut state, &ui, idx, false);
                }
            }
        }
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_regenerate_last_reply(move || {
        let Some(ui) = weak.upgrade() else { return };
        let last_prompt = {
            let mut state = app.borrow_mut();
            if state.active_rt().turns.active {
                return;
            }
            let active_key = state.active_key.clone();
            let (prompt_opt, had_live_fc) = {
                let rt = state.active_rt_mut();
                if let Some(pos) = rt.blocks.iter().rposition(|b| b.kind == 0 && !b.body.trim().is_empty()) {
                    let turn = rt.blocks[pos].turn_id;
                    if turn <= 0 {
                        (None, false)
                    } else {
                        let text = rt.blocks[pos].body.clone();
                        let dropped_ids: HashSet<String> = rt
                            .blocks
                            .iter()
                            .filter(|b| b.turn_id >= turn)
                            .map(|b| b.id.clone())
                            .collect();
                        rt.blocks.retain(|b| b.turn_id < turn);
                        rt.block_feedback.retain(|id, _| !dropped_ids.contains(id));
                        if rt.blocks.is_empty() {
                            rt.artifacts.clear();
                            rt.web_sources.clear();
                            rt.active_artifact_id.clear();
                        }
                        rt.followups.clear();
                        let live_fc = if let Some(fc) = rt.fast_chat.as_ref() {
                            let mut hist = fc.export_history();
                            drop_last_user_turns_from_history(&mut hist, 1);
                            fc.set_history(hist);
                            true
                        } else {
                            false
                        };
                        (Some(text), live_fc)
                    }
                } else {
                    (None, false)
                }
            };
            if prompt_opt.is_some() {
                // Restored session before first prompt has `rt.fast_chat == None`: truncate persisted history too.
                if !had_live_fc {
                    if let Some(sess) = state.store.sessions.iter_mut().find(|s| s.id == active_key) {
                        drop_last_user_turns_from_history(&mut sess.fast_chat_history, 1);
                    }
                }
                state.save_active_local_blocks();
                state.persist_sessions();
            }
            prompt_opt
        };
        if let Some(prompt) = last_prompt {
            refresh(&ui, &app.borrow());
            start_prompt_turn(&app, &ui, &prompt);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_send_plan_to_code(move |plan_raw| {
        let Some(ui) = weak.upgrade() else { return };
        let plan_md = plan_raw.to_string();
        let has_plan = !plan_md.trim().is_empty();
        {
            let mut state = app.borrow_mut();
            // Save the original Chat session without mutating its mode, blocks, or runtime.
            state.save_active_local_blocks();
            let ws = state.settings.workspace();
            // Switch global UI mode to Code without changing the original Chat session's workspace_mode.
            set_code_chat_mode(&mut state, &ui, 0, false);
            // Always create a brand-new Code session (never reuse an empty Chat session).
            open_new_session_in(
                &mut state,
                &ui,
                ws,
                "Plan ready in a new Code session — review and press Enter to run",
            );
            let new_sid = state.active_key.clone();
            let code_ui_mode = state.code_ui_mode.clone();
            state.set_session_workspace_mode(&new_sid, false);
            if let Some(rt) = state.runtime_mut(&new_sid) {
                if rt.ui_mode.eq_ignore_ascii_case("chat") {
                    rt.ui_mode = code_ui_mode;
                }
            }
            state.persist_sessions();
        }
        if has_plan {
            // Preserve 100% raw Markdown verbatim in the Code composer.
            ui.set_composer(plan_md.into());
            ui.set_composer_focus_tick(ui.get_composer_focus_tick() + 1);
            ui.set_status("Plan copied to a new Code session — review and press Enter to run".into());
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_open_chat_artifact(move |art_id| {
        let Some(ui) = weak.upgrade() else { return };
        let id = art_id.to_string();
        {
            let mut state = app.borrow_mut();
            if !id.is_empty() {
                state.active_rt_mut().active_artifact_id = id;
            }
            if !state.open_right_tabs.contains(&7) {
                state.open_right_tabs.push(7);
            }
            state.right_tab = 7;
            state.aux_open = true;
            ui.set_right_tab(7);
            ui.set_aux_open(true);
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_download_chat_artifact(move |art_id| {
        let Some(ui) = weak.upgrade() else { return };
        let id = art_id.to_string();
        let (art, tx) = {
            let s = app.borrow();
            (
                s.active_rt().artifacts.iter().find(|a| a.id == id).cloned(),
                s.bg_tx.clone(),
            )
        };
        let Some(art) = art else {
            show_notice(&ui, "Artifact not found", true);
            return;
        };
        let ext = match art.kind.as_str() {
            "html" => "html",
            "svg" => "svg",
            "mermaid" => "mmd",
            "csv" => "csv",
            "json" => "json",
            _ => "md",
        };
        let fname = core::workspace::sanitize_export_filename(&art.title, ext, "artifact");
        let content = art.content.into_bytes();
        std::thread::spawn(move || {
            let result = match core::workspace::save_file(&fname, "Save artifact snapshot") {
                Some(path) => std::fs::write(&path, &content)
                    .map(|()| Some(path))
                    .map_err(|e| e.to_string()),
                None => Ok(None),
            };
            let _ = tx.send(BgTaskEvent::SaveFileDone {
                label: "artifact".to_string(),
                result,
            });
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_export_chat_markdown(move || {
        let Some(_ui) = weak.upgrade() else { return };
        let (title, md, tx) = {
            let s = app.borrow();
            let rt = s.active_rt();
            let title = s
                .store
                .sessions
                .get(s.active)
                .map(|x| x.name.clone())
                .unwrap_or_else(|| "chat".to_string());
            let mut out = format!("# {title}\n\n");
            for b in &rt.blocks {
                match b.kind {
                    0 => out.push_str(&format!("## You\n\n{}\n\n", b.body.trim())),
                    3 => out.push_str(&format!("## Wiggle\n\n{}\n\n", b.body.trim())),
                    _ => {}
                }
            }
            if !rt.artifacts.is_empty() {
                out.push_str("---\n\n## Artifacts\n\n");
                for a in &rt.artifacts {
                    let mut max_run = 0usize;
                    let mut cur_run = 0usize;
                    for b in a.content.bytes() {
                        if b == b'`' {
                            cur_run += 1;
                            if cur_run > max_run {
                                max_run = cur_run;
                            }
                        } else {
                            cur_run = 0;
                        }
                    }
                    let fence = "`".repeat(max_run.max(2) + 1);
                    out.push_str(&format!(
                        "### {} ({})\n\n{}{}\n{}\n{}\n\n",
                        a.title, a.kind, fence, a.kind, a.content, fence
                    ));
                }
            }
            (title, out, s.bg_tx.clone())
        };
        let fname = core::workspace::sanitize_export_filename(&title, "md", "wiggle-chat");
        let content = md.into_bytes();
        std::thread::spawn(move || {
            let result = match core::workspace::save_file(&fname, "Export chat as Markdown") {
                Some(path) => std::fs::write(&path, &content)
                    .map(|()| Some(path))
                    .map_err(|e| e.to_string()),
                None => Ok(None),
            };
            let _ = tx.send(BgTaskEvent::SaveFileDone {
                label: "chat export".to_string(),
                result,
            });
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_code_chat_mode(move |mode| {
        let Some(ui) = weak.upgrade() else { return };
        let next_mode = if mode == 1 { 1 } else { 0 };
        let mut state = app.borrow_mut();
        if state.code_chat_mode == next_mode {
            let active_key = state.active_key.clone();
            state.set_session_workspace_mode(&active_key, next_mode == 1);
            state.persist_sessions();
            ui.set_code_chat_mode(next_mode);
            return;
        }
        set_code_chat_mode(&mut state, &ui, next_mode, false);

        // Isolate Chat and Code session data: switch to the target mode's latest session
        // (or open a brand-new isolated session) instead of mutating the previous mode's session.
        let want_chat = next_mode == 1;
        let current_matches = state
            .store
            .sessions
            .get(state.active)
            .map(|s| (s.resolved_workspace_mode() == Some(true)) == want_chat)
            .unwrap_or(false);
        if !current_matches {
            let target_idx = state
                .store
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    !s.archived && (s.resolved_workspace_mode() == Some(true)) == want_chat
                })
                .max_by_key(|(_, s)| s.updated_at)
                .map(|(idx, _)| idx);
            if let Some(idx) = target_idx {
                switch_to_session(&mut state, &ui, idx, false);
            } else {
                let ws = if want_chat || !state.settings.has_explicit_project() {
                    PathBuf::new()
                } else {
                    state.settings.workspace()
                };
                if ws.as_os_str().is_empty() {
                    let next_idx = state.store.create_in_workspace("");
                    if let Some(s) = state.store.sessions.get_mut(next_idx) {
                        s.workspace_mode = if want_chat { "chat" } else { "code" }.to_string();
                    }
                    let sid = state.ensure_runtime_for_session(next_idx);
                    state.active = next_idx;
                    state.active_key = sid.clone();
                    state.open_tab_ids = vec![sid];
                    state.persist_sessions();
                } else {
                    open_new_session_in(
                        &mut state,
                        &ui,
                        ws,
                        if want_chat { "New chat" } else { "New thread" },
                    );
                    let new_key = state.active_key.clone();
                    state.set_session_workspace_mode(&new_key, want_chat);
                    state.persist_sessions();
                }
            }
        }

        if next_mode == 1 {
            let chat_model = state.effective_chat_model().to_string();
            let chat_effort = state.effective_chat_effort().to_string();
            let approval_mode = state.settings.approval_mode.clone();
            let known_models = state.kilo_free_models.clone();
            let is_kilo = engine::fast_chat::is_kilo_free_model(&chat_model);
            let acp_steer = state.active_rt().acp_supports_steering;
            {
                let rt = state.active_rt_mut();
                rt.ui_mode = "chat".to_string();
                rt.context_window_tokens = 0;
                if let Some(engine) = rt.engine.as_ref() {
                    engine.set_config("mode", "chat");
                }
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.set_workspace(rt.cwd.clone());
                    fc.set_model(&chat_model);
                    fc.set_effort_str(&chat_effort);
                    fc.set_approval_mode(&approval_mode);
                    fc.set_known_models(known_models);
                }
                if is_kilo {
                    rt.supports_steering = false;
                    rt.config.current_model = chat_model;
                    rt.config.current_effort = chat_effort;
                    rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
                } else {
                    rt.supports_steering = acp_steer;
                }
            }
            state.persist_sessions();
            spawn_kilo_models_refresh(state.bg_tx.clone());
            sync_config_to_ui(&ui, &state);
            sync_active_session_bar(&ui, &state);
            ui.set_status("Chat focus mode · Kilo Fast Chat".into());
            refresh(&ui, &state);
        } else {
            let target_ui_mode = if state.code_ui_mode.is_empty()
                || state.code_ui_mode.eq_ignore_ascii_case("chat")
            {
                "build".to_string()
            } else {
                state.code_ui_mode.clone()
            };
            let engine_mode = if target_ui_mode == "persistent" {
                "build".to_string()
            } else {
                target_ui_mode.clone()
            };
            let restore_model = if !state.code_model.is_empty() {
                state.code_model.clone()
            } else if !state.settings.model.is_empty()
                && !engine::fast_chat::is_kilo_free_model(&state.settings.model)
            {
                state.settings.model.clone()
            } else {
                DEFAULT_MODEL.to_string()
            };
            let restore_effort = if !state.code_effort.is_empty() {
                state.code_effort.clone()
            } else {
                state.settings.effort.clone()
            };
            state.settings.model = restore_model.clone();
            state.settings.effort = restore_effort.clone();
            state.persist_settings();
            state.persist_sessions();

            let acp_steer = state.active_rt().acp_supports_steering;
            {
                let rt = state.active_rt_mut();
                rt.ui_mode = target_ui_mode;
                rt.config.current_mode = engine_mode.clone();
                rt.context_window_tokens = 0;
                rt.supports_steering = acp_steer;
                if !restore_model.is_empty() {
                    rt.config.current_model = restore_model.clone();
                }
                if !restore_effort.is_empty() {
                    rt.config.current_effort = restore_effort.clone();
                }
                if rt.engine.is_none() {
                    let ws = rt.cwd.clone();
                    let init = if rt.is_remote_bound {
                        engine::worker::InitialSession::Load {
                            session_id: rt.session_key.clone(),
                            workspace: ws,
                            model: Some(restore_model.clone()),
                        }
                    } else {
                        engine::worker::InitialSession::New {
                            workspace: ws,
                            model: Some(restore_model.clone()),
                        }
                    };
                    let worker = engine::worker::EngineWorker::start_with(init);
                    if engine_mode != "build" {
                        worker.set_config("mode", engine_mode);
                    }
                    if !restore_effort.is_empty() {
                        worker.set_config("effort", restore_effort);
                    }
                    rt.engine = Some(worker);
                    rt.engine_info_label = "Wiggle ACP".to_string();
                } else {
                    if let Some(engine) = rt.engine.as_ref() {
                        engine.set_config("mode", engine_mode);
                        if !restore_model.is_empty() {
                            engine.set_config("model", restore_model);
                        }
                        if !restore_effort.is_empty() {
                            engine.set_config("effort", restore_effort);
                        }
                    }
                    if rt.engine_info_label.starts_with("Fast Chat") {
                        rt.engine_info_label = "Wiggle ACP".to_string();
                    }
                }
            }

            sync_config_to_ui(&ui, &state);
            sync_active_session_bar(&ui, &state);
            ui.set_status("Code workbench mode".into());
            refresh(&ui, &state);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_tab(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        switch_to_session(&mut state, &ui, id as usize, true);
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_close_tab(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let idx = id as usize;
        if let Some(sid) = state.store.sessions.get(idx).map(|s| s.id.clone()) {
            state.open_tab_ids.retain(|t| t != &sid);
            state.save_local_blocks_for(&sid);
            state.runtimes.remove(&sid);
            state.unread_sessions.remove(&sid);
            state.persist_sessions();
        }
        if state.open_tab_ids.is_empty() {
            let ws = state.settings.workspace();
            open_new_session_in(&mut state, &ui, ws, "New session ready");
            drop(state);
            refresh(&ui, &app.borrow());
            return;
        }
        if idx == state.active {
            if let Some(next_sid) = state.open_tab_ids.last().cloned() {
                if let Some(next_idx) = state.store.sessions.iter().position(|s| s.id == next_sid) {
                    switch_to_session(&mut state, &ui, next_idx, true);
                }
            }
        }
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let weak = ui.as_weak();
    ui.on_new_tab(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_new_session();
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_close_active_tab(move || {
        let Some(ui) = weak.upgrade() else { return };
        let active_idx = app.borrow().active as i32;
        ui.invoke_close_tab(active_idx);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_switch_right_tab(move |tab| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if !state.open_right_tabs.contains(&tab) {
            state.open_right_tabs.push(tab);
        }
        state.right_tab = tab;
        state.aux_open = true;
        if tab == 2 {
            ensure_pty_started(&mut state, &ui);
        } else if tab == 3 {
            spawn_changes_refresh(state.bg_tx.clone(), state.settings.workspace());
        } else if tab == 4 {
            sync_usage_telemetry_to_ui(&ui, state.active_session_id());
        } else if tab == 5 {
            spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_close_right_tab(move |tab| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if let Some(pos) = state.open_right_tabs.iter().position(|&id| id == tab) {
            state.open_right_tabs.remove(pos);
            if state.open_right_tabs.is_empty() {
                state.aux_open = false;
            } else if state.right_tab == tab {
                let next_idx = pos.min(state.open_right_tabs.len() - 1);
                state.right_tab = state.open_right_tabs[next_idx];
            }
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_aux_panel(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.aux_open {
            state.aux_open = false;
        } else {
            state.aux_open = true;
            if state.open_right_tabs.is_empty() {
                state.open_right_tabs.push(6);
                state.right_tab = 6;
            } else if !state.open_right_tabs.contains(&state.right_tab) {
                state.right_tab = state.open_right_tabs[0];
            }
        }
        refresh(&ui, &state);
    });
}
}

pub fn wire_sessions(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Sessions & Multi-Project Tree ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_new_session(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let active_rt = state.active_rt();
        let already_empty_new_chat = state.store.sessions.get(state.active).is_some_and(|s| {
            !s.archived
                && s.name.trim() == "New chat"
                && s.messages.is_empty()
                && active_rt.blocks.is_empty()
                && !active_rt.turns.active
        });
        if already_empty_new_chat {
            drop(state);
            ui.set_settings_open(false);
            ui.set_composer_focus_tick(ui.get_composer_focus_tick() + 1);
            ui.set_status("Ready for new chat".into());
            return;
        }
        let ws = state.settings.workspace();
        open_new_session_in(&mut state, &ui, ws, "New session ready");
        drop(state);
        ui.set_composer_focus_tick(ui.get_composer_focus_tick() + 1);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_new_chat_in_project(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let folder = PathBuf::from(path.to_string());
        if folder.is_dir() {
            let mut state = app.borrow_mut();
            open_new_session_in(&mut state, &ui, folder, "New project session ready");
            drop(state);
            ui.set_composer_focus_tick(ui.get_composer_focus_tick() + 1);
            refresh(&ui, &app.borrow());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_project_expand(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let key = path.to_string();
        let mut state = app.borrow_mut();
        if !state.collapsed_projects.remove(&key) {
            state.collapsed_projects.insert(key.clone());
        }
        state.settings.collapsed_projects = state.collapsed_projects.iter().cloned().collect();
        state.persist_settings();
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_project(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let folder = PathBuf::from(path.to_string());
        if folder.is_dir() {
            let mut state = app.borrow_mut();
            open_new_session_in(&mut state, &ui, folder, "Switched workspace");
            drop(state);
            refresh(&ui, &app.borrow());
        }
    });
}

{
    let app = app.clone();
    ui.on_pick_project(move || {
        let (tx, ws) = {
            let s = app.borrow();
            let dir = if s.code_chat_mode == 1
                && core::settings::is_unassigned_workspace(&s.settings.workspace())
            {
                std::env::var_os("USERPROFILE")
                    .map(|p| PathBuf::from(p).join("Downloads"))
                    .filter(|p| p.is_dir())
                    .unwrap_or_else(|| s.settings.workspace())
            } else {
                s.settings.workspace()
            };
            (s.bg_tx.clone(), dir)
        };
        std::thread::spawn(move || {
            if let Some(folder) = core::workspace::pick_folder(&ws) {
                let _ = tx.send(BgTaskEvent::PickedFolder(folder));
            }
        });
    });
}

{
    let app = app.clone();
    ui.on_pick_new_project_folder(move || {
        let (tx, start_dir) = {
            let s = app.borrow();
            let base = if s.settings.has_explicit_project() {
                s.settings.workspace()
            } else {
                std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(PathBuf::from)
                    .map(|h| {
                        let docs = h.join("Documents");
                        if docs.is_dir() { docs } else { h }
                    })
                    .unwrap_or_else(|| PathBuf::from("."))
            };
            (s.bg_tx.clone(), base)
        };
        std::thread::spawn(move || {
            if let Some(folder) = core::workspace::pick_folder(&start_dir) {
                let _ = tx.send(BgTaskEvent::PickedNewProjectFolder(folder));
            }
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_cancel_new_project(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_new_project_open(false);
            let mut state = app.borrow_mut();
            let pending = state.pending_new_project_prompt.take();
            drop(state);
            if let Some(msg) = pending {
                ui.set_composer(msg.into());
            }
            refresh(&ui, &app.borrow());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_create_new_project(move |name, folder| {
        let Some(ui) = weak.upgrade() else { return };
        let name = name.to_string().trim().to_string();
        let folder_raw = folder.to_string().trim().to_string();
        let tab = ui.get_new_project_tab();
        let template_id = ui.get_new_project_template().to_string();
        if name.is_empty() && folder_raw.is_empty() {
            show_notice(&ui, "Enter a project name or choose a folder", true);
            return;
        }
        let safe_name: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let safe_name = safe_name.trim().trim_matches('.').to_string();
        let project_path = if !safe_name.is_empty() {
            let parent = if folder_raw.is_empty() {
                core::settings::default_projects_root()
            } else {
                PathBuf::from(&folder_raw)
            };
            parent.join(&safe_name)
        } else {
            let chosen = PathBuf::from(&folder_raw);
            if core::settings::is_unassigned_workspace(&chosen) {
                show_notice(&ui, "Please choose a dedicated project folder (not your home or system directory)", true);
                return;
            }
            chosen
        };
        if let Err(err) = std::fs::create_dir_all(&project_path) {
            show_notice(&ui, &format!("Could not create project folder: {err}"), true);
            return;
        }
        if tab == 1 {
            let proj_title = project_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "project".to_string());
            let title_html = proj_title
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;");
            let title_str_esc = proj_title
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\'', "\\'")
                .replace(['\r', '\n'], " ");
            let is_empty = std::fs::read_dir(&project_path)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false);
            if is_empty {
                match template_id.as_str() {
                    "python" => {
                        let _ = std::fs::write(
                            project_path.join("main.py"),
                            format!("def main():\n    print(\"Hello from {title_str_esc}!\")\n\n\nif __name__ == \"__main__\":\n    main()\n"),
                        );
                        let _ = std::fs::write(
                            project_path.join("README.md"),
                            format!("# {title_html}\n\nPython starter project created with wigglecode.\n"),
                        );
                    }
                    "node" => {
                        let slug: String = proj_title
                            .to_lowercase()
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
                            .collect();
                        let _ = std::fs::write(
                            project_path.join("package.json"),
                            format!("{{\n  \"name\": \"{slug}\",\n  \"version\": \"1.0.0\",\n  \"type\": \"module\",\n  \"scripts\": {{\n    \"start\": \"node index.js\"\n  }}\n}}\n"),
                        );
                        let _ = std::fs::write(
                            project_path.join("index.js"),
                            format!("console.log('Hello from {title_str_esc}!');\n"),
                        );
                    }
                    "rust" => {
                        let slug: String = proj_title
                            .to_lowercase()
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                            .collect();
                        let _ = std::fs::create_dir_all(project_path.join("src"));
                        let _ = std::fs::write(
                            project_path.join("Cargo.toml"),
                            format!("[package]\nname = \"{slug}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
                        );
                        let _ = std::fs::write(
                            project_path.join("src").join("main.rs"),
                            format!("fn main() {{\n    println!(\"Hello from {title_str_esc}!\");\n}}\n"),
                        );
                    }
                    _ => {
                        let _ = std::fs::write(
                            project_path.join("index.html"),
                            format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"UTF-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n  <title>{title_html}</title>\n  <link rel=\"stylesheet\" href=\"styles.css\" />\n</head>\n<body>\n  <main>\n    <h1>{title_html}</h1>\n    <p>Ready to build.</p>\n  </main>\n  <script src=\"app.js\"></script>\n</body>\n</html>\n"),
                        );
                        let _ = std::fs::write(
                            project_path.join("styles.css"),
                            "body { font-family: system-ui, sans-serif; background: #0c0d10; color: #f5f7fa; display: grid; place-items: center; min-height: 100vh; margin: 0; }\n",
                        );
                        let _ = std::fs::write(
                            project_path.join("app.js"),
                            format!("console.log('{title_str_esc} ready');\n"),
                        );
                    }
                }
            }
        }
        {
            let mut state = app.borrow_mut();
            let active_idx = state.active;
            let active_key = state.active_key.clone();
            let folder_str = project_path.display().to_string();
            if let Some(sess) = state.store.sessions.get_mut(active_idx) {
                sess.cwd = folder_str.clone();
            }
            let (is_chat_mode, model, chat_model, chat_effort) = (
                state.code_chat_mode == 1,
                engine_model(&state.settings),
                state.chat_model.clone(),
                state.chat_effort.clone(),
            );
            if let Some(rt) = state.runtimes.get_mut(&active_key) {
                let cwd_changed = rt.cwd != project_path;
                rt.cwd = project_path.clone();
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.set_workspace(project_path.clone());
                }
                if cwd_changed {
                    rt.engine = None;
                    if is_chat_mode {
                        if !engine::fast_chat::is_kilo_free_model(&chat_model) {
                            let worker = engine::worker::EngineWorker::start_with(
                                engine::worker::InitialSession::New {
                                    workspace: project_path.clone(),
                                    model: Some(chat_model),
                                },
                            );
                            worker.set_config("mode", "chat");
                            if !chat_effort.is_empty() {
                                worker.set_config("effort", chat_effort);
                            }
                            rt.engine = Some(worker);
                        }
                    } else {
                        rt.engine = Some(engine::worker::EngineWorker::start_with(
                            engine::worker::InitialSession::New {
                                workspace: project_path.clone(),
                                model,
                            },
                        ));
                    }
                }
            }
            activate_workspace_views_only(&mut state, &ui, project_path.clone());
            state.persist_sessions();
            ui.set_new_project_open(false);
            ui.set_new_project_name("".into());
            ui.set_new_project_folder("".into());
            ui.set_new_project_tab(0);
            ui.set_new_project_template("web".into());
        }
        let pending = app.borrow_mut().pending_new_project_prompt.take();
        refresh(&ui, &app.borrow());
        if let Some(msg) = pending {
            start_prompt_turn(&app, &ui, &msg);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_session(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        switch_to_session(&mut state, &ui, id as usize, true);
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_query_changed(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_query() != text {
            ui.set_query(text.clone());
        }
        app.borrow_mut().query = text.to_string();
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_begin_rename(move |id| {
        app.borrow_mut().renaming = id;
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &app.borrow());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_commit_rename(move |id, name| {
        let mut state = app.borrow_mut();
        state.store.rename(id as usize, &name);
        state.renaming = -1;
        state.persist_sessions();
        drop(state);
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &app.borrow());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_delete_session(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let idx = id as usize;
        let deleting_active = idx == state.active;
        if let Some(sess) = state.store.sessions.get(idx).cloned() {
            state.open_tab_ids.retain(|t| t != &sess.id);
            state.nav_history.retain(|h| h != &sess.id);
            state.unread_sessions.remove(&sess.id);
            state.runtimes.remove(&sess.id);
            if sess.is_opencode {
                if let Some(engine) = state
                    .runtimes
                    .values()
                    .find_map(|rt| rt.engine.as_ref())
                {
                    engine.delete_session(sess.id);
                }
            }
        }
        state.store.delete(idx);
        state.renaming = -1;
        if state.store.sessions.is_empty() {
            let ws = state.settings.workspace();
            open_new_session_in(&mut state, &ui, ws, "New session ready");
        } else if deleting_active {
            let next_idx = state.active.min(state.store.sessions.len() - 1);
            switch_to_session(&mut state, &ui, next_idx, false);
        } else {
            state.reconcile_active_index();
        }
        state.persist_sessions();
        drop(state);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_archive_session(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let archived = {
            let mut state = app.borrow_mut();
            let idx = id as usize;
            let res = state.store.toggle_archive(idx);
            if res && state.active == idx {
                if let Some(next_idx) = state.store.sessions.iter().position(|s| !s.archived) {
                    switch_to_session(&mut state, &ui, next_idx, true);
                } else {
                    let ws = state.settings.workspace();
                    open_new_session_in(&mut state, &ui, ws, "New session");
                }
            }
            state.persist_sessions();
            res
        };
        ui.set_status(
            if archived {
                "Archived session"
            } else {
                "Restored session"
            }
            .into(),
        );
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_pin_session(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let idx = id as usize;
            if let Some(sess) = state.store.sessions.get_mut(idx) {
                sess.pinned = !sess.pinned;
                sess.updated_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            }
            state.persist_sessions();
        }
        ui.set_status("Toggled pin".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_mark_session_unread(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let idx = id as usize;
            let sid = state.store.sessions.get(idx).map(|s| s.id.clone());
            if let Some(sid) = sid {
                state.unread_sessions.insert(sid);
            }
            state.persist_sessions();
        }
        ui.set_status("Marked unread".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_mark_session_read(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let idx = id as usize;
            let sid = state.store.sessions.get(idx).map(|s| s.id.clone());
            if let Some(sid) = sid {
                state.unread_sessions.remove(&sid);
            }
            state.persist_sessions();
        }
        ui.set_status("Settled".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_pin_project(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let key = path.to_string();
            if let Some(pos) = state.settings.pinned_projects.iter().position(|p| p.eq_ignore_ascii_case(&key)) {
                state.settings.pinned_projects.remove(pos);
            } else {
                state.settings.pinned_projects.insert(0, key);
            }
            state.persist_settings();
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_delete_project(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let norm_path = |p: &str| -> String {
                let s = p.trim().replace('/', "\\").to_ascii_lowercase();
                let trimmed = s.trim_end_matches('\\');
                if trimmed.is_empty() {
                    return String::new();
                }
                // Preserve root backslash for Windows drive roots ("c:") so C:\ never matches prefix "c:\" indiscriminately
                if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
                    return format!("{trimmed}\\");
                }
                trimmed.to_string()
            };
            let is_drive_or_special_dir = |p: &Path| -> bool {
                if core::settings::is_unassigned_workspace(p) {
                    return true;
                }
                let raw = p.to_string_lossy();
                let n = norm_path(&raw);
                if n.is_empty() || n == "\\" || (n.len() == 3 && n.ends_with(":\\")) {
                    return true;
                }
                if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
                    let hp = PathBuf::from(home);
                    let hn = norm_path(&hp.to_string_lossy());
                    if n == hn {
                        return true;
                    }
                    for sub in ["downloads", "desktop", "documents", "pictures", "videos", "music"] {
                        if n == format!("{hn}\\{sub}") {
                            return true;
                        }
                    }
                }
                false
            };
            let key = path.to_string();
            let raw_path = Path::new(key.trim());
            let has_parent_dir = raw_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
            if key.trim().is_empty() || has_parent_dir {
                ui.set_status("Refused to delete invalid project path".into());
                return;
            }
            let key_norm = norm_path(&key);
            let is_tracked = state
                .settings
                .recent_workspaces
                .iter()
                .any(|w| norm_path(w) == key_norm)
                || norm_path(&state.settings.last_workspace) == key_norm
                || state
                    .store
                    .sessions
                    .iter()
                    .any(|s| norm_path(&s.cwd) == key_norm);
            if !is_tracked {
                ui.set_status("Project path is not tracked by Wiggle".into());
                return;
            }
            let key_prefix = if key_norm.ends_with('\\') {
                key_norm.clone()
            } else {
                format!("{key_norm}\\")
            };
            let is_same_or_under = |p: &str| -> bool {
                if key_norm.is_empty() || key_norm.ends_with(":\\") {
                    return false;
                }
                let pn = norm_path(p);
                pn == key_norm || pn.starts_with(&key_prefix)
            };
            if is_drive_or_special_dir(raw_path) {
                ui.set_status("Cannot delete a system or user root directory".into());
                return;
            }
            // remove sessions whose cwd matches this project path or sits inside its directory
            let mut i = 0;
            while i < state.store.sessions.len() {
                if is_same_or_under(&state.store.sessions[i].cwd) {
                    let sid = state.store.sessions[i].id.clone();
                    state.open_tab_ids.retain(|t| t != &sid);
                    state.nav_history.retain(|h| h != &sid);
                    state.unread_sessions.remove(&sid);
                    if let Some(mut rt) = state.runtimes.remove(&sid) {
                        if let Some(fc) = rt.fast_chat.take() {
                            fc.cancel();
                        }
                        if let Some(eng) = rt.engine.take() {
                            eng.cancel();
                        }
                    }
                    state.store.delete(i);
                } else {
                    i += 1;
                }
            }
            // remove project and any nested projects from recent/last/pinned/collapsed
            state.settings.recent_workspaces.retain(|w| !is_same_or_under(w));
            if is_same_or_under(&state.settings.last_workspace) {
                state.settings.last_workspace.clear();
            }
            state.settings.pinned_projects.retain(|p| !is_same_or_under(p));
            state.settings.collapsed_projects.retain(|p| !is_same_or_under(p));
            state.collapsed_projects.retain(|p| !is_same_or_under(p));
            // Safely remove only a real (non-symlink) .wiggle metadata dir inside the verified project dir
            if let Ok(canon) = std::fs::canonicalize(raw_path) {
                if !is_drive_or_special_dir(&canon) && canon.parent().is_some() {
                    let dot_wiggle = canon.join(".wiggle");
                    if let Ok(meta) = std::fs::symlink_metadata(&dot_wiggle) {
                        if meta.is_dir() && !meta.file_type().is_symlink() {
                            let _ = std::fs::remove_dir_all(&dot_wiggle);
                        }
                    }
                }
            }
            state.persist_settings();
            state.persist_sessions();
            let active_removed = !state.runtimes.contains_key(&state.active_key);
            if !state.settings.has_explicit_project() {
                state.branch.clear();
                state.git_branch_list.clear();
                state.git_worktrees.clear();
                state.is_worktree = false;
                state.git_author.clear();
                state.changed_files.clear();
                state.selected_diff_path.clear();
                state.selected_diff_text.clear();
                state.selected_file_path.clear();
                state.selected_file_preview.clear();
                sync_workspace_views(&ui, &state);
            }

            // Stay strictly inside the current mode (Code vs Chat) after deleting a project.
            // Never fall back to a session from the other mode.
            let want_chat = state.code_chat_mode == 1;
            let same_mode_idx = state
                .store
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    !s.archived && (s.resolved_workspace_mode() == Some(true)) == want_chat
                })
                .max_by_key(|(_, s)| s.updated_at)
                .map(|(idx, _)| idx);

            if state.store.sessions.is_empty() || (active_removed && same_mode_idx.is_none()) {
                let next_idx = state.store.create_in_workspace("");
                if let Some(s) = state.store.sessions.get_mut(next_idx) {
                    s.workspace_mode = if want_chat { "chat" } else { "code" }.to_string();
                }
                let sid = state.ensure_runtime_for_session(next_idx);
                state.active = next_idx;
                state.active_key = sid.clone();
                state.open_tab_ids = vec![sid];
                state.persist_sessions();
            } else if active_removed {
                if let Some(next_idx) = same_mode_idx {
                    switch_to_session(&mut state, &ui, next_idx, false);
                }
            } else {
                state.reconcile_active_index();
            }
        }
        ui.set_status("Removed project from app".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_rename_project(move |path, new_name| {
        let Some(ui) = weak.upgrade() else { return };
        let old_path = PathBuf::from(path.to_string().trim());
        let new_name = new_name.to_string().trim().to_string();
        if new_name.is_empty() {
            return;
        }
        let valid_name = {
            let mut comps = Path::new(&new_name).components();
            matches!((comps.next(), comps.next()), (Some(std::path::Component::Normal(_)), None))
                && !new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                && new_name != "."
                && new_name != ".."
        };
        if !valid_name {
            ui.set_status("Invalid project name".into());
            return;
        }
        let old_str = old_path.display().to_string();
        let is_tracked = {
            let state = app.borrow();
            state
                .settings
                .recent_workspaces
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&old_str))
                || state.settings.last_workspace.eq_ignore_ascii_case(&old_str)
                || state
                    .store
                    .sessions
                    .iter()
                    .any(|s| s.cwd.eq_ignore_ascii_case(&old_str))
        };
        if !is_tracked || core::settings::is_unassigned_workspace(&old_path) {
            ui.set_status("Cannot rename an untracked or system directory".into());
            return;
        }
        let Some(parent) = old_path.parent() else {
            ui.set_status("Cannot rename root directory".into());
            return;
        };
        let new_path = parent.join(&new_name);
        if old_path == new_path {
            return;
        }
        if new_path.exists() {
            ui.set_status("A folder with that name already exists".into());
            return;
        }
        if let Err(err) = std::fs::rename(&old_path, &new_path) {
            ui.set_status(format!("Rename failed: {err}").into());
            return;
        }
        let new_str = new_path.display().to_string();
        {
            let mut state = app.borrow_mut();
            for sess in &mut state.store.sessions {
                if sess.cwd.eq_ignore_ascii_case(&old_str) {
                    sess.cwd = new_str.clone();
                }
            }
            for w in &mut state.settings.recent_workspaces {
                if w.eq_ignore_ascii_case(&old_str) {
                    *w = new_str.clone();
                }
            }
            if state.settings.last_workspace.eq_ignore_ascii_case(&old_str) {
                state.settings.last_workspace = new_str.clone();
            }
            for p in &mut state.settings.pinned_projects {
                if p.eq_ignore_ascii_case(&old_str) {
                    *p = new_str.clone();
                }
            }
            for p in &mut state.settings.collapsed_projects {
                if p.eq_ignore_ascii_case(&old_str) {
                    *p = new_str.clone();
                }
            }
            if state.collapsed_projects.remove(&old_str) {
                state.collapsed_projects.insert(new_str.clone());
            }
            state.persist_settings();
            state.persist_sessions();
        }
        ui.set_status("Renamed project".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_create_worktree(move |hint| {
        let Some(ui) = weak.upgrade() else { return };
        let ws = app.borrow().settings.workspace();
        match core::workspace::git_create_worktree(&ws, hint.as_str()) {
            Ok(wt_path) => {
                let mut state = app.borrow_mut();
                open_new_session_in(
                    &mut state,
                    &ui,
                    wt_path.clone(),
                    &format!("Worktree created: {}", wt_path.display()),
                );
                drop(state);
                refresh(&ui, &app.borrow());
            }
            Err(err) => {
                show_notice(&ui, &err, true);
                ui.set_status("Could not create worktree".into());
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_switch_worktree(move |wt_path_str| {
        let Some(ui) = weak.upgrade() else { return };
        let target = PathBuf::from(wt_path_str.as_str());
        if !target.is_dir() {
            show_notice(&ui, "Worktree directory not found on disk", true);
            return;
        }
        let mut state = app.borrow_mut();
        let target_norm = target.display().to_string();
        if let Some(existing_idx) = state
            .store
            .sessions
            .iter()
            .position(|s| !s.archived && s.cwd.eq_ignore_ascii_case(&target_norm))
        {
            switch_to_session(&mut state, &ui, existing_idx, true);
            ui.set_status(format!("Switched worktree: {}", target.display()).into());
        } else {
            open_new_session_in(
                &mut state,
                &ui,
                target.clone(),
                &format!("Switched worktree: {}", target.display()),
            );
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_remove_worktree(move |wt_path_str| {
        let Some(ui) = weak.upgrade() else { return };
        let target = PathBuf::from(wt_path_str.as_str());
        let (root, main_fallback) = {
            let state = app.borrow();
            let main = state
                .git_worktrees
                .iter()
                .find(|w| w.is_main)
                .map(|w| PathBuf::from(&w.path));
            (state.settings.workspace(), main)
        };
        let git_root = if target == root {
            main_fallback.clone().unwrap_or_else(|| root.clone())
        } else {
            root.clone()
        };
        match core::workspace::git_remove_worktree(&git_root, &target) {
            Ok(()) => {
                if target == root {
                    if let Some(main_dir) = main_fallback.filter(|p| p.is_dir()) {
                        let mut state = app.borrow_mut();
                        let main_str = main_dir.display().to_string();
                        if let Some(existing_idx) = state
                            .store
                            .sessions
                            .iter()
                            .position(|s| !s.archived && s.cwd.eq_ignore_ascii_case(&main_str))
                        {
                            switch_to_session(&mut state, &ui, existing_idx, true);
                        } else {
                            open_new_session_in(
                                &mut state,
                                &ui,
                                main_dir,
                                &format!("Removed worktree {}", target.display()),
                            );
                        }
                    }
                } else {
                    let state = app.borrow();
                    spawn_git_refresh(state.bg_tx.clone(), git_root);
                }
                ui.set_status(format!("Removed worktree {}", target.display()).into());
                ui.set_settings_feedback(format!("Removed worktree {}", target.display()).into());
                refresh(&ui, &app.borrow());
            }
            Err(err) => {
                show_notice(&ui, &err, true);
                ui.set_settings_feedback(err.into());
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_fork_session(move || {
        let Some(ui) = weak.upgrade() else { return };
        let is_fast_chat = {
            let state = app.borrow();
            let active_key = state.active_key.clone();
            let rt = state.active_rt();
            state.session_uses_fast_chat(&active_key)
                || (rt.fast_chat.is_some() && !rt.is_remote_bound)
        };
        if is_fast_chat {
            {
                let mut state = app.borrow_mut();
                fork_fast_chat_session(&mut state, &ui, None);
            }
            ui.set_status("Forked Fast Chat conversation".into());
            refresh(&ui, &app.borrow());
            return;
        }
        let (parent_sid, has_engine, is_chat_mode, ws, model, snapshot_blocks, summary) = {
            let state = app.borrow();
            let rt = state.active_rt();
            let tail: Vec<String> = rt
                .blocks
                .iter()
                .filter(|b| b.kind == 0 || b.kind == 3)
                .rev()
                .take(6)
                .map(|b| {
                    let role = if b.kind == 0 { "User" } else { "Assistant" };
                    format!("{role}: {}", b.body.chars().take(360).collect::<String>())
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let is_chat = state.code_chat_mode == 1;
            let m = if is_chat && !engine::fast_chat::is_kilo_free_model(state.effective_chat_model()) {
                Some(state.effective_chat_model().to_string())
            } else {
                engine_model(&state.settings)
            };
            (
                state.active_session_id().map(|s| s.to_string()),
                rt.engine.is_some(),
                is_chat,
                rt.cwd.clone(),
                m,
                rt.blocks.clone(),
                tail.join("\n\n"),
            )
        };

        if let (Some(sid), true) = (parent_sid, has_engine) {
            let mut state = app.borrow_mut();
            state.save_active_local_blocks();
            let protected = state.protected_session_ids();
            let ws_str = ws.display().to_string();
            let idx = state
                .store
                .create_in_workspace_protected(&ws_str, &protected);
            state.active = idx;
            let new_id = state
                .store
                .sessions
                .get(idx)
                .map(|s| s.id.clone())
                .unwrap_or_default();
            state.active_key = new_id.clone();
            state.set_session_workspace_mode(&new_id, is_chat_mode);
            state.work_seq += 1;
            let fork_block_id = format!("fork_{}", state.work_seq);
            let mut new_rt = SessionRuntime::new(new_id.clone(), ws.clone(), false);
            new_rt.blocks = snapshot_blocks;
            push_block_rt(
                &mut new_rt,
                TranscriptBlock {
                    id: fork_block_id,
                    kind: 7,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: "Branched session via ACP fork".to_string(),
                    expanded: false,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: 0,
                },
            );
            let worker = engine::worker::EngineWorker::start_with(
                engine::worker::InitialSession::Fork {
                    from_session_id: sid,
                    workspace: ws,
                    model,
                },
            );
            if is_chat_mode {
                worker.set_config("mode", "chat");
                new_rt.ui_mode = "chat".to_string();
            }
            new_rt.engine = Some(worker);
            state.runtimes.insert(new_id.clone(), new_rt);
            state.ensure_tab_open(&new_id);
            state.record_history(&new_id);
            state.persist_sessions();
            state.transcript_fingerprint.set(None);
            sync_config_to_ui(&ui, &state);
            sync_active_session_bar(&ui, &state);
            drop(state);
            ui.set_status("Forked conversation branch".into());
            refresh(&ui, &app.borrow());
            return;
        }

        ui.invoke_new_session();
        if !summary.is_empty() {
            let mut state = app.borrow_mut();
            state.work_seq += 1;
            let id = format!("fork_{}", state.work_seq);
            push_block(
                &mut state,
                TranscriptBlock {
                    id,
                    kind: 7,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: format!("Forked context seed ready ({} chars)", summary.len()),
                    expanded: false,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: 0,
                },
            );
            drop(state);
            ui.set_composer(format!("Continue from previous session context:\n{summary}\n\nNext: ").into());
            refresh(&ui, &app.borrow());
        }
    });
}
}

pub fn wire_composer(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Composer, Queue, Dictation & Blocks ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_composer_edited(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let raw = text.to_string();
        if ui.get_composer().as_str() != raw.as_str() {
            ui.set_composer(text);
        }
        let state = app.borrow();
        if raw.starts_with('/') && !raw.contains(' ') {
            MENTION_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let cmds = build_slash_commands(&state, &raw);
            ui.set_slash_commands(ModelRc::new(VecModel::from(cmds)));
            ui.set_slash_menu_open(true);
            ui.set_mention_menu_open(false);
        } else if let Some(at_pos) = raw.rfind('@') {
            if state.code_chat_mode == 1 {
                MENTION_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                ui.set_mention_menu_open(false);
                ui.set_slash_menu_open(false);
                return;
            }
            let token = &raw[at_pos + 1..];
            if !token.contains(' ') {
                let root = state.settings.workspace();
                spawn_mention_search(state.bg_tx.clone(), root, token.to_string());
                ui.set_slash_menu_open(false);
                return;
            }
            MENTION_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ui.set_mention_menu_open(false);
            ui.set_slash_menu_open(false);
        } else {
            MENTION_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ui.set_slash_menu_open(false);
            ui.set_mention_menu_open(false);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_send_composer(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        start_prompt_turn(&app, &ui, &text);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_send_prompt(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        start_prompt_turn(&app, &ui, &text);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_prompt_history(move |dir| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.prompt_history.is_empty() {
            return;
        }
        if dir < 0 {
            if state.prompt_hist_idx > 0 {
                state.prompt_hist_idx -= 1;
            }
        } else if state.prompt_hist_idx < state.prompt_history.len() {
            state.prompt_hist_idx += 1;
        }
        let next_text = state
            .prompt_history
            .get(state.prompt_hist_idx)
            .cloned()
            .unwrap_or_default();
        drop(state);
        ui.set_composer(next_text.into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_cancel_turn(move || {
        let Some(ui) = weak.upgrade() else { return };
        let banner = {
            let mut state = app.borrow_mut();
            {
                let rt = state.active_rt_mut();
                rt.session_stopped_banner =
                    !rt.last_user_prompt.is_empty() || !rt.turns.waiting.is_empty();
                rt.cancel_requested = true;
                rt.promoting_queued_turn = false;
                rt.pending_fast_chat_fallback = None;
                rt.permissions.clear();
                if let Some(ref mut pers) = rt.persistent {
                    pers.pause();
                }
                let fc_busy = rt.active_turn_is_fast_chat
                    || rt.fast_chat.as_ref().is_some_and(|fc| fc.is_busy());
                if fc_busy {
                    if let Some(fc) = rt.fast_chat.as_ref() {
                        fc.cancel_turn();
                    }
                } else if let Some(engine) = rt.engine.as_ref() {
                    engine.cancel();
                } else {
                    rt.turns.active = false;
                    rt.turn_started_at = None;
                    rt.active_working_id = None;
                }
                rt.session_stopped_banner
            }
        };
        sync_persistent_keep_awake(&mut app.borrow_mut());
        ui.set_session_stopped_banner(banner);
        ui.set_status("Cancelling active turn…".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_steer_turn(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let steered_fc = {
            let mut state = app.borrow_mut();
            state.work_seq += 1;
            let steer_id = format!("steer_{}", state.work_seq);
            let rt = state.active_rt_mut();
            let attachments = std::mem::take(&mut rt.attachments);
            rt.current_turn_id += 1;
            let tid = rt.current_turn_id;
            push_block_rt(
                rt,
                TranscriptBlock {
                    id: steer_id,
                    kind: 0,
                    title: "Steering".to_string(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: trimmed.clone(),
                    expanded: true,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
            if rt.active_turn_is_fast_chat {
                rt.turns.waiting.push_front((trimmed, attachments));
                rt.promoting_queued_turn = true;
                rt.cancel_requested = false;
                rt.pending_fast_chat_fallback = None;
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.cancel_turn();
                }
                true
            } else {
                if let Some(engine) = rt.engine.as_ref() {
                    engine.steer(trimmed, attachments);
                }
                false
            }
        };
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        ui.set_mention_menu_open(false);
        ui.set_status(
            if steered_fc {
                "Queued steering update for Fast Chat…"
            } else {
                "Sent steering instruction"
            }
            .into(),
        );
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_attach_pasted_image(move |name, data| {
        let Some(ui) = weak.upgrade() else { return };
        match core::workspace::save_pasted_image(name.as_str(), data.as_str()) {
            Ok(path) => {
                let mut state = app.borrow_mut();
                let rt = state.active_rt_mut();
                if !rt.attachments.contains(&path) {
                    rt.attachments.push(path.clone());
                }
                ui.set_status(format!("Attached image {}", path.file_name().and_then(|n| n.to_str()).unwrap_or("image")).into());
                refresh(&ui, &state);
            }
            Err(err) => {
                show_notice(&ui, &err, true);
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_resume_last_turn(move || {
        let Some(ui) = weak.upgrade() else { return };
        let prompt = {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            rt.session_stopped_banner = false;
            rt.last_user_prompt.clone()
        };
        ui.set_session_stopped_banner(false);
        if !prompt.is_empty() {
            start_prompt_turn(&app, &ui, &format!("Continue: {prompt}"));
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_dismiss_stopped_banner(move || {
        let Some(ui) = weak.upgrade() else { return };
        app.borrow_mut().active_rt_mut().session_stopped_banner = false;
        ui.set_session_stopped_banner(false);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_thumbs_feedback(move |block_id, vote| {
        let Some(ui) = weak.upgrade() else { return };
        let key = block_id.to_string();
        let next = {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            let prev = rt.block_feedback.get(&key).copied().unwrap_or(0);
            let chosen = if prev == vote { 0 } else { vote };
            if chosen == 0 {
                rt.block_feedback.remove(&key);
            } else {
                rt.block_feedback.insert(key, chosen);
            }
            chosen
        };
        ui.set_status(
            match next {
                1 => "Feedback saved (helpful)",
                -1 => "Feedback saved (needs improvement)",
                _ => "Feedback cleared",
            }
            .into(),
        );
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_fork_from_turn(move |turn_id| {
        let Some(ui) = weak.upgrade() else { return };
        let (is_fast_chat, can_acp_fork, summary) = {
            let state = app.borrow();
            let active_key = state.active_key.clone();
            let rt = state.active_rt();
            let is_fc = state.session_uses_fast_chat(&active_key)
                || (rt.fast_chat.is_some() && !rt.is_remote_bound);
            let excerpt: Vec<String> = rt
                .blocks
                .iter()
                .filter(|b| b.turn_id <= turn_id && matches!(b.kind, 0 | 3))
                .rev()
                .take(4)
                .map(|b| {
                    let role = if b.kind == 0 { "User" } else { "Assistant" };
                    format!("{role}: {}", b.body.chars().take(360).collect::<String>())
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            (
                is_fc,
                state.active_session_id().is_some() && rt.engine.is_some(),
                excerpt.join("\n\n"),
            )
        };
        if is_fast_chat {
            {
                let mut state = app.borrow_mut();
                fork_fast_chat_session(&mut state, &ui, Some(turn_id));
            }
            ui.set_status(format!("Forked Fast Chat branch at turn {turn_id}").into());
            refresh(&ui, &app.borrow());
        } else if can_acp_fork {
            ui.invoke_fork_session();
            ui.set_status(format!("Forked ACP branch at turn {turn_id}").into());
        } else {
            ui.invoke_new_session();
            if !summary.is_empty() {
                ui.set_composer(format!("Continue branched from earlier turn:\n{summary}\n\nNext: ").into());
                ui.set_status("Forked into new chat".into());
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_remove_queued_turn(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let idx = index as usize;
        let rt = state.active_rt_mut();
        if let Some((removed_prompt, _)) = rt.turns.waiting.remove(idx) {
            if let Some(bpos) = rt
                .blocks
                .iter()
                .rposition(|b| b.kind == 0 && (b.body == removed_prompt || b.body.contains(&removed_prompt)))
            {
                rt.blocks.remove(bpos);
            }
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_promote_queued_turn(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let idx = index as usize;
        let active_key = state.active_key.clone();
        let mut need_dispatch = false;
        if let Some(rt) = state.runtime_mut(&active_key) {
            if let Some(item) = rt.turns.waiting.remove(idx) {
                rt.turns.waiting.push_front(item);
                if rt.turns.active {
                    rt.promoting_queued_turn = true;
                    rt.cancel_requested = false;
                    rt.pending_fast_chat_fallback = None;
                    if rt.active_turn_is_fast_chat
                        || rt.fast_chat.as_ref().is_some_and(|fc| fc.is_busy())
                    {
                        if let Some(fc) = rt.fast_chat.as_ref() {
                            fc.cancel_turn();
                        }
                    } else if let Some(engine) = rt.engine.as_ref() {
                        engine.cancel();
                    }
                } else {
                    rt.session_stopped_banner = false;
                    need_dispatch = true;
                }
            }
        }
        if need_dispatch {
            dispatch_next_queued_turn(&mut state, &active_key, Some(&ui));
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_dictate(move || {
        let Some(ui) = weak.upgrade() else { return };
        let tx = {
            let mut state = app.borrow_mut();
            if state.is_dictating {
                return;
            }
            state.is_dictating = true;
            ui.set_is_dictating(true);
            ui.set_status("Listening (7s)… speak into microphone".into());
            state.bg_tx.clone()
        };
        std::thread::spawn(move || {
            let res = core::workspace::dictate_once();
            let _ = tx.send(BgTaskEvent::DictationDone(res));
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_block(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let target = id.to_string();
        {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            if target.starts_with("grp_") {
                if !rt.expanded_tool_groups.remove(&target) {
                    rt.expanded_tool_groups.insert(target);
                }
            } else if let Some(block) = rt.blocks.iter_mut().find(|b| b.id == target) {
                block.expanded = !block.expanded;
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let rewind_for_edit = |app: &Rc<RefCell<App>>, ui: &AppWindow, text: String, target_turn: Option<i32>| {
        ui.set_composer(text.clone().into());
        let mut state = app.borrow_mut();
        let active_key = state.active_key.clone();
        let (edited_turn, drop_turns, had_live_fc) = {
            let rt = state.active_rt_mut();
            if rt.turns.active {
                (false, 0usize, false)
            } else {
                let pos_opt = match target_turn.filter(|&t| t > 0) {
                    Some(tid) => rt.blocks.iter().rposition(|b| b.kind == 0 && b.turn_id == tid),
                    None => rt.blocks.iter().rposition(|b| b.kind == 0 && b.body == text),
                };
                if let Some(pos) = pos_opt {
                    let turn = rt.blocks[pos].turn_id;
                    if turn > 0 {
                        let drop_user_turns = rt
                            .blocks
                            .iter()
                            .filter(|b| b.kind == 0 && b.turn_id >= turn)
                            .count()
                            .max(1);
                        let dropped_ids: HashSet<String> = rt
                            .blocks
                            .iter()
                            .filter(|b| b.turn_id >= turn)
                            .map(|b| b.id.clone())
                            .collect();
                        rt.blocks.retain(|b| b.turn_id < turn);
                        rt.block_feedback.retain(|id, _| !dropped_ids.contains(id));
                        if rt.blocks.is_empty() {
                            rt.artifacts.clear();
                            rt.web_sources.clear();
                            rt.active_artifact_id.clear();
                        }
                        rt.followups.clear();
                        let live_fc = if let Some(fc) = rt.fast_chat.as_ref() {
                            let mut hist = fc.export_history();
                            drop_last_user_turns_from_history(&mut hist, drop_user_turns);
                            fc.set_history(hist);
                            true
                        } else {
                            false
                        };
                        (true, drop_user_turns, live_fc)
                    } else {
                        (false, 0, false)
                    }
                } else {
                    (false, 0, false)
                }
            }
        };
        if edited_turn {
            if !had_live_fc && drop_turns > 0 {
                if let Some(sess) = state.store.sessions.iter_mut().find(|s| s.id == active_key) {
                    drop_last_user_turns_from_history(&mut sess.fast_chat_history, drop_turns);
                }
            }
            state.save_active_local_blocks();
            state.persist_sessions();
            ui.set_status("Rewound to selected prompt — modify and resend".into());
            drop(state);
            refresh(ui, &app.borrow());
            return;
        }
        drop(state);
        ui.set_status("Loaded message into composer to edit & resend".into());
    };

    let app_msg = app.clone();
    let weak_msg = ui.as_weak();
    let app_turn = app.clone();
    let weak_turn = ui.as_weak();
    ui.on_edit_user_message(move |body| {
        let Some(ui) = weak_msg.upgrade() else { return };
        rewind_for_edit(&app_msg, &ui, body.to_string(), None);
    });
    ui.on_edit_user_turn(move |body, turn_id| {
        let Some(ui) = weak_turn.upgrade() else { return };
        rewind_for_edit(&app_turn, &ui, body.to_string(), (turn_id > 0).then_some(turn_id));
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_revert_turn(move |turn_id| {
        let Some(ui) = weak.upgrade() else { return };
        if turn_id <= 0 {
            return;
        }
        let (prompt_restore, restored_files, ws) = {
            let mut state = app.borrow_mut();
            state.work_seq += 1;
            let id = format!("rev_{}", state.work_seq);
            let (restored, restored_files, ws) = {
                let rt = state.active_rt_mut();
                if rt.turns.active {
                    if rt.active_turn_is_fast_chat
                        || rt.fast_chat.as_ref().is_some_and(|fc| fc.is_busy())
                    {
                        if let Some(fc) = rt.fast_chat.as_ref() {
                            fc.cancel_turn();
                        }
                    } else if let Some(engine) = rt.engine.as_ref() {
                        engine.cancel();
                    }
                    rt.turns.failed();
                    rt.active_turn_is_fast_chat = false;
                    rt.pending_fast_chat_fallback = None;
                    rt.cancel_requested = false;
                    rt.promoting_queued_turn = false;
                    rt.turn_started_at = None;
                    rt.active_working_id = None;
                    for t in &mut rt.terminal_entries {
                        if t.running {
                            t.running = false;
                            if t.status == "running" {
                                t.status = "stopped".to_string();
                            }
                        }
                    }
                }
                let ws = rt.cwd.clone();
                let restored_files = rt.snapshots.revert_to_turn(&ws, turn_id);
                let restored = rt
                    .blocks
                    .iter()
                    .find(|b| b.kind == 0 && b.turn_id == turn_id)
                    .map(|b| b.body.clone())
                    .unwrap_or_default();
                let removed_blocks: Vec<TranscriptBlock> = rt
                    .blocks
                    .iter()
                    .filter(|b| b.turn_id >= turn_id)
                    .cloned()
                    .collect();
                let pre_revert_hist = rt.fast_chat.as_ref().map(|fc| fc.export_history());
                let dropped_user_turns = removed_blocks.iter().filter(|b| b.kind == 0).count();
                if !removed_blocks.is_empty() {
                    rt.undone_turns.push(UndoneTurn {
                        turn_id,
                        prompt: restored.clone(),
                        blocks: removed_blocks,
                        fast_chat_history: pre_revert_hist.clone(),
                    });
                }
                if let (Some(fc), Some(mut next_hist)) = (rt.fast_chat.as_ref(), pre_revert_hist) {
                    drop_last_user_turns_from_history(&mut next_hist, dropped_user_turns);
                    fc.set_history(next_hist);
                }
                rt.blocks.retain(|b| b.turn_id == 0 || b.turn_id < turn_id);
                let rev_msg = if restored_files > 0 {
                    format!("Reverted turn {turn_id} and restored {restored_files} file(s) from snapshots")
                } else {
                    format!("Reverted transcript before turn {turn_id}")
                };
                push_block_rt(
                    rt,
                    TranscriptBlock {
                        id,
                        kind: 7,
                        title: String::new(),
                        subtitle: String::new(),
                        file_path: String::new(),
                        body: rev_msg,
                        expanded: false,
                        running: false,
                        failed: false,
                        diff_added: 0,
                        diff_removed: 0,
                        turn_id: 0,
                    },
                );
                (restored, restored_files, ws)
            };
            state.save_active_local_blocks();
            state.persist_sessions();
            (restored, restored_files, ws)
        };
        if restored_files > 0 {
            spawn_changes_refresh(app.borrow().bg_tx.clone(), ws);
        }
        if !prompt_restore.is_empty() {
            ui.set_composer(prompt_restore.into());
        }
        ui.set_status(if restored_files > 0 {
            format!("Reverted turn {turn_id} ({restored_files} file(s) restored)")
        } else {
            format!("Reverted turn {turn_id}")
        }.into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_add_diff_comment(move |target, comment| {
        let Some(ui) = weak.upgrade() else { return };
        let t = target.trim().to_string();
        let c = comment.trim().to_string();
        if t.is_empty() || c.is_empty() {
            return;
        }
        {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            if let Some(existing) = rt.diff_comments.iter_mut().find(|(k, _)| k == &t) {
                existing.1 = c;
            } else {
                rt.diff_comments.push((t, c));
            }
        }
        ui.set_diff_comment_target("".into());
        ui.set_diff_comment_draft("".into());
        ui.set_status("Attached inline diff review comment".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_remove_diff_comment(move |target| {
        let Some(ui) = weak.upgrade() else { return };
        let t = target.to_string();
        {
            let mut state = app.borrow_mut();
            state.active_rt_mut().diff_comments.retain(|(k, _)| k != &t);
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_turn_group(move |turn_id| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            if !rt.collapsed_turns.remove(&turn_id) {
                rt.collapsed_turns.insert(turn_id);
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let weak = ui.as_weak();
    ui.on_copy_text(move |text| {
        let content = text.to_string();
        std::thread::spawn(move || {
            #[cfg(windows)]
            {
                use std::io::Write;
                use std::os::windows::process::CommandExt;
                use std::process::{Command, Stdio};
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let mut utf16_bytes = Vec::with_capacity((content.len() + 1) * 2);
                utf16_bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM for clip.exe
                for u in content.encode_utf16() {
                    utf16_bytes.extend_from_slice(&u.to_le_bytes());
                }
                if let Ok(mut child) = Command::new("clip")
                    .stdin(Stdio::piped())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(&utf16_bytes);
                    }
                    let _ = child.wait();
                }
            }
        });
        if let Some(ui) = weak.upgrade() {
            ui.set_status("Copied to clipboard".into());
        }
    });
}
}

pub fn wire_mentions(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Slash, Mentions, Attachments, Skills ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pick_slash_command(move |cmd| {
        let Some(ui) = weak.upgrade() else { return };
        let name = cmd.to_string();
        ui.set_slash_menu_open(false);
        match name.as_str() {
            "new" => ui.invoke_new_session(),
            "clear" => {
                ui.set_composer("".into());
                clear_transcript(&app, &ui);
            }
            "model" => {
                ui.set_composer("".into());
                ui.set_model_picker_open(true);
            }
            "help" => {
                ui.set_composer("".into());
                ui.set_help_modal_open(true);
            }
            "review" => {
                ui.set_composer("".into());
                ui.invoke_run_review();
            }
            "compact" => {
                ui.set_composer("".into());
                ui.invoke_compact_context();
            }
            "undo" => {
                ui.set_composer("".into());
                let tid = app.borrow().active_rt().current_turn_id;
                if tid > 0 {
                    ui.invoke_revert_turn(tid);
                } else {
                    show_notice(&ui, "Nothing to undo in this chat yet.", false);
                }
            }
            "redo" => {
                ui.set_composer("".into());
                perform_redo(&app, &ui);
            }
            _ => ui.set_composer(format!("/{name} ").into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pick_mention_file(move |rel| {
        let Some(ui) = weak.upgrade() else { return };
        let rel_str = rel.to_string();
        let validated = {
            let root = app.borrow().settings.workspace();
            let Some(joined) = core::workspace::safe_join(&root, &rel_str) else {
                show_notice(&ui, "Refusing to attach a path outside the workspace", true);
                return;
            };
            let (Ok(canon_root), Ok(canon_file)) = (root.canonicalize(), joined.canonicalize()) else {
                show_notice(&ui, "Selected file is not available in the workspace", true);
                return;
            };
            if !canon_file.starts_with(&canon_root) || !canon_file.is_file() {
                show_notice(&ui, "Refusing to attach a path outside the workspace", true);
                return;
            }
            canon_file
        };
        let current = ui.get_composer().to_string();
        let cleaned = if let Some(at_pos) = current.rfind('@') {
            current[..at_pos].trim_end().to_string()
        } else {
            current
        };
        ui.set_composer(cleaned.into());
        ui.set_mention_menu_open(false);
        {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            if !rt.attachments.contains(&validated) {
                rt.attachments.push(validated);
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_attach_dropped_file(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let raw = path.as_str().trim();
        if raw.is_empty() || raw.contains('\0') || raw.chars().any(char::is_control) {
            show_notice(&ui, "Refusing to attach invalid dropped file path", true);
            return;
        }
        if core::workspace::is_unc_path(raw) {
            show_notice(&ui, "Refusing to attach a network/UNC file path", true);
            return;
        }
        let candidate = PathBuf::from(raw);
        let Ok(canon) = candidate.canonicalize() else {
            show_notice(&ui, "Dropped file could not be opened", true);
            return;
        };
        if !canon.is_file() {
            show_notice(&ui, "Only regular files can be attached", true);
            return;
        }
        {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            if !rt.attachments.contains(&canon) {
                rt.attachments.push(canon);
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    ui.on_pick_attachment(move || {
        let (tx, ws) = {
            let s = app.borrow();
            let dir = if s.code_chat_mode == 1
                && core::settings::is_unassigned_workspace(&s.settings.workspace())
            {
                std::env::var_os("USERPROFILE")
                    .map(|p| PathBuf::from(p).join("Downloads"))
                    .filter(|p| p.is_dir())
                    .unwrap_or_else(|| s.settings.workspace())
            } else {
                s.settings.workspace()
            };
            (s.bg_tx.clone(), dir)
        };
        std::thread::spawn(move || {
            if let Some(file) = core::workspace::pick_file(&ws) {
                let _ = tx.send(BgTaskEvent::PickedFile(file));
            }
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_remove_attachment(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let target = PathBuf::from(path.to_string());
        let removed_name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| target.display().to_string());
        let close_preview = {
            let mut state = app.borrow_mut();
            let rt = state.active_rt_mut();
            rt.attachments.retain(|p| p != &target);
            rt.attachments.is_empty()
                || ui.get_attachment_preview_title().as_str() == removed_name
        };
        if close_preview && ui.get_attachment_preview_open() {
            ui.set_attachment_preview_open(false);
            ui.set_attachment_preview_title(SharedString::default());
            ui.set_attachment_preview_meta(SharedString::default());
            ui.set_attachment_preview_body(SharedString::default());
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_preview_attachment_copy(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let attachments = app.borrow().active_rt().attachments.clone();
        match core::workspace::read_attachment_copy_preview(&attachments, path.as_str()) {
            Ok((title, meta, body)) => {
                ui.set_attachment_preview_title(title.into());
                ui.set_attachment_preview_meta(meta.into());
                ui.set_attachment_preview_body(body.into());
                ui.set_attachment_preview_open(true);
            }
            Err(err) => {
                ui.set_attachment_preview_open(false);
                show_notice(&ui, &err, true);
            }
        }
    });
}

{
    let weak = ui.as_weak();
    ui.on_close_attachment_preview(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_attachment_preview_open(false);
        ui.set_attachment_preview_title(SharedString::default());
        ui.set_attachment_preview_meta(SharedString::default());
        ui.set_attachment_preview_body(SharedString::default());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_insert_skill(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let sk_name = name.to_string();
        let snippet = {
            let state = app.borrow();
            state
                .skills
                .iter()
                .find(|s| s.name == sk_name)
                .map(|s| {
                    let body = s.prompt_body.trim();
                    if !body.is_empty() && body.chars().count() <= 400 {
                        format!("[Skill: {}]\n{body}\n\n", s.name)
                    } else {
                        format!("Use the `{}` skill ({}):\n", s.name, s.description)
                    }
                })
                .unwrap_or_else(|| format!("Use skill `{sk_name}`: "))
        };
        let current = ui.get_composer().to_string();
        ui.set_composer(format!("{current}{snippet}").into());
        ui.set_status(format!("Inserted skill {sk_name}").into());
    });
}
}

pub fn wire_model(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Model, Free Toggle, Effort, Mode, Approval Policy, Branch, Compact, Review ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_model_query_changed(move |q| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_model_query() != q {
            ui.set_model_query(q.clone());
        }
        let mut state = app.borrow_mut();
        state.model_query = q.to_string();
        ui.set_models(ModelRc::new(VecModel::from(filtered_models(&state))));
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_free_only(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.free_only = !state.free_only;
        ui.set_free_only(state.free_only);
        ui.set_models(ModelRc::new(VecModel::from(filtered_models(&state))));
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_model(move |val| {
        let Some(ui) = weak.upgrade() else { return };
        let value = val.to_string();
        let mut state = app.borrow_mut();
        if state.code_chat_mode == 1 {
            // Chat mode is locked to kilo-auto/free; users may only choose effort.
            let pinned = engine::fast_chat::KILO_DEFAULT_MODEL.to_string();
            state.chat_model = pinned.clone();
            state.settings.chat_model = pinned.clone();
            ui.set_model_picker_open(false);
            ui.set_status("Chat mode uses the default model — choose effort only".into());
            return;
        }
        let low = value.trim().to_ascii_lowercase();
        if low.contains("freebuff")
            || low.starts_with("kilo/")
            || low.starts_with("kilo-")
            || low.starts_with("kilo:")
            || low.contains("/kilo-")
            || low.contains("kilocode")
            || low.contains("kilo code")
        {
            ui.set_status("Only engine models are available in Code mode".into());
            return;
        }
        state.code_model = value.clone();
        state.settings.model = value.clone();
        state.persist_settings();
        {
            let rt = state.active_rt_mut();
            rt.config.current_model = value.clone();
            rt.context_window_tokens = 0;
            if let Some(engine) = rt.engine.as_ref() {
                engine.set_config("model", value);
            }
        }
        sync_config_to_ui(&ui, &state);
        sync_active_session_bar(&ui, &state);
        ui.set_status("Model updated".into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_effort(move |val| {
        let Some(ui) = weak.upgrade() else { return };
        let value = val.to_string();
        let mut state = app.borrow_mut();
        if state.code_chat_mode == 1 {
            state.chat_effort = value.clone();
            state.settings.chat_effort = value.clone();
            state.persist_settings();
            let is_kilo = engine::fast_chat::is_kilo_free_model(&state.chat_model);
            let rt = state.active_rt_mut();
            rt.config.current_effort = value.clone();
            if let Some(fc) = rt.fast_chat.as_ref() {
                fc.set_effort_str(&value);
            }
            if !is_kilo {
                if let Some(engine) = rt.engine.as_ref() {
                    engine.set_config("effort", value);
                }
            }
        } else {
            state.code_effort = value.clone();
            state.settings.effort = value.clone();
            state.persist_settings();
            {
                let rt = state.active_rt_mut();
                rt.config.current_effort = value.clone();
                if let Some(engine) = rt.engine.as_ref() {
                    engine.set_config("effort", value);
                }
            }
        }
        sync_config_to_ui(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_mode(move |val| {
        let Some(ui) = weak.upgrade() else { return };
        let value = val.to_string();
        let mut state = app.borrow_mut();
        if state.code_chat_mode == 1 && !value.eq_ignore_ascii_case("chat") {
            ui.set_status("Switch to Code mode to use build, plan, or persistent mode".into());
            return;
        }
        let engine_mode = if value == "persistent" {
            "build".to_string()
        } else {
            value.clone()
        };
        if state.code_chat_mode == 0 && !value.eq_ignore_ascii_case("chat") {
            state.code_ui_mode = value.clone();
        }
        {
            let rt = state.active_rt_mut();
            rt.ui_mode = value.clone();
            rt.config.current_mode = engine_mode.clone();
            if let Some(engine) = rt.engine.as_ref() {
                engine.set_config("mode", engine_mode);
            }
        }
        sync_config_to_ui(&ui, &state);
        ui.set_status(
            if value == "persistent" {
                "Mode · Persistent (48h+ Autonomous)".to_string()
            } else {
                format!("Mode · {value}")
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_approval_mode(move |mode| {
        let Some(ui) = weak.upgrade() else { return };
        let raw = mode.to_string().to_ascii_lowercase();
        let m = match raw.as_str() {
            "turbo" => "turbo".to_string(),
            "auto" => "auto".to_string(),
            _ => "suggest".to_string(),
        };
        let mut state = app.borrow_mut();
        state.settings.approval_mode = m.clone();
        state.persist_settings();
        for rt in state.runtimes.values() {
            if let Some(fc) = rt.fast_chat.as_ref() {
                fc.set_approval_mode(&m);
            }
        }
        ui.set_approval_mode(m.clone().into());
        ui.set_status(
            match m.as_str() {
                "turbo" => "Permissions: Turbo (all commands allowed)",
                "auto" => "Permissions: Auto (asks on destructive commands)",
                _ => "Permissions: Request Review (asks before sensitive operations)",
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_persistent_max_hours(move |hrs| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let clamped = (hrs as i64).clamp(0, 720);
        state.settings.persistent_max_hours = clamped;
        state.persist_settings();
        if let Some(ref mut pers) = state.active_rt_mut().persistent {
            pers.config.max_hours = clamped;
            let _ = pers.save_state();
        }
        refresh(&ui, &state);
        ui.set_status(
            if clamped <= 0 {
                "Persistent horizon · Unlimited".to_string()
            } else {
                format!("Persistent horizon · {clamped}h")
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_persistent_keep_awake(move |enabled| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.settings.persistent_keep_awake = enabled;
        state.persist_settings();
        sync_persistent_keep_awake(&mut state);
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_show_splash_screen(move |enabled| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.settings.show_splash_screen = enabled;
        state.persist_settings();
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_persistent_pause_toggle(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let key = state.active_key.clone();
        let mut resume_prompt: Option<String> = None;
        let mut paused_now = false;
        if let Some(rt) = state.runtimes.get_mut(&key) {
            if let Some(ref mut pers) = rt.persistent {
                if pers.status.is_live() {
                    pers.pause();
                    paused_now = true;
                    if rt.active_turn_is_fast_chat
                        || rt.fast_chat.as_ref().is_some_and(|fc| fc.is_busy())
                    {
                        if let Some(fc) = rt.fast_chat.as_ref() {
                            fc.cancel_turn();
                        }
                    } else if let Some(engine) = rt.engine.as_ref() {
                        engine.cancel();
                    }
                    rt.turns.active = false;
                    rt.active_turn_is_fast_chat = false;
                    rt.pending_fast_chat_fallback = None;
                    rt.turn_started_at = None;
                } else if pers.status == core::persistent::PersistentStatus::Paused {
                    pers.resume();
                    let p = pers.mark_resumed_dispatch_prompt();
                    pers.pending_prompt = Some(p.clone());
                    pers.pending_dispatch_at = Some(std::time::Instant::now());
                    resume_prompt = Some(p);
                }
            }
        }
        sync_persistent_keep_awake(&mut state);
        refresh(&ui, &state);
        ui.set_status(
            if paused_now {
                "Persistent run paused"
            } else if resume_prompt.is_some() {
                "Resuming Persistent run…"
            } else {
                "Persistent run updated"
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_persistent_stop(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        {
            let rt = state.active_rt_mut();
            if let Some(ref mut pers) = rt.persistent {
                pers.stop_by_user();
            }
            if rt.turns.active {
                if rt.active_turn_is_fast_chat
                    || rt.fast_chat.as_ref().is_some_and(|fc| fc.is_busy())
                {
                    if let Some(fc) = rt.fast_chat.as_ref() {
                        fc.cancel_turn();
                    }
                } else if let Some(engine) = rt.engine.as_ref() {
                    engine.cancel();
                }
                rt.turns.active = false;
                rt.active_turn_is_fast_chat = false;
                rt.pending_fast_chat_fallback = None;
                rt.turn_started_at = None;
            }
        }
        sync_persistent_keep_awake(&mut state);
        refresh(&ui, &state);
        ui.set_status("Persistent run stopped".into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_persistent_resume(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let key = state.active_key.clone();
        let max_hours = state.settings.persistent_max_hours;
        if let Some(rt) = state.runtimes.get_mut(&key) {
            if rt.persistent.is_none() {
                rt.persistent = core::persistent::PersistentRun::load_for_session(&rt.cwd, &rt.session_key);
            }
            if let Some(ref mut pers) = rt.persistent {
                pers.config.max_hours = max_hours;
                pers.resume();
                rt.ui_mode = "persistent".to_string();
                let p = pers.mark_resumed_dispatch_prompt();
                pers.pending_prompt = Some(p);
                pers.pending_dispatch_at = Some(std::time::Instant::now());
            }
        }
        sync_config_to_ui(&ui, &state);
        sync_persistent_keep_awake(&mut state);
        refresh(&ui, &state);
        ui.set_status("Resumed Persistent run from disk ledger".into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_persistent_open_ledger(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let ledger_file = state
            .active_rt()
            .persistent
            .as_ref()
            .map(|p| p.state_markdown_path())
            .unwrap_or_else(|| {
                let rt = state.active_rt();
                core::persistent::ledger_dir(&rt.cwd, &rt.session_key).join("PERSISTENT_STATE.md")
            });
        if ledger_file.exists() {
            if let Ok(content) = std::fs::read_to_string(&ledger_file) {
                let rel = ledger_file
                    .strip_prefix(state.settings.workspace())
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| ledger_file.display().to_string());
                state.selected_file_path = rel;
                state.selected_file_preview = content;
                if !state.open_right_tabs.contains(&1) {
                    state.open_right_tabs.push(1);
                }
                state.right_tab = 1;
                state.aux_open = true;
                sync_workspace_views(&ui, &state);
                refresh(&ui, &state);
                ui.set_status("Opened Persistent Ledger".into());
                return;
            }
        }
        show_notice(&ui, "No Persistent ledger file exists in this session yet.", false);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_checkout_branch(move |branch| {
        let Some(ui) = weak.upgrade() else { return };
        let root = app.borrow().settings.workspace();
        match core::workspace::git_checkout(&root, branch.as_str()) {
            Ok(b) => {
                app.borrow_mut().branch = b.clone();
                sync_workspace_views(&ui, &app.borrow());
                spawn_changes_refresh(app.borrow().bg_tx.clone(), root);
                ui.set_status(format!("Checked out branch {b}").into());
            }
            Err(err) => {
                show_notice(&ui, &err, true);
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_checkout_new_branch(move |branch| {
        let Some(ui) = weak.upgrade() else { return };
        let root = app.borrow().settings.workspace();
        match core::workspace::git_checkout_new_branch(&root, branch.as_str()) {
            Ok(b) => {
                app.borrow_mut().branch = b.clone();
                sync_workspace_views(&ui, &app.borrow());
                spawn_changes_refresh(app.borrow().bg_tx.clone(), root);
                ui.set_status(format!("Created & switched to branch {b}").into());
                ui.set_settings_feedback(format!("Switched to new branch {b}").into());
            }
            Err(err) => {
                show_notice(&ui, &err, true);
                ui.set_settings_feedback(err.into());
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_auto_compact(move |enabled| {
        let Some(ui) = weak.upgrade() else { return };
        let threshold = {
            let mut state = app.borrow_mut();
            state.settings.auto_compact = enabled;
            state.persist_settings();
            state.settings.auto_compact_threshold
        };
        let sync_err = core::opencode_info::sync_opencode_compaction_config(enabled, threshold)
            .err();
        ui.set_auto_compact(enabled);
        let feedback = match sync_err {
            Some(err) => format!("Local setting saved, but engine config was not updated: {err}"),
            None if enabled => {
                format!("Early auto-compaction enabled (triggers at {threshold}%)")
            }
            None => "Auto-compaction disabled (use /compact anytime)".to_string(),
        };
        ui.set_settings_feedback(feedback.into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_auto_compact_threshold(move |pct| {
        let Some(ui) = weak.upgrade() else { return };
        let clamped = (pct as i64).clamp(50, 95);
        let enabled = {
            let mut state = app.borrow_mut();
            state.settings.auto_compact_threshold = clamped;
            state.settings.auto_compact = true;
            state.persist_settings();
            state.settings.auto_compact
        };
        let sync_err = core::opencode_info::sync_opencode_compaction_config(enabled, clamped)
            .err();
        ui.set_auto_compact(true);
        ui.set_auto_compact_threshold(clamped as i32);
        let feedback = match sync_err {
            Some(err) => format!("Local setting saved, but engine config was not updated: {err}"),
            None => format!(
                "Auto-compact threshold set to {clamped}% (buffer {}%)",
                100 - clamped
            ),
        };
        ui.set_settings_feedback(feedback.into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_session_pause(move || {
        let Some(ui) = weak.upgrade() else { return };
        let paused = {
            let mut state = app.borrow_mut();
            state.session_paused = !state.session_paused;
            state.session_paused
        };
        ui.set_session_paused(paused);
        ui.set_session_timer_label(if paused { "Paused" } else { "Active" }.into());
        ui.set_status(if paused { "Session timer paused" } else { "Session timer resumed" }.into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_compact_context(move || {
        let Some(ui) = weak.upgrade() else { return };
        start_compaction_turn(&app, &ui, false);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_run_review(move || {
        let Some(ui) = weak.upgrade() else { return };
        if app.borrow().code_chat_mode == 1 {
            show_notice(
                &ui,
                "Code review is available in Code mode — switch to Code mode to review git diffs.",
                false,
            );
            return;
        }
        start_prompt_turn(
            &app,
            &ui,
            "Review the current uncommitted git diff and recent changes in this workspace. Identify any bugs, security issues, edge cases, or missing tests concisely.",
        );
    });
}
}

pub fn wire_files(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Files, Terminal, Changes, External Windows ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_open_dir_entry(move |rel, is_dir| {
        let Some(ui) = weak.upgrade() else { return };
        let rel_str = rel.to_string();
        let mut state = app.borrow_mut();
        if is_dir {
            state.current_rel_dir = rel_str;
            state.file_filter.clear();
            ui.set_file_filter("".into());
            sync_workspace_views(&ui, &state);
        } else {
            let root = state.settings.workspace();
            let preview = core::workspace::read_file_preview(&root, &rel_str);
            state.selected_file_path = rel_str.clone();
            state.selected_file_preview = preview.clone();
            ui.set_selected_file_path(rel_str.into());
            ui.set_selected_file_preview(preview.into());
            sync_workspace_views(&ui, &state);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_navigate_dir_up(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if let Some(pos) = state.current_rel_dir.rfind(['/', '\\']) {
            state.current_rel_dir.truncate(pos);
        } else {
            state.current_rel_dir.clear();
        }
        sync_workspace_views(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_file_filter_changed(move |filter| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_file_filter() != filter {
            ui.set_file_filter(filter.clone());
        }
        let mut state = app.borrow_mut();
        state.file_filter = filter.to_string();
        let query = state.file_filter.trim().to_string();
        if query.is_empty() {
            // Cancel any in-flight walk and go back to the directory listing.
            FILE_SEARCH_GEN.fetch_add(1, Ordering::SeqCst);
            sync_workspace_views(&ui, &state);
        } else {
            spawn_file_search(state.bg_tx.clone(), state.settings.workspace(), query);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_create_file(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        let root = state.settings.workspace();
        let target = if state.current_rel_dir.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", state.current_rel_dir, name)
        };
        match core::workspace::create_workspace_file(&root, &target) {
            Ok(created_rel) => {
                state.selected_file_path = created_rel.clone();
                state.selected_file_preview = String::new();
                ui.set_selected_file_path(created_rel.into());
                ui.set_selected_file_preview("".into());
                sync_workspace_views(&ui, &state);
                ui.set_status("Created workspace file".into());
            }
            Err(e) => show_notice(&ui, &e, true),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_attach_preview_file(move || {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            if !state.selected_file_path.is_empty() {
                let p = state.settings.workspace().join(&state.selected_file_path);
                let rt = state.active_rt_mut();
                if !rt.attachments.contains(&p) {
                    rt.attachments.push(p);
                }
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_close_file_preview(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.selected_file_path.clear();
        state.selected_file_preview.clear();
        ui.set_selected_file_path("".into());
        ui.set_selected_file_preview("".into());
    });
}

{
    let app = app.clone();
    ui.on_open_in_explorer(move |target| {
        let state = app.borrow();
        let root = state.settings.workspace();
        let p = if target.trim().is_empty() {
            root
        } else {
            let candidate = PathBuf::from(target.as_str());
            if candidate.is_absolute() {
                candidate
            } else {
                root.join(target.as_str())
            }
        };
        core::workspace::open_in_explorer(&p);
    });
}

{
    let weak = ui.as_weak();
    ui.on_open_external(move |url| {
        let Some(ui) = weak.upgrade() else { return };
        let raw = url.as_str().trim();
        let lower = raw.to_ascii_lowercase();
        let res = if lower.starts_with("http://") || lower.starts_with("https://") {
            core::workspace::open_external_target(raw)
        } else {
            Err("Refusing to open external target — only http:// and https:// URLs are allowed".to_string())
        };
        if let Err(err) = res {
            show_notice(&ui, &err, true);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_open_workspace_html(move |rel| {
        let Some(ui) = weak.upgrade() else { return };
        let root = app.borrow().settings.workspace();
        if let Err(err) = core::workspace::open_workspace_html_preview(&root, rel.as_str()) {
            show_notice(&ui, &err, true);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_run_shell(move |cmd| {
        let Some(ui) = weak.upgrade() else { return };
        let command = cmd.trim().to_string();
        if command.is_empty() {
            return;
        }
        let (id, tx, root, pid_slot) = {
            let mut state = app.borrow_mut();
            if state.code_chat_mode == 1 {
                show_notice(&ui, "Chat mode cannot run commands. Switch to Code mode.", true);
                return;
            }
            if state.shell_history.last() != Some(&command) {
                state.shell_history.push(command.clone());
                if state.shell_history.len() > 80 {
                    let extra = state.shell_history.len() - 80;
                    state.shell_history.drain(0..extra);
                }
            }
            state.shell_hist_idx = state.shell_history.len();
            state.work_seq += 1;
            let id = format!("sh_{}", state.work_seq);
            state.active_rt_mut().terminal_entries.push(TerminalEntry {
                id: id.clone(),
                command: command.clone(),
                output: String::new(),
                status: "running".to_string(),
                running: true,
                failed: false,
            });
            (
                id,
                state.bg_tx.clone(),
                state.shell_cwd.clone(),
                state.shell_pid.clone(),
            )
        };
        ui.set_shell_input("".into());
        ui.set_shell_running(true);
        refresh(&ui, &app.borrow());
        let stream_id = id.clone();
        let stream_tx = tx.clone();
        std::thread::spawn(move || {
            let (ok, output, next_cwd) = core::workspace::run_shell_streaming(
                &root,
                &command,
                pid_slot,
                move |line| {
                    let _ = stream_tx.send(BgTaskEvent::ShellChunk {
                        id: stream_id.clone(),
                        line: line.to_string(),
                    });
                },
            );
            let _ = tx.send(BgTaskEvent::ShellDone {
                id,
                ok,
                output,
                next_cwd,
            });
        });
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_stop_shell(move || {
        let Some(ui) = weak.upgrade() else { return };
        let pid_slot = app.borrow().shell_pid.clone();
        core::workspace::kill_shell_pid(&pid_slot);
        ui.set_shell_running(false);
        ui.set_status("Stopped shell command".into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_shell_history(move |dir| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.shell_history.is_empty() {
            return;
        }
        if dir < 0 {
            if state.shell_hist_idx > 0 {
                state.shell_hist_idx -= 1;
            }
        } else if state.shell_hist_idx < state.shell_history.len() {
            state.shell_hist_idx += 1;
        }
        let next_cmd = state
            .shell_history
            .get(state.shell_hist_idx)
            .cloned()
            .unwrap_or_default();
        drop(state);
        ui.set_shell_input(next_cmd.into());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_clear_terminal(move || {
        let Some(ui) = weak.upgrade() else { return };
        app.borrow_mut().active_rt_mut().terminal_entries.clear();
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    ui.on_open_external_terminal(move || {
        let root = app.borrow().settings.workspace();
        core::workspace::open_external_terminal(&root);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pty_input(move |line| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        if state.code_chat_mode == 1 {
            show_notice(&ui, "Chat mode cannot run terminal commands. Switch to Code mode.", true);
            return;
        }
        ensure_pty_started(&mut state, &ui);
        if let Some(pty) = state.pty_session.as_ref() {
            if let Err(err) = core::pty::send_line(pty, line.as_str()) {
                show_notice(&ui, &format!("Shell write failed: {err}"), true);
            }
        }
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pty_ctrl_c(move || {
        let Some(ui) = weak.upgrade() else { return };
        let state = app.borrow();
        if let Some(pty) = state.pty_session.as_ref() {
            let _ = core::pty::send_interrupt(pty);
            ui.set_status("Sent Ctrl+C to terminal".into());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pty_restart(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        restart_pty(&mut state, &ui);
        ui.set_status("Restarted terminal session".into());
        refresh(&ui, &state);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pty_clear(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.pty_output.clear();
        drop(state);
        ui.set_pty_output("".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_pty_quote(move || {
        let Some(ui) = weak.upgrade() else { return };
        let snippet = {
            let state = app.borrow();
            let raw = if !state.pty_output.trim().is_empty() {
                state.pty_output.clone()
            } else {
                state
                    .active_rt()
                    .terminal_entries
                    .last()
                    .map(|e| format!("$ {}\n{}", e.command, e.output))
                    .unwrap_or_default()
            };
            let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
            let start = lines.len().saturating_sub(24);
            lines[start..].join("\n")
        };
        if snippet.trim().is_empty() {
            show_notice(&ui, "No terminal output to quote yet.", false);
            return;
        }
        let existing = ui.get_composer().to_string();
        let next = if existing.trim().is_empty() {
            format!("Terminal output:\n```\n{snippet}\n```\n")
        } else {
            format!("{}\n\n```\n{snippet}\n```\n", existing.trim_end())
        };
        ui.set_composer(next.into());
        ui.set_status("Quoted terminal output to composer".into());
    });
}

{
    let app = app.clone();
    ui.on_refresh_changes(move || {
        let state = app.borrow();
        spawn_changes_refresh(state.bg_tx.clone(), state.settings.workspace());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_changes_filter_changed(move |filter| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_changes_filter() != filter {
            ui.set_changes_filter(filter.clone());
        }
        let items_snapshot = {
            let mut state = app.borrow_mut();
            state.changes_filter = filter.to_string();
            state.changed_files.clone()
        };
        apply_changes_to_ui(&ui, &mut app.borrow_mut(), items_snapshot);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_stage_file(move |path, stage| {
        let Some(ui) = weak.upgrade() else { return };
        let (root, tx) = {
            let state = app.borrow();
            (state.settings.workspace(), state.bg_tx.clone())
        };
        match core::workspace::git_stage_file(&root, path.as_str(), stage) {
            Ok(()) => {
                spawn_changes_refresh(tx, root);
                ui.set_status(
                    format!(
                        "{} {}",
                        if stage { "Staged" } else { "Unstaged" },
                        path.as_str()
                    )
                    .into(),
                );
            }
            Err(err) => show_notice(&ui, &err, true),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_discard_file(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let (root, tx) = {
            let state = app.borrow();
            (state.settings.workspace(), state.bg_tx.clone())
        };
        match core::workspace::git_discard_file(&root, path.as_str()) {
            Ok(()) => {
                spawn_changes_refresh(tx, root);
                ui.set_status(format!("Discarded changes in {}", path.as_str()).into());
            }
            Err(err) => show_notice(&ui, &err, true),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_commit_staged(move |msg| {
        let Some(ui) = weak.upgrade() else { return };
        let (root, tx) = {
            let state = app.borrow();
            (state.settings.workspace(), state.bg_tx.clone())
        };
        match core::workspace::git_commit_staged(&root, msg.as_str()) {
            Ok(out) => {
                spawn_changes_refresh(tx.clone(), root.clone());
                spawn_git_refresh(tx, root);
                ui.set_status(format!("Committed: {out}").into());
                show_notice(&ui, &format!("Committed: {out}"), false);
            }
            Err(err) => show_notice(&ui, &err, true),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_diff_split_view(move || {
        let Some(ui) = weak.upgrade() else { return };
        let next = {
            let mut state = app.borrow_mut();
            state.settings.diff_split_view = !state.settings.diff_split_view;
            state.persist_settings();
            state.settings.diff_split_view
        };
        ui.set_diff_split_view(next);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_changed_file(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let key = path.to_string();
        let (items_snapshot, expanded_now, diff) = {
            let mut state = app.borrow_mut();
            let expanded_now = {
                let rt = state.active_rt_mut();
                if !rt.expanded_diff_files.remove(&key) {
                    rt.expanded_diff_files.insert(key.clone());
                }
                rt.expanded_diff_files.contains(&key)
            };
            let diff = state
                .changed_files
                .iter()
                .find(|c| c.path == key)
                .map(|c| c.diff.clone())
                .unwrap_or_default();
            state.selected_diff_path = key.clone();
            state.selected_diff_text = diff.clone();
            (state.changed_files.clone(), expanded_now, diff)
        };
        apply_changes_to_ui(&ui, &mut app.borrow_mut(), items_snapshot);
        if expanded_now {
            ui.set_selected_diff_path(path);
            ui.set_selected_diff_lines(ModelRc::new(VecModel::from(split_diff_rows(&diff))));
            ui.set_selected_diff_text(diff.into());
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_changed_file(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let target = path.to_string();
        let mut state = app.borrow_mut();
        let diff = state
            .changed_files
            .iter()
            .find(|c| c.path == target)
            .map(|c| c.diff.clone())
            .unwrap_or_default();
        state.selected_diff_path = target.clone();
        state.selected_diff_text = diff.clone();
        ui.set_selected_diff_path(target.into());
        ui.set_selected_diff_lines(ModelRc::new(VecModel::from(split_diff_rows(&diff))));
        ui.set_selected_diff_text(diff.into());
    });
}
}

pub fn wire_settings(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Settings, Appearance, Providers, MCP, Skills, Engine Restart ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_select_palette(move |val| {
        let Some(ui) = weak.upgrade() else { return };
        let pal = val.to_string();
        let mut state = app.borrow_mut();
        if pal == "wiggle-light" {
            state.settings.theme = "light".to_string();
            state.settings.ui_palette = "wiggle-light".to_string();
        } else {
            state.settings.theme = "graphite".to_string();
            state.settings.ui_palette = "wiggle".to_string();
        }
        state.persist_settings();
        core::palette::apply(&ui, &state.settings);
        sync_appearance_to_ui(&ui, &state.settings);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_light_theme(move |light| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.settings.theme = if light { "light" } else { "graphite" }.to_string();
        state.settings.ui_palette = if light { "wiggle-light" } else { "wiggle" }.to_string();
        state.persist_settings();
        core::palette::apply(&ui, &state.settings);
        sync_appearance_to_ui(&ui, &state.settings);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_density_compact(move |compact| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.settings.density = if compact { "compact" } else { "comfortable" }.to_string();
        state.persist_settings();
        core::palette::apply(&ui, &state.settings);
        sync_appearance_to_ui(&ui, &state.settings);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_high_contrast(move |strong| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = app.borrow_mut();
        state.settings.contrast = if strong { "strong" } else { "default" }.to_string();
        state.persist_settings();
        core::palette::apply(&ui, &state.settings);
        sync_appearance_to_ui(&ui, &state.settings);
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_save_api_key(move |prov, key| {
        let Some(ui) = weak.upgrade() else { return };
        let prov_s = prov.to_string();
        let key_s = key.to_string();
        // Clear plaintext key from UI snapshot immediately regardless of outcome.
        ui.set_api_key_value("".into());
        let bin = engine::acp::engine_binary();
        match core::opencode_info::save_provider_api_key(&bin, prov_s.as_str(), key_s.as_str()) {
            Ok(msg) => {
                ui.set_settings_feedback(msg.into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

ui.on_launch_auth_login(|| {
    let bin = engine::acp::engine_binary();
    core::opencode_info::launch_auth_login_terminal(&bin);
});

{
    let app = app.clone();
    ui.on_refresh_providers(move || {
        let state = app.borrow();
        spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_add_mcp_server(move |name, url| {
        let Some(ui) = weak.upgrade() else { return };
        match core::opencode_info::add_remote_mcp_server(name.as_str(), url.as_str()) {
            Ok(msg) => {
                ui.set_new_mcp_name("".into());
                ui.set_new_mcp_url("".into());
                ui.set_settings_feedback(format!("{msg} — restart engine to activate tools").into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_add_mcp_server_typed(move |name, transport, target| {
        let Some(ui) = weak.upgrade() else { return };
        match core::opencode_info::add_mcp_server_entry(name.as_str(), transport.as_str(), target.as_str()) {
            Ok(msg) => {
                ui.set_new_mcp_name("".into());
                ui.set_new_mcp_url("".into());
                ui.set_settings_feedback(format!("{msg} — restart engine to activate tools").into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_toggle_mcp_server(move |name, enabled| {
        let Some(ui) = weak.upgrade() else { return };
        match core::opencode_info::toggle_mcp_server(name.as_str(), enabled) {
            Ok(msg) => {
                ui.set_settings_feedback(format!("{msg} — restart engine to apply").into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_remove_mcp_server(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        match core::opencode_info::remove_mcp_server(name.as_str()) {
            Ok(msg) => {
                ui.set_settings_feedback(format!("{msg} — restart engine to apply").into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_search_settings(move |query| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_settings_query() != query {
            ui.set_settings_query(query.clone());
        }
        app.borrow_mut().settings_query = query.to_string();
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return;
        }
        let sec = if q.contains("notif") || q.contains("bell") || q.contains("sound") || q.contains("alert") {
            Some(1)
        } else if q.contains("account") || q.contains("email") || q.contains("github") || q.contains("discord") || q.contains("profile") || q.contains("sign") {
            Some(2)
        } else if q.contains("theme") || q.contains("appear") || q.contains("dark") || q.contains("light") || q.contains("palette") || q.contains("contrast") || q.contains("font") || q.contains("porcelain") || q.contains("matte") {
            Some(3)
        } else if q.contains("usage") || q.contains("limit") || q.contains("quota") || q.contains("token") || q.contains("streak") || q.contains("daily") || q.contains("hours") {
            Some(4)
        } else if q.contains("bill") || q.contains("plan") || q.contains("sub") || q.contains("price") || q.contains("pro") || q.contains("free") || q.contains("upgrade") || q.contains("card") {
            Some(5)
        } else if q.contains("provider") || q.contains("auth") || q.contains("oauth") || q.contains("openai") || q.contains("anthropic") || (q.contains("api") && q.contains("key")) {
            Some(6)
        } else if q.contains("mcp") || q.contains("server") || q.contains("stdio") || q.contains("tool") || q.contains("dev") || q.contains("api") {
            Some(7)
        } else if q.contains("project") || q.contains("repo") || q.contains("git") || q.contains("branch") || q.contains("worktree") || q.contains("workspace") || q.contains("folder") || q.contains("suggest") || q.contains("mission") || q.contains("compact") || q.contains("wiggle.md") || q.contains("agents.md") {
            Some(8)
        } else if q.contains("skill") {
            Some(9)
        } else if q.contains("short") || q.contains("keybind") || q.contains("key") || q.contains("engine") || q.contains("acp") || q.contains("restart") {
            Some(10)
        } else if q.contains("app") || q.contains("download") || q.contains("desktop") || q.contains("update") || q.contains("version") || q.contains("stderr") || q.contains("log") {
            Some(11)
        } else if q.contains("archiv") || q.contains("restore") || q.contains("trash") || q.contains("deleted") {
            Some(12)
        } else if q.contains("general") || q.contains("default") || q.contains("threshold") {
            Some(0)
        } else {
            None
        };
        if let Some(target_sec) = sec {
            ui.set_settings_section(target_sec);
        }
    });
}

{
    let app = app.clone();
    ui.on_refresh_mcp(move || {
        let state = app.borrow();
        spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_configure_ai_browser_mcp(move |kind| {
        let Some(ui) = weak.upgrade() else { return };
        match core::opencode_info::configure_ai_browser_mcp(kind.as_str()) {
            Ok(msg) => {
                ui.set_settings_feedback(msg.clone().into());
                ui.set_status(format!("{msg} · restart engine to activate").into());
                let state = app.borrow();
                spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
            }
            Err(err) => {
                ui.set_settings_feedback(err.clone().into());
                show_notice(&ui, &err, true);
            }
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_create_skill(move |name, desc, body| {
        let Some(ui) = weak.upgrade() else { return };
        let ws = app.borrow().settings.workspace();
        match core::opencode_info::create_workspace_skill(&ws, name.as_str(), desc.as_str(), body.as_str()) {
            Ok(path) => {
                ui.set_new_skill_name("".into());
                ui.set_new_skill_desc("".into());
                ui.set_new_skill_body("".into());
                ui.set_settings_feedback(format!("Created skill {}", path.display()).into());
                spawn_env_info_refresh(app.borrow().bg_tx.clone(), ws);
            }
            Err(err) => ui.set_settings_feedback(err.into()),
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_restart_engine(move || {
        let Some(ui) = weak.upgrade() else { return };
        let ws = {
            let mut state = app.borrow_mut();
            let is_chat_mode = state.code_chat_mode == 1;
            let chat_model = state.chat_model.clone();
            let model = if is_chat_mode && !engine::fast_chat::is_kilo_free_model(&chat_model) {
                Some(chat_model.clone())
            } else {
                engine_model(&state.settings)
            };
            let rt = state.active_rt_mut();
            let ws = rt.cwd.clone();
            let sid = rt.remote_session_id().map(|s| s.to_string());
            rt.engine = None;
            rt.fast_chat = None;
            rt.active_turn_is_fast_chat = false;
            rt.pending_fast_chat_fallback = None;
            rt.turns.failed();
            rt.turn_started_at = None;
            rt.active_working_id = None;
            rt.permissions.clear();
            rt.last_error.clear();
            if is_chat_mode && engine::fast_chat::is_kilo_free_model(&chat_model) {
                rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
            } else {
                let init = if let Some(session_id) = sid {
                    rt.replaying = true;
                    engine::worker::InitialSession::Load {
                        session_id,
                        workspace: ws.clone(),
                        model,
                    }
                } else {
                    engine::worker::InitialSession::New {
                        workspace: ws.clone(),
                        model,
                    }
                };
                let worker = engine::worker::EngineWorker::start_with(init);
                if is_chat_mode {
                    worker.set_config("mode", "chat");
                }
                rt.engine = Some(worker);
                rt.engine_info_label = "Wiggle ACP".to_string();
            }
            ws
        };
        ui.set_status("Restarting active engine…".into());
        ui.set_settings_feedback("Restarted engine worker for the active chat.".into());
        spawn_env_info_refresh(app.borrow().bg_tx.clone(), ws);
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_turn_completion_badge(move |enabled| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            state.settings.notifications_badge = enabled;
            state.persist_settings();
        }
        ui.set_turn_completion_badge(enabled);
        ui.set_settings_feedback(
            if enabled {
                "Turn completion badge & notification logging enabled"
            } else {
                "Turn completion notifications muted"
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_set_desktop_notifications(move |enabled| {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            state.settings.desktop_notifications = enabled;
            state.persist_settings();
        }
        ui.set_desktop_notifications(enabled);
        ui.set_settings_feedback(
            if enabled {
                "Desktop failure & approval alerts enabled"
            } else {
                "Desktop alerts disabled"
            }
            .into(),
        );
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_clear_notifications(move || {
        let Some(ui) = weak.upgrade() else { return };
        app.borrow_mut().notifications.clear();
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_mark_notifications_read(move || {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut state = app.borrow_mut();
            for n in &mut state.notifications {
                n.unread = false;
            }
        }
        refresh(&ui, &app.borrow());
    });
}

{
    let weak = ui.as_weak();
    ui.on_set_new_mcp_transport(move |transport| {
        if let Some(ui) = weak.upgrade() {
            ui.set_new_mcp_transport(transport);
        }
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_save_repo_instructions(move |filename, content| {
        let Some(ui) = weak.upgrade() else { return };
        let fname = if filename.trim().is_empty() {
            "WIGGLE.md".to_string()
        } else {
            filename.trim().to_string()
        };
        let ws = app.borrow().settings.workspace();
        match core::workspace::write_repo_instructions(&ws, &fname, content.as_str()) {
            Ok(()) => {
                {
                    let mut state = app.borrow_mut();
                    state.repo_instructions_file = fname.clone();
                    state.repo_instructions_text = content.to_string();
                }
                ui.set_repo_instructions_file(fname.clone().into());
                ui.set_repo_instructions_preview(content);
                ui.set_settings_feedback(format!("Saved {fname} in workspace").into());
                ui.set_status(format!("Saved {fname}").into());
            }
            Err(err) => {
                ui.set_settings_feedback(err.clone().into());
                show_notice(&ui, &err, true);
            }
        }
    });
}

{
    let app = app.clone();
    ui.on_open_app_folder(move |kind| {
        let target = match kind.as_str() {
            "config" => core::settings::config_dir(),
            "engine" => engine::acp::engine_binary()
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| app.borrow().settings.workspace()),
            "engine-config" | "opencode" => core::engine_env::engine_config_dir(),
            _ => app.borrow().settings.workspace(),
        };
        core::workspace::open_in_explorer(&target);
    });
}
}

pub fn wire_permissions(ui: &AppWindow, app: &Rc<RefCell<App>>) {
// --- Permissions ---
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_allow_permission(move || {
        if let Some(ui) = weak.upgrade() {
            answer_permission(&app, &ui, PermissionChoice::AllowOnce);
        }
    });
}
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_allow_always_permission(move || {
        if let Some(ui) = weak.upgrade() {
            answer_permission(&app, &ui, PermissionChoice::AllowAlways);
        }
    });
}
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_reject_permission(move || {
        if let Some(ui) = weak.upgrade() {
            answer_permission(&app, &ui, PermissionChoice::Reject);
        }
    });
}
{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_answer_permission_option(move |option_id| {
        let Some(ui) = weak.upgrade() else { return };
        let opt = option_id.to_string();
        {
            let mut state = app.borrow_mut();
            state.work_seq += 1;
            let id = format!("perm_{}", state.work_seq);
            let rt = state.active_rt_mut();
            let Some(pending) = rt.permissions.pop_front() else {
                return;
            };
            let label = pending
                .options
                .iter()
                .find(|o| o.option_id == opt)
                .map(|o| o.label.clone())
                .unwrap_or_else(|| opt.clone());
            if let Some(fc) = rt
                .fast_chat
                .as_ref()
            {
                if fc.owns_question_request(pending.request_id) {
                    let _ = fc.answer_question(pending.request_id, opt.clone());
                } else if fc.owns_permission_request(pending.request_id) {
                    let choice = match opt.trim().to_ascii_lowercase().as_str() {
                        "allow_always" | "always" => PermissionChoice::AllowAlways,
                        "allow_once" | "allow" | "once" => PermissionChoice::AllowOnce,
                        _ => PermissionChoice::Reject,
                    };
                    fc.answer_permission(pending.request_id, choice);
                }
            } else if pending.request_id < 1_000_000 {
                if let Some(engine) = rt.engine.as_ref() {
                    engine.answer_permission_option(pending.request_id, opt);
                }
            }
            let tid = rt.current_turn_id;
            push_block_rt(
                rt,
                TranscriptBlock {
                    id,
                    kind: 7,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: format!("Answered ({}): {label}", pending.title),
                    expanded: false,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
        }
        ui.set_status("Working…".into());
        refresh(&ui, &app.borrow());
    });
}

{
    let app = app.clone();
    let weak = ui.as_weak();
    ui.on_answer_permission_text(move |answer| {
        let Some(ui) = weak.upgrade() else { return };
        let trimmed = answer.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        {
            let mut state = app.borrow_mut();
            state.work_seq += 1;
            let id = format!("perm_{}", state.work_seq);
            let rt = state.active_rt_mut();
            let Some(pending) = rt.permissions.pop_front() else {
                return;
            };
            if let Some(fc) = rt
                .fast_chat
                .as_ref()
            {
                if fc.owns_question_request(pending.request_id) {
                    let _ = fc.answer_question(pending.request_id, trimmed.clone());
                } else if fc.owns_permission_request(pending.request_id) {
                    let norm = trimmed.to_ascii_lowercase();
                    let choice = match norm.as_str() {
                        "always" | "allow always" | "allow_always" | "always allow" => {
                            PermissionChoice::AllowAlways
                        }
                        "allow" | "allow once" | "allow_once" | "yes" | "y" | "ok" | "approve"
                        | "once" | "proceed" => PermissionChoice::AllowOnce,
                        _ => PermissionChoice::Reject,
                    };
                    fc.answer_permission(pending.request_id, choice);
                }
            } else if pending.request_id < 1_000_000 {
                if let Some(engine) = rt.engine.as_ref() {
                    engine.answer_permission_text(pending.request_id, trimmed.clone());
                }
            }
            let tid = rt.current_turn_id;
            push_block_rt(
                rt,
                TranscriptBlock {
                    id,
                    kind: 7,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: format!("Answered ({}): {trimmed}", pending.title),
                    expanded: false,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
        }
        ui.set_status("Working…".into());
        refresh(&ui, &app.borrow());
    });
}
}
