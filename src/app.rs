use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::color::{ColorMode, PRESETS};
use crate::settings::{self, BoxName, Border, Graph, Meter, OPTIONS, Settings, Sort};
use crate::sys::{self, Battery, Cpu, Disks, Mem, Net, Proc, Procs};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Filter,
    Help,
    /// y / n for sending a signal
    Confirm,
}

/// samples kept for the graphs
const HISTORY: usize = 1000;

pub struct History(pub VecDeque<f32>);

impl History {
    fn new() -> History {
        History(VecDeque::with_capacity(HISTORY))
    }

    fn push(&mut self, v: f32) {
        if self.0.len() == HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }
}

/// a line of the process list: the process, and its branch drawing in tree view
pub struct Row {
    pub idx: usize,
    pub prefix: String,
}

pub struct App {
    pub settings: Settings,
    pub cpu: Cpu,
    pub mem: Mem,
    pub net: Net,
    pub disks: Disks,
    pub battery: Battery,
    pub procs: Procs,
    pub cpu_hist: History,
    pub mem_hist: History,
    /// bytes per second
    pub rx_hist: History,
    pub tx_hist: History,
    pub rows: Vec<Row>,
    /// the selected process, followed as the list moves
    pub selected: Option<i32>,
    pub sel_idx: usize,
    /// the selection follows its process once you've moved it
    follow: bool,
    /// first row shown; the drawing keeps the selection in view
    pub scroll: Cell<usize>,
    /// rows the list had room for last frame, for Ctrl-d / PgDn
    pub page: Cell<usize>,
    pub filter: String,
    pub detail: bool,
    pub paused: bool,
    /// (pid, signal, name)
    pub confirm: Option<(i32, i32, String)>,
    pub mode: Mode,
    pub cmd: String,
    history: Vec<String>,
    history_idx: Option<usize>,
    pending_g: bool,
    last_update: Instant,
    started: Instant,
    message: Option<(String, bool, Instant)>,
    pub quit: bool,
}

impl App {
    pub fn new(settings: Settings) -> App {
        let mut app = App {
            settings,
            cpu: Cpu::new(),
            mem: Mem::default(),
            net: Net::default(),
            disks: Disks::default(),
            battery: Battery::default(),
            procs: Procs::new(),
            cpu_hist: History::new(),
            mem_hist: History::new(),
            rx_hist: History::new(),
            tx_hist: History::new(),
            rows: vec![],
            selected: None,
            sel_idx: 0,
            follow: false,
            scroll: Cell::new(0),
            page: Cell::new(10),
            filter: String::new(),
            detail: false,
            paused: false,
            confirm: None,
            mode: Mode::Normal,
            cmd: String::new(),
            history: vec![],
            history_idx: None,
            pending_g: false,
            last_update: Instant::now(),
            started: Instant::now(),
            message: None,
            quit: false,
        };
        // a first reading, so the screen isn't empty; rates need a second one, soon after
        app.sample(0.0);
        std::thread::sleep(Duration::from_millis(150));
        app.sample(0.15);
        app.last_update = Instant::now();
        app
    }

    /// seconds since start, for rainbow / cycle
    pub fn t(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    /// how long until the next update is due
    pub fn until_update(&self) -> Duration {
        Duration::from_millis(self.settings.interval as u64).saturating_sub(self.last_update.elapsed())
    }

    /// update everything, if it's time
    pub fn tick(&mut self) {
        if self.paused || !self.until_update().is_zero() {
            return;
        }
        let dt = self.last_update.elapsed().as_secs_f64();
        self.last_update = Instant::now();
        self.sample(dt);
    }

    fn sample(&mut self, dt: f64) {
        self.cpu.update();
        self.mem.update();
        self.net.update(&self.settings.iface, dt);
        self.disks.update(dt);
        self.battery.update();
        self.procs.update(dt);
        if dt > 0.0 {
            self.cpu_hist.push(self.cpu.total);
            self.mem_hist.push(if self.mem.total > 0 { self.mem.used as f32 / self.mem.total as f32 } else { 0.0 });
            self.rx_hist.push(self.net.rx as f32);
            self.tx_hist.push(self.net.tx as f32);
        }
        self.rebuild_rows();
    }

    /// a process's cpu as the user wants it shown, 0..1 (or more, for core % on a busy process)
    pub fn proc_cpu(&self, p: &Proc) -> f32 {
        if self.settings.per_core_pct { p.cpu } else { p.cpu / self.cpu.cores.len().max(1) as f32 }
    }

    /// Filter, sort and (in tree view) nest the processes, keeping the selection on the same one.
    pub fn rebuild_rows(&mut self) {
        let s = &self.settings;
        let list = &self.procs.list;
        let f = self.filter.to_lowercase();
        let visible: Vec<usize> = (0..list.len())
            .filter(|&i| {
                let p = &list[i];
                (s.kthreads || !p.kthread)
                    && (f.is_empty()
                        || p.name.to_lowercase().contains(&f)
                        || p.cmd.to_lowercase().contains(&f)
                        || p.user.to_lowercase() == f
                        || p.pid.to_string() == f)
            })
            .collect();
        let cmp = |a: &usize, b: &usize| {
            let (x, y) = (&list[*a], &list[*b]);
            // big numbers first; names and pids smallest first
            let o = match s.sort {
                Sort::Cpu => y.cpu.total_cmp(&x.cpu),
                Sort::Mem => y.mem.cmp(&x.mem),
                Sort::Threads => y.threads.cmp(&x.threads),
                Sort::Time => y.time.total_cmp(&x.time),
                Sort::Pid => x.pid.cmp(&y.pid),
                Sort::Name => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
                Sort::User => x.user.cmp(&y.user),
            }
            .then(x.pid.cmp(&y.pid));
            if s.reverse { o.reverse() } else { o }
        };
        let mut rows = vec![];
        if s.tree {
            let present: HashMap<i32, usize> = visible.iter().map(|&i| (list[i].pid, i)).collect();
            let mut kids: HashMap<i32, Vec<usize>> = HashMap::new();
            let mut roots = vec![];
            for &i in &visible {
                let pp = list[i].ppid;
                if pp != list[i].pid && present.contains_key(&pp) {
                    kids.entry(pp).or_default().push(i);
                } else {
                    roots.push(i);
                }
            }
            roots.sort_by(cmp);
            for v in kids.values_mut() {
                v.sort_by(cmp);
            }
            fn walk(i: usize, list: &[Proc], kids: &HashMap<i32, Vec<usize>>, lead: &str, last: bool, top: bool, rows: &mut Vec<Row>) {
                let prefix = if top { String::new() } else { format!("{lead}{}", if last { "└─" } else { "├─" }) };
                rows.push(Row { idx: i, prefix });
                if let Some(ch) = kids.get(&list[i].pid) {
                    let lead = if top { String::new() } else { format!("{lead}{}", if last { "  " } else { "│ " }) };
                    for (k, &c) in ch.iter().enumerate() {
                        walk(c, list, kids, &lead, k + 1 == ch.len(), false, rows);
                    }
                }
            }
            for &r in &roots {
                walk(r, list, &kids, "", true, true, &mut rows);
            }
        } else {
            let mut v = visible;
            v.sort_by(cmp);
            rows = v.into_iter().map(|idx| Row { idx, prefix: String::new() }).collect();
        }
        self.rows = rows;
        // once you've picked one, stay on that process (if it's gone, on the same line);
        // before that, the top line
        if self.follow
            && let Some(pid) = self.selected
            && let Some(i) = self.rows.iter().position(|r| self.procs.list[r.idx].pid == pid)
        {
            self.sel_idx = i;
        }
        self.sel_idx = self.sel_idx.min(self.rows.len().saturating_sub(1));
        self.selected = self.rows.get(self.sel_idx).map(|r| self.procs.list[r.idx].pid);
    }

    pub fn selected_proc(&self) -> Option<&Proc> {
        self.rows.get(self.sel_idx).map(|r| &self.procs.list[r.idx])
    }

    fn select(&mut self, i: isize) {
        self.follow = true;
        let n = self.rows.len() as isize;
        self.sel_idx = i.clamp(0, (n - 1).max(0)) as usize;
        self.selected = self.rows.get(self.sel_idx).map(|r| self.procs.list[r.idx].pid);
    }

    pub fn info(&mut self, s: impl Into<String>) {
        self.message = Some((s.into(), false, Instant::now()));
    }

    pub fn err(&mut self, s: impl Into<String>) {
        self.message = Some((s.into(), true, Instant::now()));
    }

    /// the message to show in the corner, while it is fresh
    pub fn flash(&self) -> Option<(String, bool)> {
        let (msg, err, at) = self.message.as_ref()?;
        let keep = if *err { 4.0 } else { 1.5 };
        if !self.settings.status && !err {
            return None;
        }
        (at.elapsed() < Duration::from_secs_f32(keep)).then(|| (msg.clone(), *err))
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        match self.mode {
            Mode::Help => self.mode = Mode::Normal,
            Mode::Command => self.key_command(k),
            Mode::Filter => self.key_filter(k),
            Mode::Confirm => self.key_confirm(k),
            Mode::Normal => self.key_normal(k),
        }
    }

    fn ask_signal(&mut self, sig: i32) {
        match self.selected_proc() {
            Some(p) => {
                self.confirm = Some((p.pid, sig, p.name.clone()));
                self.mode = Mode::Confirm;
            }
            None => self.err("no process selected"),
        }
    }

    fn key_confirm(&mut self, k: KeyEvent) {
        self.mode = Mode::Normal;
        let Some((pid, sig, name)) = self.confirm.take() else { return };
        if matches!(k.code, KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter) {
            match sys::signal(pid, sig) {
                Ok(()) => self.info(format!("sent {} to {name} ({pid})", sys::signal_name(sig))),
                Err(e) => self.err(format!("{name} ({pid}): {e}")),
            }
        } else {
            self.info("not sent");
        }
    }

    fn key_filter(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => {
                self.filter.clear();
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => self.mode = Mode::Normal,
            KeyCode::Backspace => {
                if self.filter.pop().is_none() {
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => self.filter.clear(),
            KeyCode::Down => self.select(self.sel_idx as isize + 1),
            KeyCode::Up => self.select(self.sel_idx as isize - 1),
            KeyCode::Char(c) => self.filter.push(c),
            _ => {}
        }
        self.rebuild_rows();
    }

    fn key_normal(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let g = std::mem::take(&mut self.pending_g);
        let page = self.page.get().max(1) as isize;
        let i = self.sel_idx as isize;
        let s = &mut self.settings;
        let msg: String = match k.code {
            KeyCode::Char('c') if ctrl => {
                self.quit = true;
                return;
            }
            KeyCode::Char('q') => {
                self.quit = true;
                return;
            }
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.rebuild_rows();
                    "filter cleared".into()
                } else if self.detail {
                    self.detail = false;
                    return;
                } else {
                    self.quit = true;
                    return;
                }
            }
            // moving
            KeyCode::Char('j') | KeyCode::Down => return self.select(i + 1),
            KeyCode::Char('k') | KeyCode::Up => return self.select(i - 1),
            KeyCode::Char('d') if ctrl => return self.select(i + page / 2),
            KeyCode::Char('u') if ctrl => return self.select(i - page / 2),
            KeyCode::Char('f') if ctrl => return self.select(i + page),
            KeyCode::Char('b') if ctrl => return self.select(i - page),
            KeyCode::PageDown => return self.select(i + page),
            KeyCode::PageUp => return self.select(i - page),
            KeyCode::Home => return self.select(0),
            KeyCode::Char('g') if g => return self.select(0),
            KeyCode::Char('g') => {
                self.pending_g = true;
                return;
            }
            KeyCode::Char('G') | KeyCode::End => return self.select(isize::MAX / 2),
            KeyCode::Enter => {
                self.detail = !self.detail;
                return;
            }
            KeyCode::Char('/') => {
                self.mode = Mode::Filter;
                return;
            }
            // processes
            KeyCode::Char('x') => return self.ask_signal(libc::SIGTERM),
            KeyCode::Char('X') => return self.ask_signal(libc::SIGKILL),
            KeyCode::Char(c @ ('s' | 'S')) => {
                s.sort = s.sort.step(c == 'S');
                let m = format!("sort by {}", s.sort.name());
                self.rebuild_rows();
                m
            }
            KeyCode::Char('r') => {
                s.reverse = !s.reverse;
                self.rebuild_rows();
                (if self.settings.reverse { "reversed" } else { "not reversed" }).into()
            }
            KeyCode::Char('t') => {
                s.tree = !s.tree;
                self.rebuild_rows();
                (if self.settings.tree { "tree" } else { "list" }).into()
            }
            KeyCode::Char('K') => {
                s.kthreads = !s.kthreads;
                self.rebuild_rows();
                (if self.settings.kthreads { "kernel threads shown" } else { "kernel threads hidden" }).into()
            }
            // look
            KeyCode::Char(c @ ('c' | 'C')) => {
                s.step_color(c == 'C');
                format!("color {}", s.color_name)
            }
            KeyCode::Char('m') => {
                s.color_mode = match s.color_mode {
                    ColorMode::Truecolor => ColorMode::Palette256,
                    ColorMode::Palette256 => ColorMode::Term,
                    ColorMode::Term => ColorMode::Truecolor,
                };
                format!("colormode {}", s.color_mode.name())
            }
            KeyCode::Char('b') => {
                s.border = s.border.step(false);
                format!("border {}", s.border.name())
            }
            KeyCode::Char('v') => {
                s.graph = if s.graph == Graph::Braille { Graph::Blocks } else { Graph::Braille };
                format!("graph {}", s.graph.name())
            }
            KeyCode::Char('M') => {
                s.meter = s.meter.step(false);
                format!("meter {}", s.meter.name())
            }
            KeyCode::Char('e') => {
                s.per_core = !s.per_core;
                (if s.per_core { "cores shown" } else { "cores hidden" }).into()
            }
            KeyCode::Char(d @ '1'..='5') => {
                let b = BoxName::ALL[(d as u8 - b'1') as usize];
                s.toggle_box(b);
                format!("{} {}", b.name(), if s.shows(b) { "shown" } else { "hidden" })
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                s.interval = (s.interval as f32 / 1.5).round().max(100.0) as u32;
                format!("every {} ms", s.interval)
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                s.interval = (s.interval as f32 * 1.5).round().min(60000.0) as u32;
                format!("every {} ms", s.interval)
            }
            KeyCode::Char(' ') | KeyCode::Char('p') => {
                self.paused = !self.paused;
                (if self.paused { "paused" } else { "going" }).into()
            }
            KeyCode::Char('?') | KeyCode::F(1) => {
                self.mode = Mode::Help;
                return;
            }
            KeyCode::Char(':') => {
                self.mode = Mode::Command;
                self.cmd.clear();
                self.history_idx = None;
                return;
            }
            _ => return,
        };
        self.info(msg);
    }

    fn key_command(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Char('c') if ctrl => self.mode = Mode::Normal,
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let line = std::mem::take(&mut self.cmd);
                if !line.trim().is_empty() {
                    self.history.retain(|h| h != &line);
                    self.history.push(line.clone());
                }
                self.execute(&line);
            }
            KeyCode::Backspace => {
                if self.cmd.pop().is_none() {
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Char('u') if ctrl => self.cmd.clear(),
            KeyCode::Char('w') if ctrl => {
                let t = self.cmd.trim_end().len();
                let cut = self.cmd[..t].rfind([' ', '=', ',']).map(|i| i + 1).unwrap_or(0);
                self.cmd.truncate(cut);
            }
            KeyCode::Up | KeyCode::Down => {
                if self.history.is_empty() {
                    return;
                }
                let n = self.history.len();
                let i = match (self.history_idx, k.code == KeyCode::Up) {
                    (None, true) => n - 1,
                    (None, false) => return,
                    (Some(i), true) => i.saturating_sub(1),
                    (Some(i), false) if i + 1 >= n => {
                        self.history_idx = None;
                        self.cmd.clear();
                        return;
                    }
                    (Some(i), false) => i + 1,
                };
                self.history_idx = Some(i);
                self.cmd = self.history[i].clone();
            }
            KeyCode::Tab => self.complete(),
            KeyCode::Char(c) => self.cmd.push(c),
            _ => {}
        }
    }

    /// Tab: commands, option names after `set `, and the values of options that have a list
    fn complete(&mut self) {
        let start = self.cmd.rfind(' ').map(|i| i + 1).unwrap_or(0);
        let word = self.cmd[start..].to_string();
        let colors = || PRESETS.iter().map(|(n, _)| *n).collect::<Vec<_>>();
        let cands: Vec<String> = if let Some((key, val)) = word.split_once('=') {
            let names: Vec<String> = match key {
                "color" => colors().into_iter().map(String::from).collect(),
                "cpucolor" | "memcolor" | "netcolor" | "diskcolor" => {
                    std::iter::once("auto").chain(colors()).map(String::from).collect()
                }
                "sort" => Sort::NAMES.iter().map(|s| s.to_string()).collect(),
                "graph" => Graph::NAMES.iter().map(|s| s.to_string()).collect(),
                "meter" => Meter::NAMES.iter().map(|s| s.to_string()).collect(),
                "border" => Border::NAMES.iter().map(|s| s.to_string()).collect(),
                "colormode" => ["truecolor", "256", "term"].iter().map(|s| s.to_string()).collect(),
                "cpupercent" => ["core", "all"].iter().map(|s| s.to_string()).collect(),
                "temp" => ["c", "f"].iter().map(|s| s.to_string()).collect(),
                "iface" => std::iter::once("auto".to_string()).chain(sys::interfaces()).collect(),
                _ => vec![],
            };
            names.into_iter().filter(|n| n.starts_with(val)).map(|n| format!("{key}={n}")).collect()
        } else if start == 0 {
            ["set", "w", "q", "reset", "help", "kill", "sort", "filter"]
                .iter()
                .filter(|c| c.starts_with(&word))
                .map(|c| c.to_string())
                .collect()
        } else if self.cmd.starts_with("kill ") {
            ["TERM", "KILL", "HUP", "INT", "STOP", "CONT", "USR1", "USR2"]
                .iter()
                .filter(|c| c.starts_with(&word.to_uppercase()))
                .map(|c| c.to_string())
                .collect()
        } else if self.cmd.starts_with("sort ") {
            Sort::NAMES.iter().filter(|c| c.starts_with(&word)).map(|c| c.to_string()).collect()
        } else {
            OPTIONS.iter().filter(|o| o.starts_with(&word)).map(|o| format!("{o}=")).collect()
        };
        match cands.len() {
            0 => {}
            1 => {
                self.cmd.truncate(start);
                self.cmd.push_str(&cands[0]);
                if start == 0 {
                    self.cmd.push(' ');
                }
            }
            _ => {
                let common = cands.iter().skip(1).fold(cands[0].clone(), |acc, c| {
                    acc.chars().zip(c.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect()
                });
                if common.len() > word.len() {
                    self.cmd.truncate(start);
                    self.cmd.push_str(&common);
                }
                let shown: Vec<&str> = cands.iter().map(|c| c.rsplit('=').next().unwrap_or(c)).collect();
                self.info(shown.join(" "));
            }
        }
    }

    pub fn execute(&mut self, line: &str) {
        let line = line.trim();
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match cmd {
            "" => {}
            "q" | "q!" | "quit" | "qa" | "x" => self.quit = true,
            "wq" => {
                self.write();
                self.quit = true;
            }
            "w" | "write" => self.write(),
            "help" | "h" => self.mode = Mode::Help,
            "reset" => {
                self.settings = Settings::default();
                self.rebuild_rows();
                self.info("back to the defaults (:w saves them)");
            }
            "kill" => match sys::signal_number(if rest.is_empty() { "TERM" } else { rest }) {
                Some(sig) => self.ask_signal(sig),
                None => self.err(format!("not a signal: {rest} (TERM, KILL, HUP, INT, STOP, CONT, USR1, or a number)")),
            },
            "sort" => self.execute(&format!("set sort={rest}")),
            "filter" | "f" => {
                self.filter = rest.to_string();
                self.rebuild_rows();
            }
            "set" | "se" if rest.is_empty() => {
                let s = self.settings.summary();
                self.info(s);
            }
            "set" | "se" => match self.settings.command_set(line) {
                Ok(()) => {
                    self.rebuild_rows();
                    self.info(rest.to_string());
                }
                Err(e) => self.err(e),
            },
            // `:color=pink`, `:tree`: a set without the set
            _ => {
                let key = cmd.split('=').next().unwrap_or("");
                let bare = key.trim_start_matches("no").trim_start_matches("inv").trim_end_matches('!');
                if OPTIONS.contains(&key) || OPTIONS.contains(&bare) {
                    self.execute(&format!("set {line}"));
                } else {
                    self.err(format!("not a command: {cmd} (try :set, :kill, :sort, :w, :q)"));
                }
            }
        }
    }

    fn write(&mut self) {
        let path = settings::config_file();
        let res = path
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| std::fs::write(&path, self.settings.to_rc()));
        match res {
            Ok(_) => self.info(format!("saved {}", tilde(&path))),
            Err(e) => self.err(format!("{}: {e}", path.display())),
        }
    }
}

fn tilde(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}
