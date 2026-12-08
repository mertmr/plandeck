//! The Assistant page: a chat about the open plan, answered by the person's own Claude Code
//! (see `ai.rs`). Claude proposes changes; nothing in the plan changes until the person
//! applies them, and applying is one Undo step.

use crate::ai::{self, Answer, Change, Event, Setup, Snapshot, Turn};
use crate::app::*;
use crate::icons::{draw as icon, Icon};
use crate::modern::{button_width_sized, draw_button, md, rg, sb, Btn, BTN_FONT};
use crate::recovery::{self, Goal, Verdict};
use egui::*;
use std::sync::mpsc::Receiver;
use std::time::Instant;

pub enum PState {
    Open,
    Applied { count: usize, problems: Vec<String> },
    Failed(Vec<String>),
    Dismissed,
}

pub struct Proposal {
    pub changes: Vec<Change>,
    pub lines: Vec<String>,
    pub keep: Vec<bool>,
    pub snap: Snapshot,
    pub state: PState,
    /// The date being brought in, when the question came from Get back on track.
    pub goal: Option<Goal>,
    /// PlanDeck's check of the changes picked (`keep` as it was then), worked out again when
    /// the picks change.
    pub verdict: Option<(Vec<bool>, Option<Verdict>)>,
}

impl Proposal {
    fn new(changes: Vec<Change>, snap: Snapshot, goal: Option<Goal>) -> Proposal {
        Proposal { lines: ai::describe_changes(&changes, &snap), keep: changes.iter().map(|c| !ai::is_delete(c)).collect(), changes, snap, state: PState::Open, goal, verdict: None }
    }
}

#[derive(Default)]
pub struct Msg {
    pub user: bool,
    pub text: String,
    /// A message from PlanDeck itself (an error, "Stopped"), not from Claude.
    pub note: bool,
    pub proposal: Option<Proposal>,
    /// Claude's thinking before this reply (a summary), shown folded.
    pub thinking: String,
    /// How long it thought, in seconds.
    pub thought_secs: u64,
}

impl Msg {
    fn user(text: &str) -> Msg {
        Msg { user: true, text: text.to_string(), ..Default::default() }
    }
    fn note(text: &str) -> Msg {
        Msg { text: text.to_string(), note: true, ..Default::default() }
    }
}

pub struct Assistant {
    pub setup: Setup,
    setup_rx: Option<Receiver<Setup>>,
    pub msgs: Vec<Msg>,
    pub input: String,
    /// Claude Code's id for this conversation, for follow-up questions.
    session: Option<String>,
    turn: Option<Turn>,
    /// The plan as described with the question being answered.
    asked: Option<Snapshot>,
    /// The reply so far, while it is being written.
    partial: String,
    /// What Claude is doing, and its thinking so far, while it answers.
    stage: ai::Stage,
    thinking: String,
    started: Option<Instant>,
    /// When thinking began and when writing the answer began, for "Thought for 12s".
    think_from: Option<Instant>,
    think_to: Option<Instant>,
    pub focus_input: bool,
    /// The date being brought in, when this conversation came from Get back on track.
    goal: Option<Goal>,
    /// A question from Get back on track waiting for Claude Code to be ready: what to show,
    /// and the planner's findings to send with it.
    pending: Option<(String, String)>,
}

impl Default for Assistant {
    fn default() -> Assistant {
        Assistant {
            setup: Setup::Unchecked,
            setup_rx: None,
            msgs: vec![],
            input: String::new(),
            session: None,
            turn: None,
            asked: None,
            partial: String::new(),
            stage: ai::Stage::Starting,
            thinking: String::new(),
            started: None,
            think_from: None,
            think_to: None,
            focus_input: false,
            goal: None,
            pending: None,
        }
    }
}

impl Assistant {
    pub fn busy(&self) -> bool {
        self.turn.is_some()
    }

    /// Forget the answer in progress (its stage, thinking and partial reply).
    fn reset_turn(&mut self) {
        self.partial.clear();
        self.stage = ai::Stage::Starting;
        self.thinking.clear();
        self.started = None;
        self.think_from = None;
        self.think_to = None;
    }

    /// Seconds spent thinking: from the first thought to the start of the answer (or now).
    fn thought_secs(&self) -> u64 {
        self.think_from.map_or(0, |t0| self.think_to.unwrap_or_else(Instant::now).saturating_duration_since(t0).as_secs().max(1))
    }
}

/// The question to show for what Get back on track found, and the findings to send with it.
pub fn rescue_question(r: &recovery::Rescue, p: &crate::model::Project) -> (String, String) {
    let by = r.goal.by.format("%a %-d %b").to_string();
    let mut q = format!("Help me get {} done by {by}. It's {} late.", r.goal_name, recovery::days_words(r.late_days));
    if r.fixes.is_empty() {
        q.push_str(" PlanDeck found no change that brings it in. What would you do?");
    } else {
        q.push_str(" Which of PlanDeck's options would you pick, and could any of the changes it held back be sorted out?");
    }
    (q, format!("<get_back_on_track>\n{}</get_back_on_track>\n\n", ai::tag_safe(&recovery::brief(r, p))))
}

/// Where Claude Code runs for the assistant (it keeps the conversations there).
fn work_dir() -> std::path::PathBuf {
    prefs_path().and_then(|p| p.parent().map(|d| d.join("Assistant"))).unwrap_or_else(|| std::env::temp_dir().join("PlanDeck Assistant"))
}

const INPUT_ID: &str = "assistant_input";

/// A button laid out in the current egui row.
fn button(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool) -> Response {
    let w = button_width_sized(ui.painter(), ic, label, 32.0, BTN_FONT);
    let (r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    draw_button(ui, r, Id::new(id), kind, ic, label, enabled, false)
}

fn text(ui: &mut Ui, s: &str, font: FontId, color: Color32) {
    ui.add(Label::new(RichText::new(s).font(font).color(color)).wrap());
}

impl PlanApp {
    /// Look for Claude Code again (after installing or signing in).
    pub fn assistant_check(&mut self, ctx: &Context) {
        if self.assistant.setup_rx.is_none() {
            self.assistant.setup = Setup::Checking;
            self.assistant.setup_rx = Some(ai::check(ctx.clone(), work_dir()));
        }
    }

    /// Take in what the background work has sent. Runs every frame, on any view.
    pub fn assistant_poll(&mut self) {
        let a = &mut self.assistant;
        if let Some(s) = a.setup_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            a.setup = s;
            a.setup_rx = None;
        }
        let Some(turn) = &a.turn else { return };
        let mut answered = false;
        for ev in turn.poll() {
            match ev {
                Event::Session(id) => a.session = Some(id),
                Event::Stage(st) => {
                    if st == ai::Stage::Thinking && a.think_from.is_none() {
                        a.think_from = Some(Instant::now());
                    }
                    if matches!(st, ai::Stage::Writing | ai::Stage::Changes(_)) && a.think_from.is_some() {
                        a.think_to.get_or_insert_with(Instant::now);
                    }
                    a.stage = st;
                }
                Event::Thinking(t) => a.thinking.push_str(&t),
                Event::Partial(t) => a.partial = t,
                Event::Done(Answer { reply, changes }) => {
                    let snap = a.asked.take().unwrap_or_default();
                    let goal = a.goal.clone();
                    let proposal = (!changes.is_empty()).then(|| Proposal::new(changes, snap, goal));
                    let reply = if reply.trim().is_empty() && proposal.is_some() { "Here's what I'd change:".to_string() } else { reply.trim().to_string() };
                    let thought_secs = a.thought_secs();
                    let thinking = std::mem::take(&mut a.thinking).trim().to_string();
                    a.msgs.push(Msg { text: reply, proposal, thinking, thought_secs, ..Default::default() });
                    answered = true;
                }
                Event::SignedOut(why) => {
                    match &a.setup {
                        // A Claude account sign-in that ran out: signing in again fixes it.
                        Setup::Ready { claude, own_login: true, .. } => {
                            a.msgs.push(Msg::note(&format!("Claude Code isn't signed in, or its sign-in has run out. Open a terminal, run `{}`, then ask again.", ai::SIGN_IN_COMMAND)));
                            a.setup = Setup::SignedOut(claude.clone());
                        }
                        // A key, token or company gateway: `claude auth login` wouldn't help.
                        Setup::Ready { how, .. } => {
                            let why = why.trim();
                            let why = if why.is_empty() { String::new() } else { format!(" It said: {why}") };
                            a.msgs.push(Msg::note(&format!("Claude Code couldn't sign in with {how}.{why}\n\nCheck the key or gateway settings Claude Code uses (whoever set up Claude Code on this computer can help), then ask again.")));
                        }
                        _ => a.msgs.push(Msg::note("Claude Code isn't signed in.")),
                    }
                    answered = true;
                }
                Event::Failed(m) => {
                    let m = if m.contains("No conversation found") {
                        a.session = None;
                        "This conversation couldn't be continued. Ask again to start a new one.".to_string()
                    } else {
                        m
                    };
                    a.msgs.push(Msg::note(&m));
                    answered = true;
                }
            }
        }
        if answered {
            a.turn = None;
            a.reset_turn();
            if self.view != View::Assistant {
                self.status = "The assistant has answered".into();
            }
        }
    }

    pub fn assistant_send(&mut self, ctx: &Context, question: &str) {
        self.assistant_send_with(ctx, question, "");
    }

    /// Ask Claude about what Get back on track found for `goal`: opens the Assistant and asks
    /// as soon as Claude Code is ready.
    pub fn assistant_ask_rescue(&mut self, r: &recovery::Rescue) {
        if self.assistant.busy() {
            self.assistant_stop();
        }
        self.assistant.goal = Some(r.goal.clone());
        self.assistant.pending = Some(rescue_question(r, &self.proj));
        self.actions.push(Action::SetView(View::Assistant));
    }

    /// Ask `question`, with `extra` (already tagged) sent between the plan and the question.
    fn assistant_send_with(&mut self, ctx: &Context, question: &str, extra: &str) {
        let question = question.trim();
        let Setup::Ready { claude, .. } = &self.assistant.setup else { return };
        if question.is_empty() || self.assistant.busy() {
            return;
        }
        let (plan, snap) = ai::describe_plan(&self.proj, &self.sel, self.today);
        let prompt = format!("<plan>\n{plan}</plan>\n\n{extra}{question}");
        let opts = ai::effective_options(&self.assistant_models(), &self.prefs.ai_model, &self.prefs.ai_effort);
        let turn = ai::ask(ctx.clone(), claude, &work_dir(), self.assistant.session.clone(), opts, prompt);
        let a = &mut self.assistant;
        a.msgs.push(Msg::user(question));
        a.asked = Some(snap);
        a.reset_turn();
        a.started = Some(Instant::now());
        a.turn = Some(turn);
    }

    /// The models the installed Claude Code offers, or a built-in list if it couldn't say.
    fn assistant_models(&self) -> Vec<ai::Model> {
        match &self.assistant.setup {
            // A company setup may not have every model; keep to the current ones there.
            Setup::Ready { models, custom, .. } if !models.is_empty() => models.iter().filter(|m| !*custom || !m.overflow).cloned().collect(),
            _ => ai::fallback_models(),
        }
    }

    pub fn assistant_stop(&mut self) {
        let a = &mut self.assistant;
        if let Some(t) = a.turn.take() {
            t.stop();
            let so_far = std::mem::take(&mut a.partial);
            let thought_secs = a.thought_secs();
            let thinking = std::mem::take(&mut a.thinking).trim().to_string();
            if !so_far.trim().is_empty() || !thinking.is_empty() {
                a.msgs.push(Msg { text: so_far.trim().to_string(), thinking, thought_secs, ..Default::default() });
            }
            a.reset_turn();
            a.msgs.push(Msg::note("Stopped."));
        }
    }

    /// A different plan was opened: an answer being written and suggestions not yet applied
    /// were made for the old one, whose task IDs would match other tasks in this one.
    pub fn assistant_plan_replaced(&mut self) {
        if let Some(t) = self.assistant.turn.take() {
            t.stop();
        }
        let a = &mut self.assistant;
        let was_busy = a.asked.is_some();
        a.reset_turn();
        a.asked = None;
        a.session = None;
        a.goal = None;
        a.pending = None;
        let mut retired = false;
        for p in a.msgs.iter_mut().filter_map(|m| m.proposal.as_mut()) {
            if matches!(p.state, PState::Open) {
                p.state = PState::Failed(vec!["This was suggested for a plan that is no longer open.".into()]);
                retired = true;
            }
        }
        if (was_busy || retired) && !a.msgs.is_empty() {
            a.msgs.push(Msg::note("A different plan was opened. Ask again to work on this one."));
        }
    }

    pub fn assistant_new_chat(&mut self) {
        if let Some(t) = self.assistant.turn.take() {
            t.stop();
        }
        let a = &mut self.assistant;
        a.msgs.clear();
        a.session = None;
        a.reset_turn();
        a.asked = None;
        a.goal = None;
        a.pending = None;
        a.focus_input = true;
    }

    fn assistant_apply(&mut self, k: usize) {
        let Some(p) = self.assistant.msgs.get(k).and_then(|m| m.proposal.as_ref()) else { return };
        let mut proj = self.proj.clone();
        let r = ai::apply(&mut proj, &p.changes, &p.keep, &p.snap);
        let state = if r.count == 0 {
            PState::Failed(r.problems)
        } else {
            self.checkpoint();
            self.proj = proj;
            self.welcome_hidden = true;
            self.changed();
            let s = if r.count == 1 { "" } else { "s" };
            self.notify_undoable(format!("Applied {} change{s} from the assistant", r.count));
            PState::Applied { count: r.count, problems: r.problems }
        };
        if let Some(p) = self.assistant.msgs.get_mut(k).and_then(|m| m.proposal.as_mut()) {
            p.state = state;
        }
    }

    pub fn assistant_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.assistant.setup == Setup::Unchecked {
            self.assistant_check(&ctx);
        }
        if matches!(self.assistant.setup, Setup::Ready { .. }) && !self.assistant.busy() {
            if let Some((q, extra)) = self.assistant.pending.take() {
                self.assistant_send_with(&ctx, &q, &extra);
            }
        }
        self.assistant_check_proposals();
        // Screenshot mode can show a made-up conversation (for checking the page's look).
        if self.shot.is_some() && self.assistant.msgs.is_empty() && std::env::var_os("PLANDECK_ASSISTANT_DEMO").is_some() {
            self.assistant_demo();
        }
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, th().surface);
        match self.assistant.setup.clone() {
            Setup::Ready { .. } => self.assistant_chat(ui, rect),
            other => self.assistant_setup(ui, rect, other),
        }
    }

    /// Check open proposals whose picks changed: apply them to a copy of the plan and see when
    /// the goal (or the project) is done and whether they break anything.
    fn assistant_check_proposals(&mut self) {
        let today = self.today;
        for p in self.assistant.msgs.iter_mut().filter_map(|m| m.proposal.as_mut()) {
            if !matches!(p.state, PState::Open) || p.verdict.as_ref().is_some_and(|v| v.0 == p.keep) {
                continue;
            }
            let mut q = self.proj.clone();
            let r = ai::apply(&mut q, &p.changes, &p.keep, &p.snap);
            q.schedule();
            let verdict = (r.count > 0).then(|| {
                let (goal, dated) = match &p.goal {
                    Some(g) => (g.clone(), true),
                    None => (Goal::project_by(&self.proj, self.proj.finish_date().date()), false),
                };
                recovery::judge(&self.proj, &q, &goal.as_of(today), dated)
            });
            p.verdict = Some((p.keep.clone(), verdict));
        }
    }

    fn assistant_demo(&mut self) {
        let (_, snap) = ai::describe_plan(&self.proj, &self.sel, self.today);
        let n = snap.uids.len();
        let last = n as i64;
        let unpack = snap.names.iter().position(|x| x.starts_with("Unpack")).map_or(last - 2, |i| i as i64 + 1);
        let changes: Vec<Change> = serde_json::from_str(&format!(
            r#"[{{"action":"add","name":"Farewell lunch","duration":"1d","below":{last},"comes_after":"{last}","people":"Alex Morgan"}},
                {{"action":"update","id":{unpack},"duration":"4d"}}]"#
        ))
        .unwrap_or_default();
        let a = &mut self.assistant;
        a.setup = Setup::Ready { claude: "claude".into(), how: "your Claude account".into(), models: Vec::new(), own_login: true, custom: false };
        a.msgs.push(Msg::user("Add a farewell lunch for the team after the move, and give unpacking an extra day."));
        a.msgs.push(Msg {
            text: "Here's what I'd change:\n- Add a one-day \"Farewell lunch\" after the move is complete, with Alex Morgan organising it.\n- Give unpacking and desk setup four days instead of three.\n\nThat moves the finish by one working day.".into(),
            proposal: Some(Proposal::new(changes, snap, None)),
            thinking: "The move completes at #20, so the lunch goes right after it with #20 as its predecessor. Alex Morgan coordinates the move, a natural organiser.\n\nUnpacking (#17) is three days and sits on the critical path, so one more day pushes the finish by a day.".into(),
            thought_secs: 9,
            ..Default::default()
        });
        // PLANDECK_ASSISTANT_DEMO=busy also shows a second question being answered.
        if std::env::var("PLANDECK_ASSISTANT_DEMO").is_ok_and(|v| v == "busy") {
            a.msgs.push(Msg::user("Who has too much work next week?"));
            a.turn = Some(ai::Turn::idle());
            a.stage = ai::Stage::Thinking;
            a.started = Instant::now().checked_sub(std::time::Duration::from_secs(14));
            a.think_from = Instant::now().checked_sub(std::time::Duration::from_secs(11));
            a.thinking = "Looking at next week's tasks and who is assigned. Sam has the IT cutover and the network check overlapping on Tuesday and Wednesday, about 14 hours a day. Alex is free after the move.".into();
        }
    }

    fn assistant_setup(&mut self, ui: &mut Ui, rect: Rect, setup: Setup) {
        let t = th();
        let w = (rect.width() - 48.0).clamp(200.0, 520.0);
        let col = Rect::from_min_size(pos2(rect.center().x - w / 2.0, rect.top() + (rect.height() * 0.16).min(120.0)), vec2(w, rect.height()));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Min)));
        let (ir, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter().rect_filled(ir, 12.0, t.accent_soft);
        icon(ui.painter(), Icon::Chat, ir.center(), 22.0, t.accent);
        ui.add_space(14.0);
        let (title, body) = match &setup {
            Setup::Missing => (
                "Connect Claude Code",
                "The assistant answers questions about your plan and suggests changes you can apply. It works through Claude Code, Anthropic's AI assistant, installed on this computer and signed in with your own Claude account or API key.\n\nInstall Claude Code, sign in once in a terminal, then come back here.",
            ),
            Setup::SignedOut(_) => ("Sign in to Claude Code", "Claude Code is installed but isn't signed in. Open a terminal, run this command and follow the steps:"),
            _ => ("Looking for Claude Code…", "Checking this computer for Claude Code and its sign-in."),
        };
        text(&mut ui, title, sb(20.0), t.ink);
        ui.add_space(8.0);
        text(&mut ui, body, rg(14.0), t.ink2);
        ui.add_space(16.0);
        match &setup {
            Setup::Missing => {
                ui.horizontal(|ui| {
                    if button(ui, "ai_install", Btn::Primary, None, "How to install", true).clicked() {
                        ui.ctx().open_url(OpenUrl::new_tab(ai::INSTALL_URL));
                    }
                    if button(ui, "ai_recheck", Btn::Outline, None, "Check again", true).clicked() {
                        self.assistant_check(ui.ctx());
                    }
                });
            }
            Setup::SignedOut(_) => {
                Frame::NONE.fill(t.chip).corner_radius(8.0).inner_margin(Margin::symmetric(12, 8)).show(&mut ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(ai::SIGN_IN_COMMAND).font(FontId::monospace(14.0)).color(t.ink));
                    });
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if button(ui, "ai_copy", Btn::Outline, None, "Copy command", true).clicked() {
                        ui.ctx().copy_text(ai::SIGN_IN_COMMAND.to_string());
                        self.status = "Copied – paste it in a terminal".into();
                    }
                    if button(ui, "ai_recheck", Btn::Primary, None, "Check again", true).clicked() {
                        self.assistant_check(ui.ctx());
                    }
                });
            }
            _ => {
                ui.add(Spinner::new().size(18.0).color(t.accent));
            }
        }
        ui.add_space(24.0);
        text(&mut ui, "PlanDeck never sees your sign-in. Your questions, with a description of the open plan, go to Claude through Claude Code and count toward its usage.", rg(12.5), t.ink3);
    }

    fn assistant_chat(&mut self, ui: &mut Ui, rect: Rect) {
        let t = th();
        let ctx = ui.ctx().clone();
        let col_w = (rect.width() - 48.0).clamp(240.0, 760.0);
        let x0 = rect.center().x - col_w / 2.0;
        let busy = self.assistant.busy();

        // ---- the question box, at the bottom ----
        let foot = Rect::from_min_max(pos2(x0, rect.top() + 8.0), pos2(x0 + col_w, rect.bottom() - 12.0));
        let mut fui = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::bottom_up(Align::Min)));
        let how = match &self.assistant.setup {
            Setup::Ready { how, .. } => how.clone(),
            _ => String::new(),
        };
        text(&mut fui, &format!("Answers come from Claude Code, signed in with {how}. Nothing in the plan changes until you press Apply."), rg(12.0), t.ink3);
        fui.add_space(6.0);
        let id = Id::new(INPUT_ID);
        let focused = ctx.memory(|m| m.has_focus(id));
        let enter = focused && !busy && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let mut send = false;
        let mut stop = false;
        let frame = Frame::NONE
            .fill(t.surface)
            .stroke(Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { t.accent } else { t.line_strong }))
            .corner_radius(14.0)
            .inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 8 });
        let models = self.assistant_models();
        let opts = ai::effective_options(&models, &self.prefs.ai_model, &self.prefs.ai_effort);
        let model_choices = model_choices(&models);
        let effort_choices = effort_choices(&models, &opts.model);
        let mut picked_model: Option<String> = None;
        let mut picked_effort: Option<String> = None;
        let box_resp = frame.show(&mut fui, |ui| {
            ui.set_width(col_w - 22.0);
            // The footer lays out bottom-up, so the row of controls comes first and the
            // text box above it second.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                picked_model = choice_chip(ui, "ai_model", &model_choices, &opts.model);
                if !effort_choices.is_empty() {
                    picked_effort = choice_chip(ui, "ai_effort", &effort_choices, &opts.effort);
                }
                ui.add_space((ui.available_width() - 34.0).max(0.0));
                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                if busy {
                    stop = draw_button(ui, r, Id::new("ai_stop"), Btn::Outline, Some(Icon::Stop), "", true, false).on_hover_text("Stop").clicked();
                } else {
                    let ok = !self.assistant.input.trim().is_empty();
                    send = draw_button(ui, r, Id::new("ai_send"), Btn::Primary, Some(Icon::ArrowUp), "", ok, false).on_hover_text("Send  (Enter; Shift+Enter for a new line)").clicked();
                }
            });
            ui.add_space(2.0);
            // Size the text area to its text (two to about six lines); a scroll area in a
            // bottom-up layout would otherwise take the whole height.
            let tw = ui.available_width();
            let line = ui.painter().layout_no_wrap("Ag".into(), rg(14.5), t.ink).size().y;
            let text_h = ui.painter().layout(self.assistant.input.clone(), rg(14.5), t.ink, tw - 8.0).size().y;
            let h = text_h.max(line * 2.0).min(120.0) + 6.0;
            ui.allocate_ui_with_layout(vec2(tw, h), Layout::top_down(Align::Min), |ui| {
                ui.set_height(h);
                ScrollArea::vertical().id_salt("assistant_input_scroll").max_height(h).stick_to_bottom(true).show(ui, |ui| {
                    let hint = if self.proj.tasks.is_empty() { "Describe a project and ask for a plan…" } else { "Ask about this plan, or ask for changes…" };
                    ui.add(TextEdit::multiline(&mut self.assistant.input).id(id).frame(Frame::NONE).desired_rows(2).desired_width(tw).font(rg(14.5)).hint_text(RichText::new(hint).color(t.ink3)));
                });
            });
        });
        if picked_model.is_some() || picked_effort.is_some() {
            if let Some(m) = picked_model {
                self.prefs.ai_model = m;
            }
            if let Some(e) = picked_effort {
                self.prefs.ai_effort = e;
            }
            self.save_prefs();
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if self.assistant.focus_input {
            self.assistant.focus_input = false;
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if stop {
            self.assistant_stop();
        }
        if send || enter {
            let q = std::mem::take(&mut self.assistant.input);
            self.assistant_send(&ctx, &q);
            ctx.memory_mut(|m| m.request_focus(id));
        }

        // ---- the conversation ----
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), box_resp.response.rect.top() - 10.0));
        let mut bui = ui.new_child(UiBuilder::new().max_rect(body));
        bui.set_clip_rect(body.intersect(rect));
        let mut apply: Option<usize> = None;
        let mut ask: Option<String> = None;
        ScrollArea::vertical().id_salt("assistant_chat").stick_to_bottom(true).auto_shrink([false, false]).show(&mut bui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space((x0 - rect.left()).max(0.0));
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.add_space(20.0);
                    if self.assistant.msgs.is_empty() && !busy {
                        ask = self.assistant_intro(ui);
                    }
                    let bubble_w = col_w * 0.82;
                    for (k, m) in self.assistant.msgs.iter_mut().enumerate() {
                        if m.user {
                            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                                Frame::NONE.fill(t.accent_soft).corner_radius(14.0).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                                    ui.set_max_width(bubble_w);
                                    text(ui, &m.text, rg(14.5), t.ink);
                                });
                            });
                        } else if m.note {
                            text(ui, &m.text, rg(13.5), t.danger);
                        } else {
                            if !m.thinking.is_empty() || m.thought_secs > 0 {
                                thought_block(ui, Id::new(("assistant_thought", k)), &format!("Thought for {}", secs_text(m.thought_secs)), &m.thinking, false);
                                ui.add_space(8.0);
                            }
                            if !m.text.is_empty() {
                                text(ui, &m.text, rg(14.5), t.ink);
                            }
                            if let Some(p) = &mut m.proposal {
                                ui.add_space(10.0);
                                if proposal_card(ui, k, p, col_w) {
                                    apply = Some(k);
                                }
                            }
                        }
                        ui.add_space(18.0);
                    }
                    if busy {
                        let a = &self.assistant;
                        let writing = matches!(a.stage, ai::Stage::Writing | ai::Stage::Changes(_));
                        if !a.thinking.trim().is_empty() {
                            let head = if writing { format!("Thought for {}", secs_text(a.thought_secs())) } else { "Thoughts so far".to_string() };
                            thought_block(ui, Id::new(("assistant_live_thought", a.msgs.len())), &head, a.thinking.trim(), !writing);
                            ui.add_space(8.0);
                        }
                        if !a.partial.trim().is_empty() {
                            text(ui, &a.partial, rg(14.5), t.ink);
                            ui.add_space(8.0);
                        }
                        let secs = a.started.map_or(0, |t0| t0.elapsed().as_secs());
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().size(14.0).color(t.accent));
                            text(ui, &format!("{}…  {}", a.stage.label(), secs_text(secs)), rg(13.5), t.ink3);
                        });
                        ui.add_space(18.0);
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    }
                });
            });
        });
        if let Some(k) = apply {
            self.assistant_apply(k);
        }
        if let Some(q) = ask {
            self.assistant_send(&ctx, &q);
        }
    }

    /// What the empty conversation shows; returns a suggestion that was clicked.
    fn assistant_intro(&mut self, ui: &mut Ui) -> Option<String> {
        let t = th();
        let mut picked = None;
        text(ui, "Ask about this plan", sb(20.0), t.ink);
        ui.add_space(6.0);
        let empty = self.proj.tasks.is_empty();
        let say = if empty {
            "Describe what you want to do and the assistant drafts the tasks. You see every change before it goes into the plan."
        } else {
            "Ask what's late or at risk, get a summary, or ask for changes. You see every change before it goes into the plan."
        };
        text(ui, say, rg(14.0), t.ink2);
        ui.add_space(16.0);
        let mut ideas: Vec<&str> = if empty {
            vec!["Plan a birthday party for next Saturday", "Draft the steps to launch a small website", "Plan moving house in six weeks"]
        } else {
            vec!["What's at risk of running late?", "Summarize this plan in a few lines", "Who has too much work, and what could change?"]
        };
        if !empty && !self.sel.is_empty() {
            ideas.push("Break the selected task into smaller steps");
        }
        for (k, idea) in ideas.iter().enumerate() {
            if button(ui, ("ai_idea", k), Btn::Outline, Some(Icon::Sparkle), idea, true).clicked() {
                picked = Some(idea.to_string());
            }
            ui.add_space(4.0);
        }
        ui.add_space(12.0);
        picked
    }
}

/// The list of proposed changes with Apply; returns true when Apply was pressed.
fn proposal_card(ui: &mut Ui, k: usize, p: &mut Proposal, col_w: f32) -> bool {
    let t = th();
    let mut apply = false;
    Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(12.0).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(col_w - 30.0);
        let n = p.changes.len();
        let header = |ui: &mut Ui, s: &str, c: Color32| text(ui, s, sb(12.0), c);
        match &p.state {
            PState::Open => {
                header(ui, &format!("PROPOSED CHANGES · {n}"), t.ink3);
                ui.add_space(6.0);
                for (i, line) in p.lines.iter().enumerate() {
                    ui.checkbox(&mut p.keep[i], RichText::new(line).font(rg(13.5)).color(t.ink));
                }
                if let Some((_, Some(v))) = &p.verdict {
                    ui.add_space(8.0);
                    text(ui, &format!("Checked by PlanDeck: {}", v.headline()), rg(13.0), t.ink2);
                    if let Some(w) = v.warning() {
                        text(ui, &w, rg(13.0), t.warn);
                    }
                }
                ui.add_space(10.0);
                let chosen = p.keep.iter().filter(|&&b| b).count();
                ui.horizontal(|ui| {
                    let label = if chosen == n { format!("Apply {}", if n == 1 { "change".to_string() } else { format!("all {n}") }) } else { format!("Apply {chosen}") };
                    if button(ui, ("ai_apply", k), Btn::Primary, Some(Icon::Check), &label, chosen > 0).clicked() {
                        apply = true;
                    }
                    if button(ui, ("ai_dismiss", k), Btn::Ghost, None, "Dismiss", true).clicked() {
                        p.state = PState::Dismissed;
                    }
                });
            }
            PState::Applied { count, problems } => {
                let s = if *count == 1 { "" } else { "s" };
                header(ui, &crate::modern::keys(&format!("APPLIED {count} CHANGE{} · ⌘Z TO UNDO", s.to_uppercase())), t.success);
                for line in p.lines.iter().zip(&p.keep).filter(|(_, k)| **k).map(|(l, _)| l) {
                    text(ui, line, rg(13.0), t.ink2);
                }
                for pr in problems {
                    text(ui, pr, rg(13.0), t.warn);
                }
            }
            PState::Failed(problems) => {
                header(ui, "NOTHING WAS CHANGED", t.danger);
                for pr in problems {
                    text(ui, pr, rg(13.0), t.ink2);
                }
            }
            PState::Dismissed => header(ui, &format!("{n} PROPOSED CHANGE{} DISMISSED", if n == 1 { "" } else { "S" }), t.ink3),
        }
    });
    apply
}

/// One entry in a model or effort menu.
struct Choice {
    value: String,
    label: String,
    tip: String,
    /// Listed under "Older models".
    older: bool,
}

/// The model menu: Claude Code's own setting first, then what it offers, older ones last.
fn model_choices(models: &[ai::Model]) -> Vec<Choice> {
    let mut out = vec![Choice { value: String::new(), label: "Default model".into(), tip: "Use the model set in Claude Code".into(), older: false }];
    for m in models.iter().filter(|m| m.value != "default") {
        let label = if m.display_name.is_empty() { m.value.clone() } else { m.display_name.clone() };
        out.push(Choice { value: m.value.clone(), label, tip: m.description.clone(), older: m.overflow });
    }
    out
}

/// The effort menu for a model; empty when that model has no effort setting.
fn effort_choices(models: &[ai::Model], model: &str) -> Vec<Choice> {
    let Some(m) = ai::chosen_model(models, model) else { return Vec::new() };
    if !m.supports_effort || m.supported_effort_levels.is_empty() {
        return Vec::new();
    }
    std::iter::once("")
        .chain(m.supported_effort_levels.iter().map(String::as_str))
        .map(|l| {
            let (label, tip) = ai::effort_label(l);
            Choice { value: l.to_string(), label, tip: tip.to_string(), older: false }
        })
        .collect()
}

/// One row of a choice menu: the name, a grey explanation under it, a check on the current one.
/// Returns whether it was clicked, and where it is.
fn choice_row(ui: &mut Ui, c: &Choice, cur: &str) -> (bool, Rect) {
    let t = th();
    let sel = c.value == cur;
    let h = if c.tip.is_empty() { 30.0 } else { 42.0 };
    let (r, row) = ui.allocate_exact_size(vec2(ui.available_width().max(250.0), h), Sense::click());
    if sel || row.hovered() {
        ui.painter().rect_filled(r, 6.0, if sel { t.accent_soft } else { t.hover });
    }
    ui.painter().text(pos2(r.left() + 10.0, r.top() + 7.0), Align2::LEFT_TOP, &c.label, md(13.5), if sel { t.accent_ink } else { t.ink });
    if !c.tip.is_empty() {
        ui.painter().text(pos2(r.left() + 10.0, r.top() + 24.0), Align2::LEFT_TOP, &c.tip, rg(12.0), t.ink3);
    }
    if sel {
        icon(ui.painter(), Icon::Check, pos2(r.right() - 14.0, r.center().y), 13.0, t.accent_ink);
    }
    (row.clicked(), r)
}

/// A quiet button showing the current choice; clicking it opens a menu of the choices, each
/// with a short explanation, older models in a submenu. Returns the newly picked value.
fn choice_chip(ui: &mut Ui, id: &str, choices: &[Choice], cur: &str) -> Option<String> {
    let t = th();
    let label = choices.iter().find(|c| c.value == cur).or(choices.first()).map_or("", |c| c.label.as_str());
    let galley = ui.painter().layout_no_wrap(label.to_string(), md(12.5), Color32::PLACEHOLDER);
    // Drawn 8 points left of its slot so the label lines up with the text box above.
    let (slot, _) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, 28.0), Sense::hover());
    let rect = Rect::from_min_size(slot.min - vec2(8.0, 0.0), vec2(galley.size().x + 30.0, 28.0));
    let resp = ui.interact(rect, Id::new(("choice_chip", id)), Sense::click());
    let resp = resp.on_hover_text(choices.iter().find(|c| c.value == cur).map_or("", |c| c.tip.as_str()));
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp));
    if open || resp.hovered() {
        ui.painter().rect_filled(rect, 7.0, if open { t.accent_soft } else { t.hover });
    }
    let col = if open { t.accent_ink } else if resp.hovered() { t.ink } else { t.ink2 };
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, col);
    icon(ui.painter(), Icon::ChevronDown, pos2(rect.right() - 12.0, rect.center().y + 0.5), 11.0, col);
    let mut picked = None;
    // Older models fold out in place under their own row (a hover submenu covered the list
    // and stayed open). The fold starts closed, or open when an older model is the choice.
    let fold = Id::new(("choice_chip_older", id));
    if resp.clicked() {
        let cur_is_older = choices.iter().any(|c| c.older && c.value == cur);
        ui.ctx().data_mut(|d| d.insert_temp(fold, cur_is_older));
    }
    // A long menu (Claude Code can list many models) scrolls instead of filling the window;
    // on opening, it scrolls to the current choice.
    let reveal = Id::new(("choice_chip_reveal", id));
    if resp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(reveal, true));
    }
    let max_h = (ui.ctx().content_rect().height() * 0.5).clamp(200.0, 420.0);
    Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(260.0);
        let reveal_now = ui.ctx().data_mut(|d| d.remove_temp::<bool>(reveal)).unwrap_or(false);
        ScrollArea::vertical().id_salt(("choice_chip_list", id)).max_height(max_h).show(ui, |ui| {
            let mut row = |ui: &mut Ui, c: &Choice| {
                let (clicked, r) = choice_row(ui, c, cur);
                if reveal_now && c.value == cur {
                    ui.scroll_to_rect(r, Some(Align::Center));
                }
                if clicked {
                    picked = Some(c.value.clone());
                    ui.close();
                }
            };
            for c in choices.iter().filter(|c| !c.older) {
                row(ui, c);
            }
            let older: Vec<&Choice> = choices.iter().filter(|c| c.older).collect();
            if !older.is_empty() {
                ui.separator();
                let open = ui.ctx().data(|d| d.get_temp::<bool>(fold)).unwrap_or(false);
                let (r, fold_row) = ui.allocate_exact_size(vec2(ui.available_width().max(250.0), 30.0), Sense::click());
                if fold_row.hovered() {
                    ui.painter().rect_filled(r, 6.0, t.hover);
                }
                let col = if fold_row.hovered() { t.ink } else { t.ink2 };
                icon(ui.painter(), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(r.left() + 14.0, r.center().y), 12.0, col);
                ui.painter().text(pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, format!("Older models ({})", older.len()), md(13.0), col);
                if fold_row.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(fold, !open));
                }
                if open {
                    for c in older {
                        row(ui, c);
                    }
                }
            }
        });
    });
    picked.filter(|v| v != cur)
}

/// "12s" or "1m 5s".
fn secs_text(s: u64) -> String {
    if s < 60 {
        format!("{s}s")
    } else {
        format!("{}m {}s", s / 60, s % 60)
    }
}

/// Claude's thinking: a header that folds and unfolds the text, set off by a rule on the left.
/// While Claude is still thinking (`live`) it starts unfolded.
fn thought_block(ui: &mut Ui, id: Id, head: &str, body: &str, live: bool) {
    let t = th();
    let open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(live);
    let has_body = !body.trim().is_empty();
    let g = ui.painter().layout_no_wrap(head.to_string(), md(13.0), Color32::PLACEHOLDER);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 24.0), if has_body { Sense::click() } else { Sense::hover() });
    let col = if resp.hovered() && has_body { t.ink } else { t.ink3 };
    if has_body {
        icon(ui.painter(), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(r.left() + 7.0, r.center().y), 12.0, col);
    } else {
        icon(ui.painter(), Icon::Sparkle, pos2(r.left() + 7.0, r.center().y), 12.0, col);
    }
    ui.painter().galley(pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, col);
    if resp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(id, !open));
    }
    if open && has_body {
        let inner = Frame::NONE.inner_margin(Margin { left: 20, right: 0, top: 4, bottom: 2 }).show(ui, |ui| {
            text(ui, body, rg(13.5), t.ink2);
        });
        let b = inner.response.rect;
        ui.painter().line_segment([pos2(b.left() + 6.5, b.top() + 4.0), pos2(b.left() + 6.5, b.bottom())], Stroke::new(1.5, t.line_strong));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_start_unticked() {
        let changes: Vec<Change> = serde_json::from_str(r#"[{"action":"update","id":1,"duration":"2d"},{"action":"delete","id":2},{"action":"add","name":"X"}]"#).unwrap();
        let p = Proposal::new(changes, Snapshot::default(), None);
        assert_eq!(p.keep, [true, false, true]);
    }
}
