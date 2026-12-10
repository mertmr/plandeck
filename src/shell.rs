//! Keyboard shortcuts, screenshot support and the eframe entry point.

use crate::app::*;
use crate::dialogs::Dialog;
use crate::modern::{CARD_R, COMPACT_H, COMPACT_W, PAD, SUMMARY_H, TOOLBAR_H, TOPBAR_H, TOPBAR_H_COMPACT};
use crate::theme::ThemeMode;
use egui::*;

fn bind(i: &mut InputState, acts: &mut Vec<Action>, list: &[(Modifiers, Key, Action)]) {
    for (m, k, a) in list { if i.consume_key(*m, *k) { acts.push(a.clone()); } }
}

impl eframe::App for PlanApp {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if ON_WEB && self.touch.process(raw, |p| crate::touch::over_view(ctx, self.touch_area, p)) { ctx.request_repaint(); }
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.frame(ui))) { self.after_bug(&ctx, e); }
    }
}

impl PlanApp {
    fn resolve_theme(&mut self, ctx: &Context) {
        let dark = match self.prefs.theme {
            ThemeMode::Light => false, ThemeMode::Dark => true,
            ThemeMode::System => std::env::var("PLANDECK_THEME").map(|v| v == "dark").unwrap_or_else(|_| ctx.system_theme() == Some(Theme::Dark)),
        };
        if self.dark_applied != Some(dark) { crate::theme::apply(ctx, dark); self.dark_applied = Some(dark); }
    }

    fn keyboard(&mut self, ctx: &Context) {
        if self.dialog.is_some() { return; }
        let editing = self.edit.is_some() || self.palette.is_some() || ctx.memory(|m| m.focused().is_some());
        let typing = self.edit.is_some() || ctx.egui_wants_keyboard_input();
        let task_view = matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet);
        let (menu_closed, mut clear_sel, mut acts) = (self.menu.is_none(), false, vec![]);
        ctx.input_mut(|i| {
            let (cmd, none, shift) = (Modifiers::COMMAND, Modifiers::NONE, Modifiers::SHIFT);
            let (cmd_s, alt_s, ctrl_s) = (cmd | shift, Modifiers::ALT | shift, Modifiers::CTRL | shift);
            if i.consume_key(cmd_s, Key::S) { acts.push(Action::SaveAs); }
            if !typing {
                if i.consume_key(cmd_s, Key::Z) || i.consume_key(cmd, Key::Y) { acts.push(Action::Redo); }
                if i.consume_key(cmd, Key::Z) { acts.push(Action::Undo); }
            }
            bind(i, &mut acts, &[
                (cmd, Key::S, Action::Save), (cmd, Key::O, Action::Open), (cmd, Key::N, Action::New),
                (cmd, Key::K, Action::CommandPalette), (cmd, Key::F, Action::FocusSearch), (cmd, Key::Backslash, Action::ToggleSidebar),
            ]);
            for (k, v) in [(Key::Num1, View::Grid), (Key::Num2, View::Board), (Key::Num3, View::Gantt), (Key::Num4, View::Tracking), (Key::Num5, View::TaskSheet), (Key::Num6, View::Calendar), (Key::Num7, View::Network), (Key::Num8, View::Resources), (Key::Num9, View::Assistant)] {
                if i.consume_key(cmd, k) && !(ON_WEB && v == View::Assistant) { acts.push(Action::SetView(v)); }
            }
            if editing { return; }
            bind(i, &mut acts, &[(none, Key::F1, Action::About), (cmd, Key::A, Action::SelectAll)]);
            if task_view || self.view == View::Board { bind(i, &mut acts, &[(cmd, Key::C, Action::Copy), (cmd, Key::X, Action::Cut), (cmd, Key::V, Action::Paste), (cmd, Key::D, Action::Duplicate)]); }
            if i.consume_key(ctrl_s, Key::F5) { acts.push(Action::ScrollToTask); }
            if menu_closed && i.consume_key(none, Key::Escape) { clear_sel = true; }
            if self.view != View::Assistant {
                bind(i, &mut acts, &[
                    (cmd_s, Key::F2, Action::Unlink), (cmd, Key::F2, Action::Link), (cmd, Key::L, Action::Link),
                    (alt_s, Key::ArrowRight, Action::Indent), (none, Key::Tab, Action::Indent), (alt_s, Key::ArrowLeft, Action::Outdent), (shift, Key::Tab, Action::Outdent),
                    (alt_s, Key::ArrowUp, Action::MoveUp), (alt_s, Key::ArrowDown, Action::MoveDown), (none, Key::Insert, Action::InsertTask), (cmd, Key::I, Action::InsertTask),
                    (none, Key::Delete, Action::Delete), (none, Key::Backspace, Action::Delete),
                ]);
            }
            bind(i, &mut acts, &[(shift, Key::F2, Action::TaskInfo), (cmd, Key::Plus, Action::ZoomIn), (cmd, Key::Equals, Action::ZoomIn), (cmd, Key::Minus, Action::ZoomOut)]);
        });
        if clear_sel { self.sel.clear(); self.res_sel = None; }
        if !editing && menu_closed && task_view {
            let typed = ctx.input_mut(|i| {
                if i.modifiers.command || i.modifiers.ctrl { return None; }
                let k = i.events.iter().position(|e| matches!(e, Event::Text(t) if !t.trim().is_empty()))?;
                match i.events.remove(k) { Event::Text(t) => Some(t), _ => None }
            });
            if let Some(t) = typed {
                self.welcome_hidden = true; self.start_edit(self.primary().unwrap_or(self.proj.tasks.len()), Col::Name);
                if let Some(e) = &mut self.edit { e.text = t; ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("plandeck_cell_edit"))); }
                self.actions.extend(acts); return;
            }
            let (up, down, edit) = ctx.input(|i| if i.modifiers.is_none() { (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::F2) || i.key_pressed(Key::Enter)) } else { (false, false, false) });
            if up || down {
                let vis = self.nav_rows();
                let next = match self.primary().and_then(|p| vis.iter().position(|&v| v == p)) { Some(c) if up => c.saturating_sub(1), Some(c) => c + 1, None => 0 };
                if let Some(&r) = vis.get(next) { (self.sel, self.anchor, self.pending_scroll_to) = (vec![r], Some(r), Some(r)); }
                else if down { self.sel.clear(); self.start_edit(self.proj.tasks.len(), Col::Name); }
            }
            if edit { if let Some(p) = self.primary() { self.start_edit(p, Col::Name); } }
        }
        self.actions.extend(acts);
    }

    pub(crate) fn nav_rows(&self) -> Vec<usize> { if self.view == View::Grid { self.grid_task_rows() } else { self.visible_rows() } }

    fn update_title(&mut self, ctx: &Context) {
        let t = format!("{}{} - PlanDeck", self.display_name(), if self.dirty { " •" } else { "" });
        if t == self.last_title { return; }
        ctx.send_viewport_cmd(ViewportCommand::Title(t.clone()));
        #[cfg(target_arch = "wasm32")]
        crate::storage::set_title(&t);
        self.last_title = t;
    }

    fn handle_screenshot(&mut self, ctx: &Context) {
        let Some(s) = &mut self.shot else { return };
        s.frames += 1;
        ctx.request_repaint();
        if s.frames >= 120 && !s.requested { s.requested = true; ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default())); }
        if let Some(img) = ctx.input(|i| i.raw.events.iter().find_map(|e| if let Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None })) {
            let [w, h] = img.size;
            let buf: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
            if let Some(parent) = s.path.parent() { let _ = std::fs::create_dir_all(parent); }
            match image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                Some(im) => if let Err(e) = im.save(&s.path) { eprintln!("screenshot save failed: {e}"); } else { println!("saved screenshot to {}", s.path.display()); },
                None => eprintln!("screenshot buffer mismatch"),
            }
            self.allow_close = true; ctx.send_viewport_cmd(ViewportCommand::Close); std::process::exit(0);
        }
        if s.frames > 3000 { eprintln!("screenshot timed out"); std::process::exit(2); }
    }

    fn autosave(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if !self.dirty { self.dirty_since = None; return; }
        let (since, secs) = (*self.dirty_since.get_or_insert(now), self.prefs.autosave_every() as f64);
        if !self.prefs.autosaves() || self.path.is_none() || self.shot.is_some() { return; }
        if now < since + secs { ctx.request_repaint_after(std::time::Duration::from_secs_f64(since + secs - now)); return; }
        let busy = self.dialog.is_some() || self.edit.is_some() || self.drag.is_some() || self.board_drag.is_some() || self.col_drag.is_some() || ctx.input(|i| i.pointer.any_down());
        if busy { ctx.request_repaint_after(std::time::Duration::from_secs_f64(secs.min(5.0))); return; }
        let Some(path) = self.path.clone() else { return };
        let (name, before) = (path.file_name().unwrap_or_default().to_string_lossy().to_string(), self.status.clone());
        if self.save_to(path) {
            self.status = if secs < 60.0 { before } else { format!("Auto-saved {name}") };
            self.dirty_since = None;
        } else {
            let why = match self.dialog.take() { Some(Dialog::Message { text, .. }) => text, other => { self.dialog = other; String::new() } };
            self.status = if why.is_empty() { format!("Couldn't auto-save {name}") } else { format!("Couldn't auto-save {name}: {why}") };
            self.dirty_since = Some(now + (30.0 - secs).max(0.0));
        }
    }

    fn handle_drops(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(p) = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty())) { self.actions.push(Action::OpenPath(p)); }
            #[cfg(target_os = "macos")]
            if let Some(p) = crate::macos_open::take().into_iter().next() { self.actions.push(Action::OpenPath(p)); }
        }
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(f) = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.web_file().cloned())) { crate::storage::read_picked(f, "open"); }
            if let Some(link) = crate::storage::take_shared_link() { self.actions.push(Action::OpenSharedLink(link)); }
            for (purpose, p) in crate::storage::take_picked() {
                match purpose { "compare" => self.compare_with(p), "merge" => self.open_merge(Some(p)), _ => self.actions.push(Action::OpenPath(p)) }
            }
            crate::storage::set_unsaved(self.dirty);
        }
    }

    pub fn after_bug(&mut self, ctx: &Context, e: Box<dyn std::any::Any + Send>) {
        let (now, kept) = (ctx.input(|i| i.time), (self.dirty || self.path.is_none()) && self.write_copy());
        if self.bug_at.is_some_and(|t| now - t < 60.0) { std::panic::resume_unwind(e); }
        self.bug_at = Some(now);
        let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("unknown");
        (self.edit, self.drag, self.board_drag, self.col_drag, self.palette) = (None, None, None, None, None);
        self.sel.retain(|&i| i < self.proj.tasks.len());
        let kept = if kept { " A copy of the plan with your unsaved changes has been kept: if PlanDeck closes before you save, it offers the copy when it starts again." } else { "" };
        self.dialog = Some(Dialog::Message { title: "Something went wrong".into(), text: format!("PlanDeck hit a bug and stopped what it was doing. Your plan is still open.{kept}\n\nDetails: {why}") });
        ctx.request_repaint();
    }

    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.resolve_theme(&ctx); self.handle_screenshot(&ctx); self.handle_drops(&ctx); self.assistant_poll();
        if self.palette.is_none() { self.keyboard(&ctx); }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.dirty {
            if self.quit_or_ask() { self.allow_close = true; } else { ctx.send_viewport_cmd(ViewportCommand::CancelClose); }
        }
        self.anchors.clear();
        if self.shot.is_none() && (ctx.zoom_factor() - self.prefs.ui_scale).abs() > 0.001 { ctx.set_zoom_factor(self.prefs.ui_scale.clamp(0.8, 1.6)); }
        let (welcome, screen) = (self.show_welcome(), ctx.content_rect());
        self.compact = screen.width() < COMPACT_W || screen.height() < COMPACT_H;
        if !self.compact { self.drawer_open = false; }
        let (pad, t) = (if self.compact { 8.0 } else { PAD }, th());
        if !self.compact {
            Panel::left("sidebar").frame(Frame::NONE.fill(t.sidebar)).exact_size(self.sidebar_width()).resizable(false).show_separator_line(false).show(ui, |ui| self.sidebar(ui));
        }
        CentralPanel::default().frame(Frame::NONE.fill(t.bg)).show(ui, |ui| {
            let full = ui.max_rect();
            let top = Rect::from_min_size(full.min, vec2(full.width(), if self.compact { TOPBAR_H_COMPACT } else { TOPBAR_H }));
            let tb = Rect::from_min_size(pos2(full.left(), top.bottom()), vec2(full.width(), TOOLBAR_H));
            self.topbar(ui, top); self.toolbar(ui, tb);
            let mut y = tb.bottom() + 2.0;
            if !welcome && !self.compact && matches!(self.view, View::Grid | View::Board) && !self.prefs.hide_summary && full.height() > 560.0 {
                let sr = Rect::from_min_max(pos2(full.left() + PAD, y), pos2(full.right() - PAD, y + SUMMARY_H));
                self.summary_cards(ui, sr); y = sr.bottom() + 14.0;
            }
            let (card, p) = (Rect::from_min_max(pos2(full.left() + pad, y), pos2(full.right() - pad, full.bottom() - pad)), ui.painter().clone());
            crate::modern::shadow(&p, card, CARD_R, 10, 1); p.rect_filled(card, CARD_R, t.surface);
            let mut inner = card.shrink(1.0);
            if self.show_timeline && matches!(self.view, View::Gantt | View::Tracking | View::TaskSheet) {
                let tr = Rect::from_min_size(inner.min, vec2(inner.width(), 66.0));
                let mut cui = ui.new_child(UiBuilder::new().max_rect(tr));
                cui.set_clip_rect(tr); self.timeline(&mut cui);
                p.line_segment([pos2(tr.left(), tr.bottom()), pos2(tr.right(), tr.bottom())], Stroke::new(1.0, t.line));
                inner.min.y = tr.bottom() + 1.0;
            }
            self.touch_area = inner;
            let mut cui = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("view"));
            cui.set_clip_rect(inner);
            #[cfg(test)]
            if std::mem::take(&mut self.bug_next_frame) { panic!("on purpose"); }
            match self.view {
                _ if welcome => self.welcome_view(&mut cui), View::Grid => self.grid_view(&mut cui), View::Board => self.board_view(&mut cui),
                View::Gantt | View::Tracking | View::TaskSheet => self.task_view(&mut cui), View::Resources => self.resource_sheet(&mut cui),
                View::Workload => self.workload_view(&mut cui), View::Network => self.network(&mut cui),
                View::Calendar => self.calendar_view(&mut cui), View::Assistant => self.assistant_view(&mut cui),
            }
            let fg = ui.painter().clone().with_layer_id(LayerId::new(Order::Middle, Id::new("card_mask"))).with_clip_rect(full);
            crate::modern::mask_corners(&fg, card, CARD_R, t.bg); fg.rect_stroke(card, CARD_R, Stroke::new(1.0, t.line), StrokeKind::Inside);
        });
        if self.compact && self.drawer_open { self.drawer(&ctx); }
        self.show_menu(&ctx); self.show_palette(&ctx);
        self.updater.set_config(!self.prefs.manual_updates, &self.prefs.skip_version);
        if let Some(n) = self.updater.take_notice() { self.status = n; }
        self.update_card(&ctx); self.toast(&ctx); self.show_dialogs(&ctx); self.draw_tips(&ctx); self.draw_confetti(&ctx);
        for a in std::mem::take(&mut self.actions) {
            if a == Action::AssignResources {
                if self.primary().is_some() { self.apply(Action::TaskInfo, &ctx); if let Some(Dialog::TaskInfo(st)) = &mut self.dialog { st.tab = 2; } }
                else { self.status = "Select a task first, then pick its resources.".into(); }
                continue;
            }
            self.apply(a, &ctx);
        }
        if self.allow_close && self.shot.is_none() { ctx.send_viewport_cmd(ViewportCommand::Close); }
        self.autosave(&ctx); self.recovery_tick(&ctx); self.refresh_today(&ctx); self.update_title(&ctx);
    }
}
