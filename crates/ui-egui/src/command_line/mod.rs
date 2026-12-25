//! The Command Line panel (`view.command_line`): a line typed as a command's name, its inputs and
//! its options, `Box 40 20 5 Operation=Join`. In the bottom row beside the History it is one row
//! high, the prompt and the field; anywhere taller it shows its transcript above them. What a line
//! means is [`language`]; a command runs through the control queue, as an agent's or a plugin's
//! does, so a slow one leaves the window free.

mod language;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};

use egui::{Key, Modifiers, RichText};
use serde_json::{Value, json};
use solidcraft_engine::Session;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::ui_kit;
use language::{Ask, Catalogue, Entry, Host, Info, Job, Outcome, Prompt, Row, Say, State, ToolLine, Verb};

pub(crate) const TITLE_KEY: &str = "ui.command_line.command";
/// The part of a one-row panel that what was entered before may take.
const PROMPT_SHARE: f32 = 0.4;
/// How long after a command the field takes the keyboard back.
const REGAIN_FRAMES: u64 = 8;
/// The part of the field that its note may take.
const NOTE_SHARE: f32 = 0.6;
/// Earlier lines that are kept between sessions (`command_line_history`).
const HISTORY_LINES: usize = 50;

#[derive(Default)]
pub struct CommandLine {
    state: State,
    line: String,
    /// The schemas read so far, by command id.
    info: HashMap<String, Arc<Info>>,
    running: Option<Running>,
    /// The field takes the keyboard when it is next drawn.
    focus: bool,
    /// The last frame in which the field takes the keyboard back: a command that changes the
    /// workspace, such as Finish, drops it.
    regain: u64,
    /// Put the caret at the end: the line was changed for the user.
    to_end: bool,
    /// The suggestion an arrow key chose.
    chosen: Option<usize>,
    /// The suggestions are put away until the line changes.
    dismissed: bool,
    /// The list shows the earlier lines, oldest first.
    history: bool,
    /// The shape a drawing tool is making from points typed here.
    trace: Option<Trace>,
    /// The field, and the key taken from it at the start of this frame.
    field: Option<egui::Id>,
    key: Option<Key>,
}

/// A shape in the making, as the line that draws it.
struct Trace {
    verb: &'static Arc<Verb>,
    points: Vec<String>,
    /// Where its last point is.
    last: [f64; 2],
}

struct Running {
    job: Job,
    session: u64,
    reply: Receiver<Value>,
}

struct AppHost<'a> {
    session: &'a mut Session,
    info: &'a mut HashMap<String, Arc<Info>>,
}

impl Host for AppHost<'_> {
    fn info(&mut self, command: &str) -> Result<Arc<Info>, String> {
        if let Some(info) = self.info.get(command) {
            return Ok(info.clone());
        }
        let reply = self.session.execute("engine.describe", &json!({"command": command})).map_err(|e| e.to_string())?;
        let info = Arc::new(language::info(&reply));
        self.info.insert(command.to_string(), info.clone());
        Ok(info)
    }

    fn selected(&mut self) -> Vec<Value> {
        self.session.selected_items().unwrap_or_default().iter().filter_map(|item| serde_json::to_value(item).ok()).collect()
    }

    fn unit(&self) -> String {
        self.session.doc.units.clone()
    }

    fn draws(&self, command: &str) -> bool {
        self.session.active_sketch.is_some() && crate::tools::Tool::for_command(command).is_some()
    }
}

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let shown = solidcraft_engine_app::command_specs().into_iter().filter(|c| !c.id.starts_with("ui.") && !c.id.starts_with("engine."));
        Catalogue::new(shown.map(|c| (c.id, c.label)))
    })
}

/// The drawing tool that waits for a point in the open 2D sketch, however it was started, and the
/// points it has.
fn drawing(app: &SolveApp) -> Option<(&'static Arc<Verb>, Vec<Placed>)> {
    let tool = app.tool.as_ref()?;
    let world = crate::open_meshing::shown_world(app);
    if world.sketch(app.session.active_sketch?)?.sketch.view.three_d || !matches!(tool.kind, crate::tools::Kind::Draw(_)) {
        return None;
    }
    let placed = tool.pts.iter().map(|(at, name)| (name.clone(), [at.x, at.y])).collect();
    Some((catalogue().row(tool.cmd)?, placed))
}

type Placed = (Option<String>, [f64; 2]);

/// The panel is for the model and sketch workspaces.
pub(crate) fn available(app: &SolveApp) -> bool {
    !app.home.open && !crate::render_workspace::active(app) && !crate::render_ui::focused(app) && !crate::drawing_workspace::active(app)
}

/// The shortcut and the search box: show the panel and type in it.
pub(crate) fn start(app: &mut SolveApp) {
    app.preferences.command_line = true;
    app.command_line.focus = true;
}

/// The panel's field has the keyboard.
pub(crate) fn typing(app: &SolveApp, ctx: &egui::Context) -> bool {
    app.command_line.field.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

/// Takes a finished run's reply, and the field's own keys before shortcuts, focus changes and text editors see them.
pub(crate) fn begin_frame(app: &mut SolveApp, ctx: &egui::Context) {
    if poll(app) {
        app.command_line.regain = ctx.cumulative_frame_nr().saturating_add(REGAIN_FRAMES);
    }
    let panel = &mut app.command_line;
    if panel.running.is_some() {
        ctx.request_repaint();
    }
    panel.key = None;
    let Some(id) = panel.field else { return };
    // egui drops the focus on Escape before this hook: the key is still the field's.
    let blurred = ctx.input(|i| i.key_pressed(Key::Escape)) && ctx.memory(|m| m.focused().is_none() && m.had_focus_last_frame(id));
    if !(blurred || ctx.memory(|m| m.has_focus(id))) || ui_kit::Menu::any_open(ctx) {
        return;
    }
    if blurred {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    panel.key = [Key::ArrowUp, Key::ArrowDown, Key::Tab, Key::Escape].into_iter().find(|key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, *key)));
    if let Some(taken) = panel.key {
        ctx.input_mut(|i| i.raw.events.retain(|e| !matches!(e, egui::Event::Key { key, .. } if *key == taken)));
    }
}

/// Takes a finished run's reply, whether the panel shows or not.
fn poll(app: &mut SolveApp) -> bool {
    let Some(running) = &app.command_line.running else { return false };
    let reply = match running.reply.try_recv() {
        Ok(reply) => reply,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => json!({"ok": false, "error": tr!("ui.plugin_no_result")}),
    };
    let Some(running) = app.command_line.running.take() else { return false };
    let result = if reply["ok"] == true { Ok(&reply["result"]) } else { Err(reply["error"].as_str().unwrap_or_default().to_string()) };
    let failed = result.is_err();
    let line = running.job.line.clone();
    let again = app.command_line.state.finished(running.job, result);
    if !failed {
        remember(&mut app.preferences.command_line_history, line);
    }
    if failed {
        // The panel says it, beside the line that is to be put right.
        app.status = None;
    }
    if let Some(line) = again.filter(|_| app.command_line.line.is_empty()) {
        app.command_line.line = line;
        app.command_line.to_end = true;
        app.command_line.dismissed = true;
    }
    true
}

/// Adds a line that ran to the earlier ones, once, as the newest.
fn remember(history: &mut Vec<String>, line: String) {
    history.retain(|earlier| *earlier != line);
    history.push(line);
    let extra = history.len().saturating_sub(HISTORY_LINES);
    history.drain(..extra);
}

fn run(app: &mut SolveApp, panel: &mut CommandLine, job: Job) {
    let (request, reply) = solidcraft_control::ControlRequest::new("engine.execute", json!({"command": job.id, "params": job.args}));
    panel.running = Some(Running { job, session: app.session.uid, reply });
    app.control_held.push_back(request);
}

pub(crate) fn shared_content(app: &mut SolveApp, ui: &mut egui::Ui, one_row: bool) {
    let mut panel = std::mem::take(&mut app.command_line);
    // Another design is in front: a command half typed for the last one is dropped.
    if panel.running.as_ref().is_some_and(|r| r.session != app.session.uid) {
        panel.running = None;
        panel.state.cancel();
    }
    let open = panel.draw(app, ui, one_row);
    app.command_line = panel;
    if let Some(id) = open {
        app.start(&id);
    }
}

impl CommandLine {
    /// Draws the panel; the command whose own dialog or tool is to open.
    fn draw(&mut self, app: &mut SolveApp, ui: &mut egui::Ui, one_row: bool) -> Option<String> {
        self.follow(app);
        let prompt = {
            let mut host = AppHost { session: &mut app.session, info: &mut self.info };
            self.state.prompt(&mut host, catalogue(), &self.line)
        };
        let prompt = match drawing(app).filter(|_| !self.state.busy()) {
            Some((verb, placed)) if !self.line.trim_start().starts_with(char::is_alphabetic) => {
                let problem = language::for_tool(verb, &placed, &app.session.doc.units, &self.line).err();
                let ask = language::tool_ask(verb, placed.len());
                // The word being typed is not wrong yet.
                let problem = problem.filter(|_| self.line.ends_with(' '));
                Prompt { entered: verb.name.clone(), ask, problem, options: Vec::new(), rows: Vec::new(), armed: false }
            }
            _ => prompt,
        };
        self.history &= self.line.is_empty() && !self.state.busy();
        let prompt = if self.history { Prompt { rows: earlier(&app.preferences.command_line_history), armed: false, ..prompt } } else { prompt };
        let t = Tokens::get();
        if one_row {
            return ui
                .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if !prompt.entered.is_empty() {
                        let most = ui.available_width() * PROMPT_SHARE;
                        ui.scope(|ui| {
                            ui.set_max_width(most);
                            entered(ui, &prompt.entered);
                        });
                    }
                    self.field(app, ui, &prompt, true)
                })
                .inner;
        }
        let row = ui_kit::row_height() + t.space_8;
        let under = [true, !prompt.entered.is_empty(), !prompt.options.is_empty()].into_iter().filter(|shown| *shown).count();
        self.transcript(ui, (ui.available_height() - row * under as f32).max(ui_kit::row_height()));
        if !prompt.entered.is_empty() {
            entered(ui, &prompt.entered);
        }
        self.options(ui, &prompt);
        self.field(app, ui, &prompt, false)
    }

    /// What was entered and what came of it, the newest at the bottom. A click brings a line back.
    fn transcript(&mut self, ui: &mut egui::Ui, height: f32) {
        let t = Tokens::get();
        let mut back = None;
        egui::ScrollArea::vertical()
            .id_salt("command_line_log")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for entry in &self.state.log {
                    match entry {
                        Entry::Ran { line, result } => {
                            let mut text = egui::text::LayoutJob::default();
                            let font = egui::FontId::monospace(t.font_small);
                            text.append(line, 0.0, egui::TextFormat::simple(font.clone(), t.text));
                            if !result.is_empty() {
                                text.append(result, t.space_12, egui::TextFormat::simple(font, t.text_dim));
                            }
                            if ui.add(egui::Label::new(text).wrap().sense(egui::Sense::click())).clicked() {
                                back = Some(line.clone());
                            }
                        }
                        Entry::Problem(say) => {
                            ui.add(egui::Label::new(RichText::new(words(say)).size(t.font_small).color(t.error)).wrap());
                        }
                    }
                }
            });
        if let Some(line) = back {
            self.put(line);
        }
    }

    /// What the field shows at its right end: the next input, or what is wrong.
    fn note(&self, prompt: &Prompt, one_row: bool) -> Option<(String, bool)> {
        if let Some(running) = &self.running {
            return Some((tr!("ui.command_line.running", command = &running.job.line), false));
        }
        // Taller, the transcript above says what went wrong.
        let failed = match self.state.log.last() {
            Some(Entry::Problem(say)) if one_row && self.state.wrong && (self.line.is_empty() || self.dismissed) => Some(say),
            _ => None,
        };
        if let Some(say) = failed.or(prompt.problem.as_ref()) {
            return Some((words(say), true));
        }
        (!self.line.is_empty() && prompt.ask != Ask::Command).then(|| (ask_words(&prompt.ask), false))
    }

    /// The options and their values: a click starts one in the field.
    fn options(&mut self, ui: &mut egui::Ui, prompt: &Prompt) {
        if prompt.options.is_empty() {
            return;
        }
        let mut picked = None;
        egui::ScrollArea::horizontal().id_salt("command_line_options").show(ui, |ui| {
            ui.horizontal(|ui| {
                for option in &prompt.options {
                    let text = option.value.as_ref().map_or_else(|| option.name.clone(), |value| format!("{}={value}", option.name));
                    if ui_kit::choice_chip(ui, &format!("command_line:{}", option.name), &text, option.given).clicked() {
                        picked = Some(option.name.clone());
                    }
                }
            });
        });
        if let Some(name) = picked {
            let gap = if self.line.is_empty() || self.line.ends_with(' ') { "" } else { " " };
            self.put(format!("{}{gap}{name}=", self.line));
        }
    }

    /// Puts a line in the field, to go on typing.
    fn put(&mut self, line: String) {
        self.line = line;
        self.focus = true;
        self.to_end = true;
        self.chosen = None;
        self.dismissed = false;
    }

    fn field(&mut self, app: &mut SolveApp, ui: &mut egui::Ui, prompt: &Prompt, one_row: bool) -> Option<String> {
        let ctx = ui.ctx().clone();
        let id = ui.scope_id().with("command_line_field");
        self.field = Some(id);
        let list = id.with("suggestions");
        let open = !prompt.rows.is_empty() && !self.dismissed && self.running.is_none() && ctx.memory(|m| m.has_focus(id));
        let mut accepted = None;
        // A press on a suggestion lands before the field loses the keyboard to it.
        if open
            && let Some(at) = ctx.input(|i| if i.pointer.primary_pressed() { i.pointer.interact_pos() } else { None })
            && let Some(row) =
                ctx.data(|d| d.get_temp::<Vec<egui::Rect>>(list.with("rows"))).and_then(|rows| rows.iter().position(|r| r.contains(at)))
        {
            accepted = Some(row);
        }
        match self.key.take() {
            Some(Key::Escape) if self.line.is_empty() && drawing(app).is_some() => {
                self.traced(app);
                crate::tools::finish(app);
            }
            Some(Key::Escape) => self.escape(&ctx, id),
            Some(Key::Tab) if open => accepted = Some(self.chosen.unwrap_or(0)),
            Some(key @ (Key::ArrowUp | Key::ArrowDown)) if open => self.choose(key == Key::ArrowDown, prompt),
            // The newest is at the bottom, next to the field.
            Some(Key::ArrowUp) if self.line.is_empty() && !self.state.busy() && !app.preferences.command_line_history.is_empty() => {
                self.history = true;
                self.dismissed = false;
                self.chosen = earlier(&app.preferences.command_line_history).len().checked_sub(1);
                ctx.request_repaint();
            }
            _ => {}
        }
        let hint = if !prompt.entered.is_empty() { ask_words(&prompt.ask) } else { tr!("ui.command_line.hint").to_string() };
        let note = self.note(prompt, one_row);
        // A keyboard on the screen has no Escape: a button does the same while there is something
        // to take back.
        let clear = (!self.line.is_empty() || self.state.busy()).then(|| tr!("ui.command_line.clear"));
        let (response, clear) = ui_kit::shell_field_noted(ui, id, &mut self.line, &hint, note, NOTE_SHARE, clear);
        crate::scenario::publish_rect("command_line:field", response.rect);
        if let Some(clear) = clear {
            crate::scenario::publish_rect("command_line:clear", clear.rect);
            crate::scenario::publish_handle("command_line:clear", clear.rect.center());
            if clear.clicked() {
                self.line.clear();
                self.state.cancel();
                self.focus = true;
                self.state.wrong = false;
            }
        }
        // Not after a click elsewhere, nor from a box that has it now.
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.regain = 0;
        }
        let dropped = ctx.cumulative_frame_nr() <= self.regain && ctx.memory(|m| m.focused().is_none());
        if self.focus || dropped || accepted.is_some() {
            self.focus = false;
            response.request_focus();
        }
        if response.has_focus() {
            // Tab completes and Escape cancels here, so neither takes the keyboard away.
            let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ctx.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        }
        if response.changed() {
            self.chosen = None;
            self.dismissed = false;
        }
        let entered = response.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
        let mut start = None;
        if entered {
            response.request_focus();
            // An arrow key chose a row, or a name is typed in part: Enter takes that first.
            let armed = prompt.armed && !self.dismissed && !prompt.rows.is_empty();
            if let Some(row) = self.chosen.or(armed.then_some(0)).filter(|_| !self.dismissed).and_then(|i| prompt.rows.get(i)) {
                self.line = language::accept(&self.line, row);
                self.to_end = true;
                self.chosen = None;
                if row.is_command {
                    start = self.enter(app);
                }
            } else {
                start = self.enter(app);
            }
        } else if open {
            let t = Tokens::get();
            let rows: Vec<_> = prompt
                .rows
                .iter()
                .map(|row| ui_kit::PopupOption {
                    text: &row.text,
                    detail: &row.detail,
                    kind: &row.kind,
                    color: if row.is_command { t.form_ink } else { t.form_primary },
                })
                .collect();
            let chosen = self.chosen.or(prompt.armed.then_some(0));
            let hint = tr!("ui.command_line.keys");
            let clicked = ui_kit::popup_list(&ctx, list, response.rect, chosen, &rows, hint);
            if let Some(row) = accepted.or(clicked).and_then(|i| prompt.rows.get(i)) {
                self.put(language::accept(&self.line, row));
                ctx.request_repaint();
            }
        }
        if self.to_end {
            self.to_end = false;
            let mut state = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
            let end = egui::text::CCursor::new(self.line.chars().count());
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(&ctx, id);
        }
        start
    }

    /// Keeps up with the drawing tool: a point clicked in the view joins those typed here, and
    /// the shape is a line of the history once the tool is done with it.
    fn follow(&mut self, app: &mut SolveApp) {
        let Some(trace) = &mut self.trace else { return };
        let now = drawing(app).filter(|(verb, _)| verb.id == trace.verb.id).and_then(|(_, placed)| placed.last().cloned());
        match now {
            Some((_, at)) if at != trace.last => {
                trace.points.push(language::coordinates(at, &app.session.doc.units));
                trace.last = at;
            }
            Some(_) => {}
            None => self.traced(app),
        }
    }

    /// The shape is done.
    fn traced(&mut self, app: &mut SolveApp) {
        // One point alone drew nothing.
        if let Some(trace) = self.trace.take().filter(|trace| trace.points.len() > 1) {
            let line = format!("{} {}", trace.verb.name, trace.points.join(" "));
            remember(&mut app.preferences.command_line_history, line.clone());
            self.state.drew(line);
        }
    }

    /// Gives the drawing tool points typed here, one after another.
    fn place(&mut self, app: &mut SolveApp, words: &[String], points: Vec<[f64; 2]>) {
        for (word, at) in words.iter().zip(points) {
            let Some((verb, placed)) = drawing(app) else { return };
            let units = app.session.doc.units.clone();
            if self.trace.is_none()
                && let Some((_, last)) = placed.last()
            {
                let points = placed.iter().map(|(_, at)| language::coordinates(*at, &units)).collect();
                self.trace = Some(Trace { verb, points, last: *last });
            }
            crate::tools::place(app, (cad_values::Vec2::new(at[0], at[1]), None));
            let left = drawing(app).and_then(|(_, placed)| placed.last().cloned());
            // The tool refused the point and said why.
            if left.as_ref().is_some_and(|(_, last)| *last != at) {
                continue;
            }
            match &mut self.trace {
                Some(trace) => {
                    trace.points.push(word.clone());
                    trace.last = at;
                }
                None => self.trace = Some(Trace { verb, points: vec![language::coordinates(at, &units)], last: at }),
            }
            if left.is_none() {
                self.traced(app);
            }
        }
    }

    /// Enters the line; the command whose own dialog or tool is to open.
    fn enter(&mut self, app: &mut SolveApp) -> Option<String> {
        if self.running.is_some() {
            return None;
        }
        self.state.wrong = false;
        if !self.state.busy()
            && let Some((verb, placed)) = drawing(app)
        {
            match language::for_tool(verb, &placed, &app.session.doc.units, &self.line) {
                Ok(ToolLine::Points(points)) => {
                    let words = language::tokens(&self.line);
                    self.place(app, &words, points);
                    self.line.clear();
                    return None;
                }
                Ok(ToolLine::Length(length)) => {
                    if self.trace.is_none()
                        && let Some((_, last)) = placed.last()
                    {
                        self.trace = Some(Trace { verb, points: vec![language::coordinates(*last, &app.session.doc.units)], last: *last });
                    }
                    crate::sketch_dims::place_length(app, &length);
                    self.follow(app);
                    self.line.clear();
                    return None;
                }
                Ok(ToolLine::Finish(line)) => {
                    self.line = line;
                    // The run itself is a line of the history.
                    self.trace = None;
                    if let Some(tool) = app.tool.as_mut() {
                        tool.pts.clear();
                        crate::sketch_dims::reset(tool);
                    }
                }
                Ok(ToolLine::Other) if self.line.trim().is_empty() => {
                    self.traced(app);
                    crate::tools::finish(app);
                    return None;
                }
                Ok(ToolLine::Other) => self.traced(app),
                Err(say) => {
                    self.state.say(say);
                    return None;
                }
            }
        }
        let outcome = {
            let mut host = AppHost { session: &mut app.session, info: &mut self.info };
            self.state.submit(&mut host, catalogue(), &self.line)
        };
        if outcome != Outcome::Kept {
            self.line.clear();
        }
        match outcome {
            Outcome::Run(job) => run(app, self, job),
            Outcome::Open(id) => return Some(id),
            Outcome::Taken | Outcome::Kept => {}
        }
        None
    }

    /// Escape takes back one thing at a time: the suggestions, the line, the command, then the
    /// keyboard.
    fn escape(&mut self, ctx: &egui::Context, id: egui::Id) {
        self.state.wrong = false;
        if self.chosen.take().is_some() {
            self.history = false;
            return;
        }
        if !self.line.is_empty() {
            self.line.clear();
        } else if self.state.busy() {
            self.state.cancel();
        } else {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }

    /// An arrow key in the suggestions.
    fn choose(&mut self, down: bool, prompt: &Prompt) {
        let last = prompt.rows.len().saturating_sub(1);
        let from = self.chosen.or(prompt.armed.then_some(0));
        self.chosen = Some(match from {
            None => {
                if down {
                    0
                } else {
                    last
                }
            }
            Some(at) if down => {
                if at >= last {
                    0
                } else {
                    at + 1
                }
            }
            Some(at) => at.checked_sub(1).unwrap_or(last),
        });
    }
}

/// The earlier lines as a list, oldest first. The setting may hold anything.
fn earlier(history: &[String]) -> Vec<Row> {
    let shown = history.iter().filter(|line| !line.is_empty() && line.len() <= language::MAX_LINE && !line.contains(char::is_control));
    let rows: Vec<Row> = shown.map(|line| Row { text: line.clone(), kind: String::new(), detail: String::new(), is_command: false }).collect();
    let extra = rows.len().saturating_sub(HISTORY_LINES);
    rows.into_iter().skip(extra).collect()
}

/// What was entered before the line that is typed.
fn entered(ui: &mut egui::Ui, line: &str) {
    let t = Tokens::get();
    let text = RichText::new(line).monospace().size(t.font_small).color(t.text_dim);
    let response = ui.add(egui::Label::new(text).truncate());
    crate::scenario::publish_rect("command_line:entered", response.rect);
}

fn ask_words(ask: &Ask) -> String {
    match ask {
        Ask::Command => tr!("ui.command_line.command").into(),
        Ask::Input { name, form, offer } => {
            // `p0`, `p1`: the points of a shape that have no name of their own.
            let mut text = match name.strip_prefix('P').and_then(|n| n.parse::<u8>().ok()) {
                Some(at) => tr!("ui.command_line.point", number = &at.saturating_add(1).to_string()),
                None => name.clone(),
            };
            if !form.is_empty() {
                text.push_str(&format!(" ({form})"));
            }
            if let Some(offer) = offer {
                text.push_str(&format!(" <{offer}>"));
            }
            text
        }
        Ask::Select(name) => tr!("ui.command_line.select", what = name),
        Ask::NextPoint => tr!("ui.command_line.next_point").into(),
        Ask::Selected(count) => tr!("ui.command_line.selected", count = &count.to_string()),
        Ask::Ready => tr!("ui.command_line.ready").into(),
    }
}

fn words(say: &Say) -> String {
    match say {
        Say::Unknown(name) => tr!("ui.command_line.unknown", name = name),
        Say::Several(name) => tr!("ui.command_line.several", name = name),
        Say::TooMany { command, text } => tr!("ui.command_line.too_many", command = command, text = text),
        Say::NoOption { command, option } => tr!("ui.command_line.no_option", command = command, option = option),
        Say::NotAPoint(text) => tr!("ui.command_line.not_a_point", text = text),
        Say::NotADirection(text) => tr!("ui.command_line.not_a_direction", text = text),
        Say::PlainNumbers(text) => tr!("ui.command_line.plain_numbers", text = text),
        Say::NoPointBefore(text) => tr!("ui.command_line.no_point_before", text = text),
        Say::Needs(ask) => match ask {
            Ask::Select(_) => ask_words(ask),
            _ => tr!("ui.command_line.needs", what = &ask_words(ask)),
        },
        Say::TooLong => tr!("ui.command_line.too_long").into(),
        Say::App(text) => crate::i18n::tr_diagnostic(text),
    }
}
