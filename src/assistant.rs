//! The Assistant page: a chat about the open plan, answered by the person's own Claude Code
//! (see `ai.rs`). Nothing in the plan changes until the person applies proposals (one Undo step).

use crate::ai::{self, Answer, Change, Event, Setup, Snapshot, Turn};
use crate::{app::*, icons::{draw as icon, Icon}, modern::{button_width_sized, draw_button, md, rg, sb, Btn, BTN_FONT}, recovery::{self, Goal, Verdict}};
use egui::*;
use std::{sync::mpsc::Receiver, time::Instant};

pub enum PState { Open, Applied { count: usize, problems: Vec<String> }, Failed(Vec<String>), Dismissed }
pub struct Proposal {
    pub changes: Vec<Change>, pub lines: Vec<String>, pub keep: Vec<bool>, pub snap: Snapshot,
    pub state: PState, pub goal: Option<Goal>, pub verdict: Option<(Vec<bool>, Option<Verdict>)>,
}
impl Proposal {
    fn new(changes: Vec<Change>, snap: Snapshot, goal: Option<Goal>) -> Proposal { Proposal { lines: ai::describe_changes(&changes, &snap), keep: changes.iter().map(|c| !ai::is_delete(c)).collect(), changes, snap, state: PState::Open, goal, verdict: None } }
}
#[derive(Default)]
pub struct Msg { pub user: bool, pub text: String, pub note: bool, pub proposal: Option<Proposal>, pub thinking: String, pub thought_secs: u64 }
impl Msg {
    fn user(text: &str) -> Msg { Msg { user: true, text: text.to_string(), ..Default::default() } }
    fn note(text: &str) -> Msg { Msg { text: text.to_string(), note: true, ..Default::default() } }
}
#[derive(Default)]
pub struct Assistant {
    pub setup: Setup, setup_rx: Option<Receiver<Setup>>, pub msgs: Vec<Msg>, pub input: String,
    session: Option<String>, turn: Option<Turn>, asked: Option<Snapshot>, partial: String,
    stage: ai::Stage, thinking: String, started: Option<Instant>, think_from: Option<Instant>,
    think_to: Option<Instant>, pub focus_input: bool, goal: Option<Goal>, pending: Option<(String, String)>,
}
impl Assistant {
    pub fn busy(&self) -> bool { self.turn.is_some() }
    fn reset_turn(&mut self) { self.partial.clear(); self.stage = ai::Stage::Starting; self.thinking.clear(); (self.started, self.think_from, self.think_to) = (None, None, None); }
    fn clear_conversation(&mut self) -> bool {
        if let Some(t) = self.turn.take() { t.stop(); }
        let was_busy = self.asked.take().is_some();
        self.reset_turn(); (self.session, self.goal, self.pending) = (None, None, None); was_busy
    }
    fn thought_secs(&self) -> u64 { self.think_from.map_or(0, |t0| self.think_to.unwrap_or_else(Instant::now).saturating_duration_since(t0).as_secs().max(1)) }
}

pub fn rescue_question(r: &recovery::Rescue, p: &crate::model::Project) -> (String, String) {
    let tail = if r.fixes.is_empty() { " PlanDeck found no change that brings it in. What would you do?" } else { " Which of PlanDeck's options would you pick, and could any of the changes it held back be sorted out?" };
    (format!("Help me get {} done by {}. It's {} late.{tail}", r.goal_name, r.goal.by.format("%a %-d %b"), recovery::days_words(r.late_days)),
     format!("<get_back_on_track>\n{}</get_back_on_track>\n\n", ai::tag_safe(&recovery::brief(r, p))))
}
fn work_dir() -> std::path::PathBuf { prefs_path().and_then(|p| p.parent().map(|d| d.join("Assistant"))).unwrap_or_else(|| std::env::temp_dir().join("PlanDeck Assistant")) }
const INPUT_ID: &str = "assistant_input";
fn button(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool) -> Response {
    let (r, _) = ui.allocate_exact_size(vec2(button_width_sized(ui.painter(), ic, label, 32.0, BTN_FONT), 32.0), Sense::hover());
    draw_button(ui, r, Id::new(id), kind, ic, label, enabled, false)
}
fn text(ui: &mut Ui, s: &str, font: FontId, color: Color32) { ui.add(Label::new(RichText::new(s).font(font).color(color)).wrap()); }

impl PlanApp {
    pub fn assistant_check(&mut self, ctx: &Context) {
        if self.assistant.setup_rx.is_none() { self.assistant.setup = Setup::Checking; self.assistant.setup_rx = Some(ai::check(ctx.clone(), work_dir())); }
    }
    pub fn assistant_poll(&mut self) {
        let a = &mut self.assistant;
        if let Some(s) = a.setup_rx.as_ref().and_then(|rx| rx.try_recv().ok()) { (a.setup, a.setup_rx) = (s, None); }
        let Some(turn) = &a.turn else { return };
        let mut answered = false;
        for ev in turn.poll() {
            match ev {
                Event::Session(id) => a.session = Some(id), Event::Thinking(t) => a.thinking.push_str(&t), Event::Partial(t) => a.partial = t,
                Event::Stage(st) => {
                    if st == ai::Stage::Thinking && a.think_from.is_none() { a.think_from = Some(Instant::now()); }
                    if matches!(st, ai::Stage::Writing | ai::Stage::Changes(_)) && a.think_from.is_some() { a.think_to.get_or_insert_with(Instant::now); }
                    a.stage = st;
                }
                Event::Done(Answer { reply, changes }) => {
                    let proposal = (!changes.is_empty()).then(|| Proposal::new(changes, a.asked.take().unwrap_or_default(), a.goal.clone()));
                    let text = if reply.trim().is_empty() && proposal.is_some() { "Here's what I'd change:".into() } else { reply.trim().to_string() };
                    let (thought_secs, thinking) = (a.thought_secs(), std::mem::take(&mut a.thinking).trim().to_string());
                    a.msgs.push(Msg { text, proposal, thinking, thought_secs, ..Default::default() }); answered = true;
                }
                Event::SignedOut(why) => {
                    let note = match &a.setup {
                        Setup::Ready { claude, own_login: true, .. } => { let c = claude.clone(); a.setup = Setup::SignedOut(c); format!("Claude Code isn't signed in, or its sign-in has run out. Open a terminal, run `{}`, then ask again.", ai::SIGN_IN_COMMAND) }
                        Setup::Ready { how, .. } => format!("Claude Code couldn't sign in with {how}.{}\n\nCheck the key or gateway settings Claude Code uses (whoever set up Claude Code on this computer can help), then ask again.", if why.trim().is_empty() { String::new() } else { format!(" It said: {}", why.trim()) }),
                        _ => "Claude Code isn't signed in.".into(),
                    };
                    a.msgs.push(Msg::note(&note)); answered = true;
                }
                Event::Failed(m) => {
                    let m = if m.contains("No conversation found") { a.session = None; "This conversation couldn't be continued. Ask again to start a new one.".into() } else { m };
                    a.msgs.push(Msg::note(&m)); answered = true;
                }
            }
        }
        if answered { a.turn = None; a.reset_turn(); if self.view != View::Assistant { self.status = "The assistant has answered".into(); } }
    }
    pub fn assistant_send(&mut self, ctx: &Context, question: &str) { self.assistant_send_with(ctx, question, ""); }
    pub fn assistant_ask_rescue(&mut self, r: &recovery::Rescue) {
        if self.assistant.busy() { self.assistant_stop(); }
        (self.assistant.goal, self.assistant.pending) = (Some(r.goal.clone()), Some(rescue_question(r, &self.proj)));
        self.actions.push(Action::SetView(View::Assistant));
    }
    fn assistant_send_with(&mut self, ctx: &Context, question: &str, extra: &str) {
        let (question, Setup::Ready { claude, .. }) = (question.trim(), &self.assistant.setup) else { return };
        if question.is_empty() || self.assistant.busy() { return; }
        let (plan, snap) = ai::describe_plan(&self.proj, &self.sel, self.today);
        let opts = ai::effective_options(&self.assistant_models(), &self.prefs.ai_model, &self.prefs.ai_effort);
        let turn = ai::ask(ctx.clone(), claude, &work_dir(), self.assistant.session.clone(), opts, format!("<plan>\n{plan}</plan>\n\n{extra}{question}"));
        let a = &mut self.assistant;
        a.msgs.push(Msg::user(question)); a.asked = Some(snap); a.reset_turn(); (a.started, a.turn) = (Some(Instant::now()), Some(turn));
    }
    fn assistant_models(&self) -> Vec<ai::Model> {
        match &self.assistant.setup { Setup::Ready { models, custom, .. } if !models.is_empty() => models.iter().filter(|m| !*custom || !m.overflow).cloned().collect(), _ => ai::fallback_models() }
    }
    pub fn assistant_stop(&mut self) {
        let a = &mut self.assistant;
        let Some(t) = a.turn.take() else { return };
        t.stop();
        let (so_far, thought_secs, thinking) = (std::mem::take(&mut a.partial), a.thought_secs(), std::mem::take(&mut a.thinking).trim().to_string());
        if !so_far.trim().is_empty() || !thinking.is_empty() { a.msgs.push(Msg { text: so_far.trim().to_string(), thinking, thought_secs, ..Default::default() }); }
        a.reset_turn(); a.msgs.push(Msg::note("Stopped."));
    }
    pub fn assistant_plan_replaced(&mut self) {
        let (a, mut retired) = (&mut self.assistant, false);
        let was_busy = a.clear_conversation();
        for p in a.msgs.iter_mut().filter_map(|m| m.proposal.as_mut()).filter(|p| matches!(p.state, PState::Open)) { p.state = PState::Failed(vec!["This was suggested for a plan that is no longer open.".into()]); retired = true; }
        if (was_busy || retired) && !a.msgs.is_empty() { a.msgs.push(Msg::note("A different plan was opened. Ask again to work on this one.")); }
    }
    pub fn assistant_new_chat(&mut self) { let a = &mut self.assistant; a.clear_conversation(); a.msgs.clear(); a.focus_input = true; }
    fn assistant_apply(&mut self, k: usize) {
        let Some(p) = self.assistant.msgs.get(k).and_then(|m| m.proposal.as_ref()) else { return };
        let mut proj = self.proj.clone();
        let r = ai::apply(&mut proj, &p.changes, &p.keep, &p.snap);
        let state = if r.count == 0 { PState::Failed(r.problems) } else {
            self.checkpoint(); self.proj = proj; self.welcome_hidden = true; self.changed();
            self.notify_undoable(format!("Applied {} change{} from the assistant", r.count, if r.count == 1 { "" } else { "s" }));
            PState::Applied { count: r.count, problems: r.problems }
        };
        if let Some(p) = self.assistant.msgs.get_mut(k).and_then(|m| m.proposal.as_mut()) { p.state = state; }
    }
    pub fn assistant_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.assistant.setup == Setup::Unchecked { self.assistant_check(&ctx); }
        if matches!(self.assistant.setup, Setup::Ready { .. }) && !self.assistant.busy() { if let Some((q, extra)) = self.assistant.pending.take() { self.assistant_send_with(&ctx, &q, &extra); } }
        self.assistant_check_proposals();
        if self.shot.is_some() && self.assistant.msgs.is_empty() && std::env::var_os("PLANDECK_ASSISTANT_DEMO").is_some() { self.assistant_demo(); }
        let rect = ui.max_rect(); ui.painter().rect_filled(rect, 0.0, th().surface);
        match self.assistant.setup.clone() { Setup::Ready { .. } => self.assistant_chat(ui, rect), other => self.assistant_setup(ui, rect, other) }
    }
    fn assistant_check_proposals(&mut self) {
        let today = self.today;
        for p in self.assistant.msgs.iter_mut().filter_map(|m| m.proposal.as_mut()) {
            if !matches!(p.state, PState::Open) || p.verdict.as_ref().is_some_and(|v| v.0 == p.keep) { continue; }
            let mut q = self.proj.clone();
            let r = ai::apply(&mut q, &p.changes, &p.keep, &p.snap); q.schedule();
            let verdict = (r.count > 0).then(|| {
                let (goal, dated) = match &p.goal { Some(g) => (g.clone(), true), None => (Goal::project_by(&self.proj, self.proj.finish_date().date()), false) };
                recovery::judge(&self.proj, &q, &goal.as_of(today), dated)
            });
            p.verdict = Some((p.keep.clone(), verdict));
        }
    }
    fn assistant_demo(&mut self) {
        let (_, snap) = ai::describe_plan(&self.proj, &self.sel, self.today);
        let last = snap.uids.len() as i64;
        let unpack = snap.names.iter().position(|x| x.starts_with("Unpack")).map_or(last - 2, |i| i as i64 + 1);
        let changes: Vec<Change> = serde_json::from_str(&format!(r#"[{{"action":"add","name":"Farewell lunch","duration":"1d","below":{last},"comes_after":"{last}","people":"Alex Morgan"}},{{"action":"update","id":{unpack},"duration":"4d"}}]"#)).unwrap_or_default();
        let a = &mut self.assistant;
        a.setup = Setup::Ready { claude: "claude".into(), how: "your Claude account".into(), models: Vec::new(), own_login: true, custom: false };
        a.msgs.extend([
            Msg::user("Add a farewell lunch for the team after the move, and give unpacking an extra day."),
            Msg {
                text: "Here's what I'd change:\n- Add a one-day \"Farewell lunch\" after the move is complete, with Alex Morgan organising it.\n- Give unpacking and desk setup four days instead of three.\n\nThat moves the finish by one working day.".into(),
                proposal: Some(Proposal::new(changes, snap, None)), thought_secs: 9,
                thinking: "The move completes at #20, so the lunch goes right after it with #20 as its predecessor. Alex Morgan coordinates the move, a natural organiser.\n\nUnpacking (#17) is three days and sits on the critical path, so one more day pushes the finish by a day.".into(), ..Default::default()
            },
        ]);
        if std::env::var("PLANDECK_ASSISTANT_DEMO").is_ok_and(|v| v == "busy") {
            a.msgs.push(Msg::user("Who has too much work next week?"));
            (a.turn, a.stage) = (Some(ai::Turn::idle()), ai::Stage::Thinking);
            (a.started, a.think_from) = (Instant::now().checked_sub(std::time::Duration::from_secs(14)), Instant::now().checked_sub(std::time::Duration::from_secs(11)));
            a.thinking = "Looking at next week's tasks and who is assigned. Sam has the IT cutover and the network check overlapping on Tuesday and Wednesday, about 14 hours a day. Alex is free after the move.".into();
        }
    }
    fn assistant_setup(&mut self, ui: &mut Ui, rect: Rect, setup: Setup) {
        let (t, w) = (th(), (rect.width() - 48.0).clamp(200.0, 520.0));
        let col = Rect::from_min_size(pos2(rect.center().x - w / 2.0, rect.top() + (rect.height() * 0.16).min(120.0)), vec2(w, rect.height()));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Min)));
        let (ir, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter().rect_filled(ir, 12.0, t.accent_soft); icon(ui.painter(), Icon::Chat, ir.center(), 22.0, t.accent); ui.add_space(14.0);
        let (title, body) = match &setup {
            Setup::Missing => ("Connect Claude Code", "The assistant answers questions about your plan and suggests changes you can apply. It works through Claude Code, Anthropic's AI assistant, installed on this computer and signed in with your own Claude account or API key.\n\nInstall Claude Code, sign in once in a terminal, then come back here."),
            Setup::SignedOut(_) => ("Sign in to Claude Code", "Claude Code is installed but isn't signed in. Open a terminal, run this command and follow the steps:"),
            _ => ("Looking for Claude Code…", "Checking this computer for Claude Code and its sign-in."),
        };
        text(&mut ui, title, sb(20.0), t.ink); ui.add_space(8.0); text(&mut ui, body, rg(14.0), t.ink2); ui.add_space(16.0);
        match &setup {
            Setup::Missing => { ui.horizontal(|ui| {
                if button(ui, "ai_install", Btn::Primary, None, "How to install", true).clicked() { ui.ctx().open_url(OpenUrl::new_tab(ai::INSTALL_URL)); }
                if button(ui, "ai_recheck", Btn::Outline, None, "Check again", true).clicked() { self.assistant_check(ui.ctx()); }
            }); }
            Setup::SignedOut(_) => {
                Frame::NONE.fill(t.chip).corner_radius(8.0).inner_margin(Margin::symmetric(12, 8)).show(&mut ui, |ui| { ui.horizontal(|ui| { ui.label(RichText::new(ai::SIGN_IN_COMMAND).font(FontId::monospace(14.0)).color(t.ink)); }); });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if button(ui, "ai_copy", Btn::Outline, None, "Copy command", true).clicked() { ui.ctx().copy_text(ai::SIGN_IN_COMMAND.to_string()); self.status = "Copied – paste it in a terminal".into(); }
                    if button(ui, "ai_recheck", Btn::Primary, None, "Check again", true).clicked() { self.assistant_check(ui.ctx()); }
                });
            }
            _ => { ui.add(Spinner::new().size(18.0).color(t.accent)); }
        }
        ui.add_space(24.0);
        text(&mut ui, "PlanDeck never sees your sign-in. Your questions, with a description of the open plan, go to Claude through Claude Code and count toward its usage.", rg(12.5), t.ink3);
    }
    fn assistant_chat(&mut self, ui: &mut Ui, rect: Rect) {
        let (t, ctx, busy, col_w) = (th(), ui.ctx().clone(), self.assistant.busy(), (rect.width() - 48.0).clamp(240.0, 760.0));
        let x0 = rect.center().x - col_w / 2.0;
        let mut fui = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(x0, rect.top() + 8.0), pos2(x0 + col_w, rect.bottom() - 12.0))).layout(Layout::bottom_up(Align::Min)));
        let how = match &self.assistant.setup { Setup::Ready { how, .. } => how.clone(), _ => String::new() };
        text(&mut fui, &format!("Answers come from Claude Code, signed in with {how}. Nothing in the plan changes until you press Apply."), rg(12.0), t.ink3);
        fui.add_space(6.0);
        let id = Id::new(INPUT_ID);
        let focused = ctx.memory(|m| m.has_focus(id));
        let enter = focused && !busy && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let (mut send, mut stop, mut pm, mut pe, models) = (false, false, None, None, self.assistant_models());
        let opts = ai::effective_options(&models, &self.prefs.ai_model, &self.prefs.ai_effort);
        let (mc, ec) = (model_choices(&models), effort_choices(&models, &opts.model));
        let box_resp = Frame::NONE.fill(t.surface).stroke(Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { t.accent } else { t.line_strong })).corner_radius(14.0).inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 8 }).show(&mut fui, |ui| {
            ui.set_width(col_w - 22.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                pm = choice_chip(ui, "ai_model", &mc, &opts.model);
                if !ec.is_empty() { pe = choice_chip(ui, "ai_effort", &ec, &opts.effort); }
                ui.add_space((ui.available_width() - 34.0).max(0.0));
                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                if busy { stop = draw_button(ui, r, Id::new("ai_stop"), Btn::Outline, Some(Icon::Stop), "", true, false).on_hover_text("Stop").clicked(); }
                else { send = draw_button(ui, r, Id::new("ai_send"), Btn::Primary, Some(Icon::ArrowUp), "", !self.assistant.input.trim().is_empty(), false).on_hover_text("Send  (Enter; Shift+Enter for a new line)").clicked(); }
            });
            ui.add_space(2.0);
            let (tw, line) = (ui.available_width(), ui.painter().layout_no_wrap("Ag".into(), rg(14.5), t.ink).size().y);
            let h = ui.painter().layout(self.assistant.input.clone(), rg(14.5), t.ink, tw - 8.0).size().y.max(line * 2.0).min(120.0) + 6.0;
            ui.allocate_ui_with_layout(vec2(tw, h), Layout::top_down(Align::Min), |ui| {
                ui.set_height(h);
                ScrollArea::vertical().id_salt("assistant_input_scroll").max_height(h).stick_to_bottom(true).show(ui, |ui| {
                    let hint = if self.proj.tasks.is_empty() { "Describe a project and ask for a plan…" } else { "Ask about this plan, or ask for changes…" };
                    ui.add(TextEdit::multiline(&mut self.assistant.input).id(id).frame(Frame::NONE).desired_rows(2).desired_width(tw).font(rg(14.5)).hint_text(RichText::new(hint).color(t.ink3)));
                });
            });
        });
        let mut focus = std::mem::take(&mut self.assistant.focus_input);
        if pm.is_some() || pe.is_some() { if let Some(m) = pm { self.prefs.ai_model = m; } if let Some(e) = pe { self.prefs.ai_effort = e; } self.save_prefs(); focus = true; }
        if stop { self.assistant_stop(); }
        if send || enter { let q = std::mem::take(&mut self.assistant.input); self.assistant_send(&ctx, &q); focus = true; }
        if focus { ctx.memory_mut(|m| m.request_focus(id)); }
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), box_resp.response.rect.top() - 10.0));
        let mut bui = ui.new_child(UiBuilder::new().max_rect(body)); bui.set_clip_rect(body.intersect(rect));
        let (mut apply, mut ask) = (None, None);
        ScrollArea::vertical().id_salt("assistant_chat").stick_to_bottom(true).auto_shrink([false, false]).show(&mut bui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space((x0 - rect.left()).max(0.0));
                ui.vertical(|ui| {
                    ui.set_width(col_w); ui.add_space(20.0);
                    if self.assistant.msgs.is_empty() && !busy { ask = self.assistant_intro(ui); }
                    for (k, m) in self.assistant.msgs.iter_mut().enumerate() {
                        if m.user { ui.with_layout(Layout::top_down(Align::Max), |ui| { Frame::NONE.fill(t.accent_soft).corner_radius(14.0).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| { ui.set_max_width(col_w * 0.82); text(ui, &m.text, rg(14.5), t.ink); }); }); }
                        else if m.note { text(ui, &m.text, rg(13.5), t.danger); }
                        else {
                            if !m.thinking.is_empty() || m.thought_secs > 0 { thought_block(ui, Id::new(("assistant_thought", k)), &format!("Thought for {}", secs_text(m.thought_secs)), &m.thinking, false); ui.add_space(8.0); }
                            if !m.text.is_empty() { text(ui, &m.text, rg(14.5), t.ink); }
                            if let Some(p) = &mut m.proposal { ui.add_space(10.0); if proposal_card(ui, k, p, col_w) { apply = Some(k); } }
                        }
                        ui.add_space(18.0);
                    }
                    if busy {
                        let (a, writing) = (&self.assistant, matches!(self.assistant.stage, ai::Stage::Writing | ai::Stage::Changes(_)));
                        if !a.thinking.trim().is_empty() {
                            let head = if writing { format!("Thought for {}", secs_text(a.thought_secs())) } else { "Thoughts so far".into() };
                            thought_block(ui, Id::new(("assistant_live_thought", a.msgs.len())), &head, a.thinking.trim(), !writing); ui.add_space(8.0);
                        }
                        if !a.partial.trim().is_empty() { text(ui, &a.partial, rg(14.5), t.ink); ui.add_space(8.0); }
                        let secs = a.started.map_or(0, |t0| t0.elapsed().as_secs());
                        ui.horizontal(|ui| { ui.add(Spinner::new().size(14.0).color(t.accent)); text(ui, &format!("{}…  {}", a.stage.label(), secs_text(secs)), rg(13.5), t.ink3); });
                        ui.add_space(18.0); ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    }
                });
            });
        });
        if let Some(k) = apply { self.assistant_apply(k); }
        if let Some(q) = ask { self.assistant_send(&ctx, &q); }
    }
    fn assistant_intro(&mut self, ui: &mut Ui) -> Option<String> {
        let (t, empty, mut picked) = (th(), self.proj.tasks.is_empty(), None);
        text(ui, "Ask about this plan", sb(20.0), t.ink); ui.add_space(6.0);
        text(ui, if empty { "Describe what you want to do and the assistant drafts the tasks. You see every change before it goes into the plan." } else { "Ask what's late or at risk, get a summary, or ask for changes. You see every change before it goes into the plan." }, rg(14.0), t.ink2);
        ui.add_space(16.0);
        let mut ideas: Vec<&str> = if empty { vec!["Plan a birthday party for next Saturday", "Draft the steps to launch a small website", "Plan moving house in six weeks"] } else { vec!["What's at risk of running late?", "Summarize this plan in a few lines", "Who has too much work, and what could change?"] };
        if !empty && !self.sel.is_empty() { ideas.push("Break the selected task into smaller steps"); }
        for (k, idea) in ideas.iter().enumerate() { if button(ui, ("ai_idea", k), Btn::Outline, Some(Icon::Sparkle), idea, true).clicked() { picked = Some((*idea).into()); } ui.add_space(4.0); }
        ui.add_space(12.0); picked
    }
}

fn proposal_card(ui: &mut Ui, k: usize, p: &mut Proposal, col_w: f32) -> bool {
    let (t, mut apply) = (th(), false);
    Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(12.0).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(col_w - 30.0);
        let (n, header) = (p.changes.len(), |ui: &mut Ui, s: &str, c: Color32| text(ui, s, sb(12.0), c));
        match &p.state {
            PState::Open => {
                header(ui, &format!("PROPOSED CHANGES · {n}"), t.ink3); ui.add_space(6.0);
                for (i, line) in p.lines.iter().enumerate() { ui.checkbox(&mut p.keep[i], RichText::new(line).font(rg(13.5)).color(t.ink)); }
                if let Some((_, Some(v))) = &p.verdict { ui.add_space(8.0); text(ui, &format!("Checked by PlanDeck: {}", v.headline()), rg(13.0), t.ink2); if let Some(w) = v.warning() { text(ui, &w, rg(13.0), t.warn); } }
                ui.add_space(10.0);
                let chosen = p.keep.iter().filter(|&&b| b).count();
                let label = if chosen == n { format!("Apply {}", if n == 1 { "change".into() } else { format!("all {n}") }) } else { format!("Apply {chosen}") };
                ui.horizontal(|ui| { if button(ui, ("ai_apply", k), Btn::Primary, Some(Icon::Check), &label, chosen > 0).clicked() { apply = true; } if button(ui, ("ai_dismiss", k), Btn::Ghost, None, "Dismiss", true).clicked() { p.state = PState::Dismissed; } });
            }
            PState::Applied { count, problems } => {
                header(ui, &crate::modern::keys(&format!("APPLIED {count} CHANGE{} · ⌘Z TO UNDO", if *count == 1 { "" } else { "S" })), t.success);
                for line in p.lines.iter().zip(&p.keep).filter(|(_, k)| **k).map(|(l, _)| l) { text(ui, line, rg(13.0), t.ink2); }
                for pr in problems { text(ui, pr, rg(13.0), t.warn); }
            }
            PState::Failed(problems) => { header(ui, "NOTHING WAS CHANGED", t.danger); for pr in problems { text(ui, pr, rg(13.0), t.ink2); } }
            PState::Dismissed => header(ui, &format!("{n} PROPOSED CHANGE{} DISMISSED", if n == 1 { "" } else { "S" }), t.ink3),
        }
    });
    apply
}

struct Choice { value: String, label: String, tip: String, older: bool }
fn model_choices(models: &[ai::Model]) -> Vec<Choice> {
    std::iter::once(Choice { value: String::new(), label: "Default model".into(), tip: "Use the model set in Claude Code".into(), older: false })
        .chain(models.iter().filter(|m| m.value != "default").map(|m| Choice { value: m.value.clone(), label: if m.display_name.is_empty() { m.value.clone() } else { m.display_name.clone() }, tip: m.description.clone(), older: m.overflow })).collect()
}
fn effort_choices(models: &[ai::Model], model: &str) -> Vec<Choice> {
    let Some(m) = ai::chosen_model(models, model).filter(|m| m.supports_effort && !m.supported_effort_levels.is_empty()) else { return Vec::new() };
    std::iter::once("").chain(m.supported_effort_levels.iter().map(String::as_str)).map(|l| { let (label, tip) = ai::effort_label(l); Choice { value: l.into(), label, tip: tip.into(), older: false } }).collect()
}
fn choice_row(ui: &mut Ui, c: &Choice, cur: &str) -> (bool, Rect) {
    let (t, sel) = (th(), c.value == cur);
    let (r, row) = ui.allocate_exact_size(vec2(ui.available_width().max(250.0), if c.tip.is_empty() { 30.0 } else { 42.0 }), Sense::click());
    if sel || row.hovered() { ui.painter().rect_filled(r, 6.0, if sel { t.accent_soft } else { t.hover }); }
    ui.painter().text(pos2(r.left() + 10.0, r.top() + 7.0), Align2::LEFT_TOP, &c.label, md(13.5), if sel { t.accent_ink } else { t.ink });
    if !c.tip.is_empty() { ui.painter().text(pos2(r.left() + 10.0, r.top() + 24.0), Align2::LEFT_TOP, &c.tip, rg(12.0), t.ink3); }
    if sel { icon(ui.painter(), Icon::Check, pos2(r.right() - 14.0, r.center().y), 13.0, t.accent_ink); }
    (row.clicked(), r)
}
fn choice_chip(ui: &mut Ui, id: &str, choices: &[Choice], cur: &str) -> Option<String> {
    let (t, active) = (th(), choices.iter().find(|c| c.value == cur));
    let galley = ui.painter().layout_no_wrap(active.or(choices.first()).map_or("", |c| c.label.as_str()).into(), md(12.5), Color32::PLACEHOLDER);
    let (slot, _) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, 28.0), Sense::hover());
    let rect = Rect::from_min_size(slot.min - vec2(8.0, 0.0), vec2(galley.size().x + 30.0, 28.0));
    let resp = ui.interact(rect, Id::new(("choice_chip", id)), Sense::click()).on_hover_text(active.map_or("", |c| c.tip.as_str()));
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp));
    if open || resp.hovered() { ui.painter().rect_filled(rect, 7.0, if open { t.accent_soft } else { t.hover }); }
    let col = if open { t.accent_ink } else if resp.hovered() { t.ink } else { t.ink2 };
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, col);
    icon(ui.painter(), Icon::ChevronDown, pos2(rect.right() - 12.0, rect.center().y + 0.5), 11.0, col);
    let (fold, reveal, mut picked) = (Id::new(("choice_chip_older", id)), Id::new(("choice_chip_reveal", id)), None);
    if resp.clicked() { let co = choices.iter().any(|c| c.older && c.value == cur); ui.ctx().data_mut(|d| { d.insert_temp(fold, co); d.insert_temp(reveal, true); }); }
    let max_h = (ui.ctx().content_rect().height() * 0.5).clamp(200.0, 420.0);
    Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(260.0);
        let reveal_now = ui.ctx().data_mut(|d| d.remove_temp::<bool>(reveal)).unwrap_or(false);
        ScrollArea::vertical().id_salt(("choice_chip_list", id)).max_height(max_h).show(ui, |ui| {
            let mut row = |ui: &mut Ui, c: &Choice| {
                let (clicked, r) = choice_row(ui, c, cur);
                if reveal_now && c.value == cur { ui.scroll_to_rect(r, Some(Align::Center)); }
                if clicked { picked = Some(c.value.clone()); ui.close(); }
            };
            for c in choices.iter().filter(|c| !c.older) { row(ui, c); }
            let older: Vec<&Choice> = choices.iter().filter(|c| c.older).collect();
            if !older.is_empty() {
                ui.separator();
                let open = ui.ctx().data(|d| d.get_temp::<bool>(fold)).unwrap_or(false);
                let (r, fold_row) = ui.allocate_exact_size(vec2(ui.available_width().max(250.0), 30.0), Sense::click());
                if fold_row.hovered() { ui.painter().rect_filled(r, 6.0, t.hover); }
                let col = if fold_row.hovered() { t.ink } else { t.ink2 };
                icon(ui.painter(), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(r.left() + 14.0, r.center().y), 12.0, col);
                ui.painter().text(pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, format!("Older models ({})", older.len()), md(13.0), col);
                if fold_row.clicked() { ui.ctx().data_mut(|d| d.insert_temp(fold, !open)); }
                if open { for c in older { row(ui, c); } }
            }
        });
    });
    picked.filter(|v| v != cur)
}
fn secs_text(s: u64) -> String { if s < 60 { format!("{s}s") } else { format!("{}m {}s", s / 60, s % 60) } }
fn thought_block(ui: &mut Ui, id: Id, head: &str, body: &str, live: bool) {
    let (t, open, has_body) = (th(), ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(live), !body.trim().is_empty());
    let g = ui.painter().layout_no_wrap(head.into(), md(13.0), Color32::PLACEHOLDER);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 24.0), if has_body { Sense::click() } else { Sense::hover() });
    let col = if resp.hovered() && has_body { t.ink } else { t.ink3 };
    icon(ui.painter(), if !has_body { Icon::Sparkle } else if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(r.left() + 7.0, r.center().y), 12.0, col);
    ui.painter().galley(pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, col);
    if resp.clicked() { ui.ctx().data_mut(|d| d.insert_temp(id, !open)); }
    if open && has_body {
        let b = Frame::NONE.inner_margin(Margin { left: 20, right: 0, top: 4, bottom: 2 }).show(ui, |ui| text(ui, body, rg(13.5), t.ink2)).response.rect;
        ui.painter().line_segment([pos2(b.left() + 6.5, b.top() + 4.0), pos2(b.left() + 6.5, b.bottom())], Stroke::new(1.5, t.line_strong));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn deletes_start_unticked() {
        let changes: Vec<Change> = serde_json::from_str(r#"[{"action":"update","id":1,"duration":"2d"},{"action":"delete","id":2},{"action":"add","name":"X"}]"#).unwrap();
        assert_eq!(Proposal::new(changes, Snapshot::default(), None).keep, [true, false, true]);
    }
}
