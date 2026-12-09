//! Keyboard shortcuts, screenshot support and the eframe entry point.

use crate::app::*;
use crate::dialogs::Dialog;
use crate::modern::{CARD_R, COMPACT_H, COMPACT_W, PAD, SUMMARY_H, TOOLBAR_H, TOPBAR_H, TOPBAR_H_COMPACT};
use egui::*;

impl PlanApp {
    fn resolve_theme(&mut self, ctx: &Context) {
        let dark = match self.prefs.theme {
            crate::theme::ThemeMode::Light => false,
            crate::theme::ThemeMode::Dark => true,
            crate::theme::ThemeMode::System => std::env::var("PLANDECK_THEME").map(|v| v == "dark").unwrap_or_else(|_| ctx.system_theme() == Some(Theme::Dark)),
        };
        if self.dark_applied != Some(dark) {
            crate::theme::apply(ctx, dark);
            self.dark_applied = Some(dark);
        }
    }

    fn keyboard(&mut self, ctx: &Context) {
        if self.dialog.is_some() {
            return;
        }
        let editing = self.edit.is_some() || self.palette.is_some() || ctx.memory(|m| m.focused().is_some());
        // typing in a cell or a text box, whose own undo Cmd+Z then is
        let typing = self.edit.is_some() || ctx.egui_wants_keyboard_input();
        let task_view = matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet);
        let selection_view = matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet);
        let menu_closed = self.menu.is_none();
        let assistant_page = self.view == View::Assistant;
        let mut clear_sel = false;
        let mut acts = vec![];
        ctx.input_mut(|i| {
            let cmd = Modifiers::COMMAND;
            if i.consume_key(cmd | Modifiers::SHIFT, Key::S) {
                acts.push(Action::SaveAs);
            }
            // while a cell is being edited these are the text box's own undo and redo; undoing the
            // plan under an open edit would move its row onto another task
            if !typing && (i.consume_key(cmd | Modifiers::SHIFT, Key::Z) || i.consume_key(cmd, Key::Y)) {
                acts.push(Action::Redo);
            }
            if !typing && i.consume_key(cmd, Key::Z) {
                acts.push(Action::Undo);
            }
            if i.consume_key(cmd, Key::S) {
                acts.push(Action::Save);
            }
            if i.consume_key(cmd, Key::O) {
                acts.push(Action::Open);
            }
            if i.consume_key(cmd, Key::N) {
                acts.push(Action::New);
            }
            if i.consume_key(cmd, Key::K) {
                acts.push(Action::CommandPalette);
            }
            if i.consume_key(cmd, Key::F) {
                acts.push(Action::FocusSearch);
            }
            if i.consume_key(cmd, Key::Backslash) {
                acts.push(Action::ToggleSidebar);
            }
            let views = [View::Grid, View::Board, View::Gantt, View::Tracking, View::TaskSheet, View::Calendar, View::Network, View::Resources, View::Assistant];
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (k, v) in keys.iter().zip(views) {
                if i.consume_key(cmd, *k) && !(ON_WEB && v == View::Assistant) {
                    acts.push(Action::SetView(v));
                }
            }
            if editing {
                return;
            }
            if i.consume_key(Modifiers::NONE, Key::F1) {
                acts.push(Action::About);
            }
            if i.consume_key(cmd, Key::A) {
                acts.push(Action::SelectAll);
            }
            if selection_view {
                if i.consume_key(cmd, Key::C) {
                    acts.push(Action::Copy);
                }
                if i.consume_key(cmd, Key::X) {
                    acts.push(Action::Cut);
                }
                if i.consume_key(cmd, Key::V) {
                    acts.push(Action::Paste);
                }
                if i.consume_key(cmd, Key::D) {
                    acts.push(Action::Duplicate);
                }
            }
            if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::F5) {
                acts.push(Action::ScrollToTask);
            }
            if menu_closed && i.consume_key(Modifiers::NONE, Key::Escape) {
                clear_sel = true;
            }
            // the selection isn't visible on the Assistant page, so these mustn't change tasks there
            if !assistant_page {
                if i.consume_key(cmd | Modifiers::SHIFT, Key::F2) {
                    acts.push(Action::Unlink);
                }
                if i.consume_key(cmd, Key::F2) || i.consume_key(cmd, Key::L) {
                    acts.push(Action::Link);
                }
                if i.consume_key(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowRight) || i.consume_key(Modifiers::NONE, Key::Tab) {
                    acts.push(Action::Indent);
                }
                if i.consume_key(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowLeft) || i.consume_key(Modifiers::SHIFT, Key::Tab) {
                    acts.push(Action::Outdent);
                }
                if i.consume_key(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowUp) {
                    acts.push(Action::MoveUp);
                }
                if i.consume_key(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowDown) {
                    acts.push(Action::MoveDown);
                }
                if i.consume_key(Modifiers::NONE, Key::Insert) || i.consume_key(cmd, Key::I) {
                    acts.push(Action::InsertTask);
                }
                if i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace) {
                    acts.push(Action::Delete);
                }
            }
            if i.consume_key(Modifiers::SHIFT, Key::F2) {
                acts.push(Action::TaskInfo);
            }
            if i.consume_key(cmd, Key::Plus) || i.consume_key(cmd, Key::Equals) {
                acts.push(Action::ZoomIn);
            }
            if i.consume_key(cmd, Key::Minus) {
                acts.push(Action::ZoomOut);
            }
        });
        if clear_sel {
            self.sel.clear();
            self.res_sel = None;
        }
        // Start typing on a selected row to rename it (or to add a task when nothing is selected).
        if !editing && menu_closed && task_view {
            let typed = ctx.input_mut(|i| {
                if i.modifiers.command || i.modifiers.ctrl {
                    return None;
                }
                let k = i.events.iter().position(|e| matches!(e, Event::Text(t) if !t.trim().is_empty()))?;
                match i.events.remove(k) {
                    Event::Text(t) => Some(t),
                    _ => None,
                }
            });
            if let Some(t) = typed {
                self.welcome_hidden = true;
                let row = self.primary().unwrap_or(self.proj.tasks.len());
                self.start_edit(row, Col::Name);
                if let Some(e) = &mut self.edit {
                    e.text = t;
                    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("plandeck_cell_edit")));
                }
                self.actions.extend(acts);
                return;
            }
        }
        if !editing && menu_closed && task_view {
            let (up, down, f2, enter) = ctx.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp) && i.modifiers.is_none(),
                    i.key_pressed(Key::ArrowDown) && i.modifiers.is_none(),
                    i.key_pressed(Key::F2) && i.modifiers.is_none(),
                    i.key_pressed(Key::Enter) && i.modifiers.is_none(),
                )
            });
            if up || down {
                let vis = self.nav_rows();
                let cur = self.primary().and_then(|p| vis.iter().position(|&v| v == p));
                let next = match cur {
                    Some(c) if up => Some(c.saturating_sub(1)),
                    Some(c) => Some(c + 1),
                    None => Some(0),
                };
                match next {
                    Some(k) if k < vis.len() => {
                        let r = vis[k];
                        self.sel = vec![r];
                        self.anchor = Some(r);
                        self.pending_scroll_to = Some(r);
                    }
                    Some(_) if down => {
                        // move onto the blank row to add a task
                        self.sel.clear();
                        self.start_edit(self.proj.tasks.len(), Col::Name);
                    }
                    _ => {}
                }
            }
            if f2 || enter {
                if let Some(p) = self.primary() {
                    self.start_edit(p, Col::Name);
                }
            }
        }
        self.actions.extend(acts);
    }

    /// The rows the arrow keys move through, in the order they're shown (the Grid sorts and
    /// groups them).
    pub(crate) fn nav_rows(&self) -> Vec<usize> {
        if self.view == View::Grid {
            self.grid_task_rows()
        } else {
            self.visible_rows()
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let t = format!("{}{} - PlanDeck", self.display_name(), if self.dirty { " •" } else { "" });
        if t != self.last_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(t.clone()));
            #[cfg(target_arch = "wasm32")]
            crate::storage::set_title(&t);
            self.last_title = t;
        }
    }

    fn handle_screenshot(&mut self, ctx: &Context) {
        let Some(s) = &mut self.shot else { return };
        s.frames += 1;
        ctx.request_repaint();
        if s.frames >= 120 && !s.requested {
            s.requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        }
        let img = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| if let Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None })
        });
        if let Some(img) = img {
            let [w, h] = img.size;
            let mut buf = Vec::with_capacity(w * h * 4);
            for c in &img.pixels {
                buf.extend_from_slice(&c.to_srgba_unmultiplied());
            }
            if let Some(parent) = s.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                Some(im) => {
                    if let Err(e) = im.save(&s.path) {
                        eprintln!("screenshot save failed: {e}");
                    } else {
                        println!("saved screenshot to {}", s.path.display());
                    }
                }
                None => eprintln!("screenshot buffer mismatch"),
            }
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            std::process::exit(0);
        }
        if s.frames > 3000 {
            eprintln!("screenshot timed out");
            std::process::exit(2);
        }
    }

    /// Save the project in the background shortly after each change (or every few minutes,
    /// like Microsoft Project's "Auto save every N minutes" option). Untitled projects are left
    /// alone (there is nowhere to save them without asking), and nothing is saved in the middle
    /// of an edit, a drag or an open dialog.
    fn autosave(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if !self.dirty {
            self.dirty_since = None;
            return;
        }
        let since = *self.dirty_since.get_or_insert(now);
        let secs = self.prefs.autosave_every() as f64;
        if !self.prefs.autosaves() || self.path.is_none() || self.shot.is_some() {
            return;
        }
        let due = since + secs;
        if now < due {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            return;
        }
        let busy = self.dialog.is_some() || self.edit.is_some() || self.drag.is_some() || self.board_drag.is_some() || self.col_drag.is_some() || ctx.input(|i| i.pointer.any_down());
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(secs.min(5.0)));
            return;
        }
        let Some(path) = self.path.clone() else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let before = self.status.clone();
        if self.save_to(path) {
            // Saving after every change would flash a message all the time; the badge in the
            // top bar already shows "Saved".
            self.status = if secs < 60.0 { before } else { format!("Auto-saved {name}") };
            self.dirty_since = None;
        } else {
            // Don't interrupt with an error dialog; say so and try again a little later.
            let why = match self.dialog.take() {
                Some(Dialog::Message { text, .. }) => text,
                other => {
                    self.dialog = other;
                    String::new()
                }
            };
            self.status = if why.is_empty() { format!("Couldn't auto-save {name}") } else { format!("Couldn't auto-save {name}: {why}") };
            self.dirty_since = Some(now + (30.0 - secs).max(0.0));
        }
    }

    fn handle_drops(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>());
            if let Some(p) = dropped.into_iter().next() {
                self.actions.push(Action::OpenPath(p));
            }
            // Opened from Finder or the Dock (see macos_open.rs)
            #[cfg(target_os = "macos")]
            if let Some(p) = crate::macos_open::take().into_iter().next() {
                self.actions.push(Action::OpenPath(p));
            }
        }
        // In the browser a dropped file (like one picked in "Open") has to be read first; it
        // opens on a later frame.
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(f) = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.web_file().cloned())) {
                crate::storage::read_picked(f, "open");
            }
            if let Some(link) = crate::storage::take_shared_link() {
                self.actions.push(Action::OpenSharedLink(link));
            }
            for (purpose, p) in crate::storage::take_picked() {
                match purpose {
                    "compare" => self.compare_with(p),
                    "merge" => self.open_merge(Some(p)),
                    _ => self.actions.push(Action::OpenPath(p)),
                }
            }
            crate::storage::set_unsaved(self.dirty);
        }
    }
}

// ---------------------------------------------------------------------------
// eframe glue
// ---------------------------------------------------------------------------

impl eframe::App for PlanApp {
    /// In the browser, a finger drag on a view scrolls it (see touch.rs).
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if ON_WEB {
            let area = self.touch_area;
            if self.touch.process(raw, |p| crate::touch::over_view(ctx, area, p)) {
                ctx.request_repaint();
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // (the browser build stops at a panic: it's built with panic = "abort")
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.frame(ui))) {
            self.after_bug(&ctx, e);
        }
    }
}

impl PlanApp {
    /// A bug stopped the frame (a panic, already printed by the panic hook). Rather than
    /// closing and losing what wasn't saved, the plan is kept as a copy of unsaved work (offered
    /// the next time PlanDeck starts), whatever was going on is let go, and PlanDeck says so and
    /// goes on. A second bug within a minute (say, one in drawing that comes back every frame)
    /// closes PlanDeck as before, with the copy kept.
    pub fn after_bug(&mut self, ctx: &Context, e: Box<dyn std::any::Any + Send>) {
        let now = ctx.input(|i| i.time);
        let kept = (self.dirty || self.path.is_none()) && self.write_copy();
        if self.bug_at.is_some_and(|t| now - t < 60.0) {
            std::panic::resume_unwind(e);
        }
        self.bug_at = Some(now);
        let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("unknown");
        self.edit = None;
        self.drag = None;
        self.board_drag = None;
        self.col_drag = None;
        self.palette = None;
        self.sel.retain(|&i| i < self.proj.tasks.len());
        let kept = if kept {
            " A copy of the plan with your unsaved changes has been kept: if PlanDeck closes before you save, it offers the copy when it starts again."
        } else {
            ""
        };
        self.dialog = Some(Dialog::Message {
            title: "Something went wrong".into(),
            text: format!("PlanDeck hit a bug and stopped what it was doing. Your plan is still open.{kept}\n\nDetails: {why}"),
        });
        ctx.request_repaint();
    }

    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.resolve_theme(&ctx);
        self.handle_screenshot(&ctx);
        self.handle_drops(&ctx);
        self.assistant_poll();
        if self.palette.is_none() {
            self.keyboard(&ctx);
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.dirty {
            if self.quit_or_ask() {
                self.allow_close = true;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        self.anchors.clear();
        if self.shot.is_none() && (ctx.zoom_factor() - self.prefs.ui_scale).abs() > 0.001 {
            ctx.set_zoom_factor(self.prefs.ui_scale.clamp(0.8, 1.6));
        }
        let welcome = self.show_welcome();
        // a phone: the sidebar becomes a drawer and the margins get smaller
        let screen = ctx.content_rect();
        self.compact = screen.width() < COMPACT_W || screen.height() < COMPACT_H;
        if !self.compact {
            self.drawer_open = false;
        }
        let pad = if self.compact { 8.0 } else { PAD };

        let t = th();
        if !self.compact {
            Panel::left("sidebar")
                .frame(Frame::NONE.fill(t.sidebar))
                .exact_size(self.sidebar_width())
                .resizable(false)
                .show_separator_line(false)
                .show(ui, |ui| self.sidebar(ui));
        }
        CentralPanel::default().frame(Frame::NONE.fill(t.bg)).show(ui, |ui| {
            let full = ui.max_rect();
            let top = Rect::from_min_size(full.min, vec2(full.width(), if self.compact { TOPBAR_H_COMPACT } else { TOPBAR_H }));
            self.topbar(ui, top);
            let tb = Rect::from_min_size(pos2(full.left(), top.bottom()), vec2(full.width(), TOOLBAR_H));
            self.toolbar(ui, tb);
            let mut y = tb.bottom() + 2.0;
            if !welcome && !self.compact && matches!(self.view, View::Grid | View::Board) && !self.prefs.hide_summary && full.height() > 560.0 {
                let sr = Rect::from_min_max(pos2(full.left() + PAD, y), pos2(full.right() - PAD, y + SUMMARY_H));
                self.summary_cards(ui, sr);
                y = sr.bottom() + 14.0;
            }
            let card = Rect::from_min_max(pos2(full.left() + pad, y), pos2(full.right() - pad, full.bottom() - pad));
            let p = ui.painter().clone();
            crate::modern::shadow(&p, card, CARD_R, 10, 1);
            p.rect_filled(card, CARD_R, t.surface);
            let mut inner = card.shrink(1.0);
            if self.show_timeline && matches!(self.view, View::Gantt | View::Tracking | View::TaskSheet) {
                let tr = Rect::from_min_size(inner.min, vec2(inner.width(), 66.0));
                let mut cui = ui.new_child(UiBuilder::new().max_rect(tr));
                cui.set_clip_rect(tr);
                self.timeline(&mut cui);
                p.line_segment([pos2(tr.left(), tr.bottom()), pos2(tr.right(), tr.bottom())], Stroke::new(1.0, t.line));
                inner.min.y = tr.bottom() + 1.0;
            }
            self.touch_area = inner;
            let mut cui = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("view"));
            cui.set_clip_rect(inner);
            // a bug in the middle of drawing, for the tests
            #[cfg(test)]
            if std::mem::take(&mut self.bug_next_frame) {
                panic!("on purpose");
            }
            match self.view {
                _ if welcome => self.welcome_view(&mut cui),
                View::Grid => self.grid_view(&mut cui),
                View::Board => self.board_view(&mut cui),
                View::Gantt | View::Tracking | View::TaskSheet => self.task_view(&mut cui),
                View::Resources => self.resource_sheet(&mut cui),
                View::Workload => self.workload_view(&mut cui),
                View::Network => self.network(&mut cui),
                View::Calendar => self.calendar_view(&mut cui),
                View::Assistant => self.assistant_view(&mut cui),
            }
            // round the card's corners over whatever the view painted, then outline it
            let fg = ui.painter().clone().with_layer_id(LayerId::new(Order::Middle, Id::new("card_mask"))).with_clip_rect(full);
            crate::modern::mask_corners(&fg, card, CARD_R, t.bg);
            fg.rect_stroke(card, CARD_R, Stroke::new(1.0, t.line), StrokeKind::Inside);
        });
        if self.compact && self.drawer_open {
            self.drawer(&ctx);
        }
        self.show_menu(&ctx);
        self.show_palette(&ctx);
        self.updater.set_config(!self.prefs.manual_updates, &self.prefs.skip_version);
        if let Some(n) = self.updater.take_notice() {
            self.status = n;
        }
        self.update_card(&ctx);
        self.toast(&ctx);

        self.show_dialogs(&ctx);
        self.draw_tips(&ctx);
        self.draw_confetti(&ctx);

        let acts = std::mem::take(&mut self.actions);
        for a in acts {
            if a == Action::AssignResources {
                if self.primary().is_some() {
                    self.apply(Action::TaskInfo, &ctx);
                    if let Some(Dialog::TaskInfo(st)) = &mut self.dialog {
                        st.tab = 2;
                    }
                } else {
                    self.status = "Select a task first, then pick its resources.".into();
                }
                continue;
            }
            self.apply(a, &ctx);
        }
        if self.allow_close && self.shot.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.autosave(&ctx);
        self.recovery_tick(&ctx);
        self.refresh_today(&ctx);
        self.update_title(&ctx);
    }
}
