use std::collections::VecDeque;

use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
};

use crate::app::{App, Mode};
use crate::color::{self, ColorMode, Rgb, Scheme};
use crate::settings::{BoxName, Border, Graph, Meter, Settings};
use crate::sys;

/// Colors for one frame.
struct Look<'a> {
    s: &'a Settings,
    t: f32,
    bg: Color,
}

impl Look<'_> {
    fn fg(&self, c: Rgb) -> Color {
        color::to_term(c, self.s.color_mode, 1.0).0
    }

    /// `level` 0 (low, the gradient's bottom color) to 1 (high, its top color); `fx` across
    fn rgb(&self, sc: &Scheme, level: f32, fx: f32) -> Rgb {
        sc.at(fx, 1.0 - level.clamp(0.0, 1.0), self.t, self.s.hue_speed)
    }

    fn level(&self, sc: &Scheme, level: f32, fx: f32) -> Style {
        Style::new().fg(self.fg(self.rgb(sc, level, fx))).bg(self.bg)
    }

    /// a number colored by how high it is; nothing at all stays quiet
    fn value(&self, sc: &Scheme, level: f32) -> Style {
        if level < 0.0005 { self.dim() } else { self.level(sc, level, 0.5) }
    }

    fn text(&self) -> Style {
        Style::new().bg(self.bg)
    }

    fn dim(&self) -> Style {
        Style::new().fg(Color::DarkGray).bg(self.bg)
    }

    /// the title: the gradient's top, bright
    fn title(&self, sc: &Scheme) -> Style {
        self.level(sc, 1.0, 0.5).add_modifier(Modifier::BOLD)
    }

    fn border(&self, sc: &Scheme) -> Style {
        let c = self.s.border_color.unwrap_or_else(|| self.rgb(sc, 0.55, 0.5).scale(0.6));
        let fg = if self.s.color_mode == ColorMode::Term && self.s.border_color.is_none() { Color::DarkGray } else { self.fg(c) };
        Style::new().fg(fg).bg(self.bg)
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    let s = &app.settings;
    let bg = s.background.map(|c| color::to_term(c, s.color_mode, 1.0).0).unwrap_or(Color::Reset);
    if s.background.is_some() {
        f.buffer_mut().set_style(area, Style::new().bg(bg));
    }
    let look = Look { s, t: app.t(), bg };
    // the last row is for messages and prompts only when there's one to show
    let (cpu, mem, disk, net, procs) = layout(app, area);
    if let Some(r) = cpu {
        draw_cpu(f, app, &look, r);
    }
    if let Some(r) = mem {
        draw_mem(f, app, &look, r);
    }
    if let Some(r) = disk {
        draw_disks(f, app, &look, r);
    }
    if let Some(r) = net {
        draw_net(f, app, &look, r);
    }
    if let Some(r) = procs {
        draw_procs(f, app, &look, r);
    }
    if s.boxes.is_empty() {
        let msg = "every box is hidden: 1-5 bring them back";
        let r = Rect { y: area.y + area.height / 2, height: 1.min(area.height), ..area };
        f.render_widget(Paragraph::new(msg).style(look.dim()).centered(), r);
    }

    let bottom = Rect { y: area.bottom().saturating_sub(1), height: 1.min(area.height), ..area };
    let prompt = |f: &mut Frame, text: String| {
        let line = Line::from(Span::styled(text.clone(), Style::new().fg(Color::White).bg(Color::Black)));
        f.render_widget(Clear, bottom);
        f.render_widget(Paragraph::new(line).style(Style::new().bg(Color::Black)), bottom);
        let x = bottom.x + (text.chars().count() as u16).min(bottom.width.saturating_sub(1));
        f.set_cursor_position((x, bottom.y));
    };
    match app.mode {
        Mode::Command => prompt(f, format!(":{}", app.cmd)),
        Mode::Filter => prompt(f, format!("/{}", app.filter)),
        Mode::Confirm => {
            if let Some((pid, sig, name)) = &app.confirm {
                prompt(f, format!("send {} to {name} ({pid})? y/n ", sys::signal_name(*sig)));
            }
        }
        Mode::Help => draw_help(f, app, area),
        Mode::Normal => {
            if let Some((msg, err)) = app.flash() {
                let w = (msg.chars().count() as u16 + 2).min(area.width);
                let r = Rect { x: area.right().saturating_sub(w), width: w, ..bottom };
                let st = if err { Style::new().fg(Color::White).bg(Color::Red) } else { Style::new().fg(Color::Black).bg(Color::Gray) };
                f.render_widget(Clear, r);
                f.render_widget(Paragraph::new(Span::styled(format!(" {msg} "), st)), r);
            }
        }
    }
}

type Boxes = (Option<Rect>, Option<Rect>, Option<Rect>, Option<Rect>, Option<Rect>);

/// Where each box goes: cpu across the top, then mem / disk / net stacked on the left and the
/// processes on the right (stacked above each other when the window is narrow).
fn layout(app: &App, area: Rect) -> Boxes {
    let s = &app.settings;
    let show = |b| s.shows(b);
    let left_boxes: Vec<BoxName> = [BoxName::Mem, BoxName::Disk, BoxName::Net].into_iter().filter(|b| show(*b)).collect();
    let below = !left_boxes.is_empty() || show(BoxName::Proc);
    let mut rest = area;
    let mut cpu = None;
    if show(BoxName::Cpu) {
        let h = if below { ((area.height as f32 * s.cpu_height).round() as u16).clamp(5.min(area.height), area.height) } else { area.height };
        cpu = Some(Rect { height: h, ..area });
        rest = Rect { y: area.y + h, height: area.height - h, ..area };
    }
    if rest.height == 0 {
        return (cpu, None, None, None, None);
    }
    let (left, procs) = match (left_boxes.is_empty(), show(BoxName::Proc)) {
        (true, true) => (None, Some(rest)),
        (false, false) => (Some(rest), None),
        (true, false) => (None, None),
        (false, true) if rest.width >= 80 => {
            let w = ((rest.width as f32 * 0.4) as u16).clamp(32, 64);
            (Some(Rect { width: w, ..rest }), Some(Rect { x: rest.x + w, width: rest.width - w, ..rest }))
        }
        (false, true) => {
            // narrow: the left boxes side by side, above the processes
            let h = (rest.height * 2 / 5).max(7).min(rest.height);
            let strip = Rect { height: h, ..rest };
            let procs = Some(Rect { y: rest.y + h, height: rest.height - h, ..rest });
            let n = left_boxes.len() as u16;
            let mut out = (None, None, None);
            for (i, b) in left_boxes.iter().enumerate() {
                let i = i as u16;
                let x = strip.x + strip.width * i / n;
                let r = Some(Rect { x, width: strip.x + strip.width * (i + 1) / n - x, ..strip });
                match b {
                    BoxName::Mem => out.0 = r,
                    BoxName::Disk => out.1 = r,
                    _ => out.2 = r,
                }
            }
            return (cpu, out.0, out.1, out.2, procs);
        }
    };
    let (mut mem, mut disk, mut net) = (None, None, None);
    if let Some(l) = left {
        // disks get what their lines need; mem and net share the rest
        let disk_rows = app.disks.list.len().max(1) as u16;
        let disk_h = if show(BoxName::Disk) {
            let want = disk_rows * if l.height >= 30 { 2 } else { 1 } + 2;
            if left_boxes.len() == 1 { l.height } else { want.min(l.height / 2) }
        } else {
            0
        };
        let others = left_boxes.iter().filter(|b| **b != BoxName::Disk).count() as u16;
        let left_h = l.height - disk_h;
        let mem_h = if show(BoxName::Mem) { if others == 2 { left_h.div_ceil(2) } else { left_h } } else { 0 };
        let net_h = left_h - mem_h;
        let mut y = l.y;
        for (b, h) in [(BoxName::Mem, mem_h), (BoxName::Disk, disk_h), (BoxName::Net, net_h)] {
            if h == 0 || !show(b) {
                continue;
            }
            let r = Some(Rect { y, height: h, ..l });
            y += h;
            match b {
                BoxName::Mem => mem = r,
                BoxName::Disk => disk = r,
                _ => net = r,
            }
        }
    }
    (cpu, mem, disk, net, procs)
}

/// A box with a title on the left of the top border, `right` on the right of it, and `bottom`
/// along the bottom border. Returns the inside.
fn frame(f: &mut Frame, look: &Look, sc: &Scheme, area: Rect, title: Line, right: Option<Line>, bottom: Option<Line>) -> Rect {
    let (borders, kind) = match look.s.border {
        Border::Rounded => (Borders::ALL, BorderType::Rounded),
        Border::Plain => (Borders::ALL, BorderType::Plain),
        Border::Thick => (Borders::ALL, BorderType::Thick),
        Border::Double => (Borders::ALL, BorderType::Double),
        Border::None => (Borders::NONE, BorderType::Plain),
    };
    let mut block = Block::new().borders(borders).border_type(kind).border_style(look.border(sc)).style(look.text()).title(title);
    if let Some(r) = right {
        block = block.title(r.right_aligned());
    }
    if let Some(b) = bottom
        && borders != Borders::NONE
    {
        block = block.title_bottom(b.right_aligned());
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

/// " name " in the title style, then dim extra spans
fn title<'a>(look: &Look, sc: &Scheme, name: &str, extra: Vec<Span<'a>>) -> Line<'a> {
    let mut spans = vec![Span::styled(format!(" {name}"), look.title(sc))];
    for e in extra {
        spans.push(Span::raw(" "));
        spans.push(e);
    }
    spans.push(Span::raw(" "));
    Line::from(spans)
}

// ---------------------------------------------------------------------------------------------
// pieces

const LOWER: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const LEFT: [char; 9] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

/// A horizontal meter, colored low to high along its length.
fn meter(buf: &mut Buffer, look: &Look, sc: &Scheme, x: u16, y: u16, w: u16, frac: f32) {
    let frac = frac.clamp(0.0, 1.0);
    let w_f = w.max(1) as f32;
    for i in 0..w {
        let at = (i as f32 + 0.5) / w_f;
        let lit = look.level(sc, at, at);
        let cell = &mut buf[(x + i, y)];
        match look.s.meter {
            Meter::Squares => {
                let on = frac * w_f > i as f32 + 0.25;
                cell.set_char('■').set_style(if on { lit } else { look.dim() });
            }
            Meter::Line => {
                let on = frac * w_f > i as f32 + 0.25;
                cell.set_char(if on { '━' } else { '─' }).set_style(if on { lit } else { look.dim() });
            }
            Meter::Blocks => {
                let e = ((frac * w_f - i as f32) * 8.0).round().clamp(0.0, 8.0) as usize;
                if e == 0 {
                    cell.set_char('·').set_style(look.dim());
                } else {
                    cell.set_char(LEFT[e]).set_style(lit);
                }
            }
        }
    }
}

/// A scrolling graph of `data` (0..1 after `scale`), newest on the right. `down`: it hangs from
/// the top instead of standing on the bottom.
fn graph(buf: &mut Buffer, look: &Look, sc: &Scheme, area: Rect, data: &VecDeque<f32>, scale: f32, down: bool) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let h = area.height as usize;
    let per_cell = if look.s.graph == Graph::Braille { 2 } else { 1 };
    let steps = if look.s.graph == Graph::Braille { 4 } else if down { 2 } else { 8 };
    let total = h * steps;
    let cols = area.width as usize * per_cell;
    // value of dot column c (0 leftmost), or None before the history starts
    let n = data.len();
    let val = |c: usize| -> Option<usize> {
        let back = cols - 1 - c;
        let v = *data.get(n.checked_sub(1 + back)?)?;
        let v = (v / scale).clamp(0.0, 1.0);
        // a sliver for anything above zero, so activity is never invisible
        Some(if v > 0.004 { ((v * total as f32).round() as usize).max(1) } else { 0 })
    };
    for cx in 0..area.width as usize {
        for row in 0..h {
            // `row` counts from the graph's base: the bottom, or the top when it hangs
            let y = if down { area.y as usize + row } else { area.bottom() as usize - 1 - row };
            let base = row * steps;
            let ch = if look.s.graph == Graph::Braille {
                const BIT: [[u8; 2]; 4] = [[0x40, 0x80], [0x04, 0x20], [0x02, 0x10], [0x01, 0x08]];
                let mut bits = 0u8;
                for dx in 0..2 {
                    let Some(v) = val(cx * 2 + dx) else { continue };
                    for d in 0..4 {
                        if v > base + d {
                            // dots fill from the base; flipped when hanging
                            let dy = if down { 3 - d } else { d };
                            bits |= BIT[dy][dx];
                        }
                    }
                }
                if bits == 0 {
                    continue;
                }
                char::from_u32(0x2800 + bits as u32).unwrap()
            } else {
                let Some(v) = val(cx) else { continue };
                let e = v.saturating_sub(base).min(steps);
                if e == 0 {
                    continue;
                }
                if down { ['▀', '█'][e - 1] } else { LOWER[e] }
            };
            let level = (row as f32 + 0.5) / h as f32;
            buf[(area.x + cx as u16, y as u16)].set_char(ch).set_style(look.level(sc, level, cx as f32 / area.width as f32));
        }
    }
}

fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, s: &str, st: Style) -> u16 {
    if y >= area.bottom() || x >= area.right() {
        return x;
    }
    let max = (area.right() - x) as usize;
    let text: String = s.chars().take(max).collect();
    buf.set_string(x, y, &text, st);
    x + text.chars().count() as u16
}

fn pct(v: f32) -> String {
    format!("{:>3.0}%", (v * 100.0).clamp(0.0, 999.0))
}

fn temp(s: &Settings, c: f32) -> String {
    if s.fahrenheit { format!("{:.0}°F", c * 9.0 / 5.0 + 32.0) } else { format!("{c:.0}°C") }
}

// ---------------------------------------------------------------------------------------------
// boxes

fn draw_cpu(f: &mut Frame, app: &App, look: &Look, area: Rect) {
    let sc = look.s.scheme_for(BoxName::Cpu);
    let c = &app.cpu;
    let mut info: Vec<Span> = vec![];
    let mut add = |s: String, st: Style| {
        if !info.is_empty() {
            info.push(Span::styled(" · ", look.dim()));
        }
        info.push(Span::styled(s, st));
    };
    if let Some(g) = c.freq_ghz {
        add(format!("{g:.1} GHz"), look.text());
    }
    if let Some(t) = c.temp {
        add(temp(look.s, t), look.level(sc, ((t - 35.0) / 60.0).clamp(0.0, 1.0), 0.5));
    }
    add(format!("load {:.2} {:.2} {:.2}", c.load[0], c.load[1], c.load[2]), look.text());
    add(format!("up {}", sys::duration(c.uptime)), look.text());
    let b = &app.battery;
    if b.present {
        let arrow = if b.charging { "▲" } else if b.full { "" } else { "▼" };
        let mut s = format!("bat {:.0}%{arrow}", b.level * 100.0);
        if let Some(h) = b.hours {
            s += &format!(" {}", sys::duration(h as f64 * 3600.0));
        }
        if let Some(w) = b.watts.filter(|_| !b.full) {
            s += &format!(" {w:.1}W");
        }
        add(s, look.level(sc, b.level, b.level));
    }
    info.insert(0, Span::raw(" "));
    info.push(Span::raw(" "));
    let head = title(look, sc, "cpu", vec![Span::styled(pct(c.total).trim().to_string(), look.level(sc, c.total, 0.5))]);
    let name = Line::from(Span::styled(format!(" {} ", c.name), look.dim()));
    let inner = frame(f, look, sc, area, head, Some(name), Some(Line::from(info)));
    if inner.width < 4 || inner.height == 0 {
        return;
    }
    let buf = f.buffer_mut();
    // the cores, in columns on the right: "C11 ■■■■■ 45%"
    let n = c.cores.len();
    let rows = inner.height as usize;
    let label_w = format!("C{}", n.saturating_sub(1)).len() as u16;
    let mut panel = 0;
    let mut layout = None;
    if look.s.per_core && n > 0 {
        let cols = n.div_ceil(rows);
        for mw in [10u16, 8, 6, 4] {
            let entry = label_w + 1 + mw + 5;
            let w = cols as u16 * (entry + 1);
            if w + 20 <= inner.width {
                panel = w;
                layout = Some((cols, mw, entry));
                break;
            }
        }
    }
    let g = Rect { width: inner.width - panel, ..inner };
    graph(buf, look, sc, g, &app.cpu_hist.0, 1.0, false);
    if let Some((cols, mw, entry)) = layout {
        let per_col = n.div_ceil(cols);
        let x0 = inner.right() - panel + 1;
        for (i, &v) in c.cores.iter().enumerate() {
            let (col, row) = (i / per_col, i % per_col);
            let x = x0 + col as u16 * (entry + 1);
            let y = inner.y + row as u16;
            let lx = put(buf, inner, x, y, &format!("{:<w$}", format!("C{i}"), w = label_w as usize), look.dim());
            meter(buf, look, sc, lx + 1, y, mw, v);
            put(buf, inner, lx + 1 + mw, y, &pct(v), look.value(sc, v));
        }
    }
}

fn draw_mem(f: &mut Frame, app: &App, look: &Look, area: Rect) {
    let sc = look.s.scheme_for(BoxName::Mem);
    let m = &app.mem;
    let used = if m.total > 0 { m.used as f32 / m.total as f32 } else { 0.0 };
    let head = title(look, sc, "mem", vec![Span::styled(sys::bytes(m.total as f64), look.dim())]);
    let inner = frame(f, look, sc, area, head, None, None);
    if inner.width < 12 || inner.height == 0 {
        return;
    }
    let total = m.total.max(1) as f32;
    let mut lines = vec![("used", m.used, used), ("avail", m.available, m.available as f32 / total), ("cache", m.cached, m.cached as f32 / total)];
    if m.swap_total > 0 {
        lines.push(("swap", m.swap_used, m.swap_used as f32 / m.swap_total as f32));
    }
    let buf = f.buffer_mut();
    // "used  ■■■■■■■  7.2G 45%"
    let mw = inner.width.saturating_sub(6 + 12);
    for (i, (name, b, frac)) in lines.iter().enumerate().take(inner.height as usize) {
        let y = inner.y + i as u16;
        put(buf, inner, inner.x, y, name, look.text());
        if mw >= 3 {
            meter(buf, look, sc, inner.x + 6, y, mw, *frac);
        }
        let x = inner.x + 6 + if mw >= 3 { mw } else { 0 };
        let x = put(buf, inner, x, y, &format!("{:>7}", sys::bytes(*b as f64)), look.text());
        put(buf, inner, x, y, &pct(*frac), look.value(sc, *frac));
    }
    let used_rows = lines.len() as u16;
    if inner.height > used_rows + 1 {
        let g = Rect { y: inner.y + used_rows + 1, height: inner.height - used_rows - 1, ..inner };
        graph(buf, look, sc, g, &app.mem_hist.0, 1.0, false);
    }
}

fn draw_disks(f: &mut Frame, app: &App, look: &Look, area: Rect) {
    let sc = look.s.scheme_for(BoxName::Disk);
    let (r, w) = app.disks.list.iter().fold((0.0, 0.0), |(r, w), d| (r + d.read, w + d.write));
    let io = Span::styled(format!("r {}/s  w {}/s", sys::bytes(r), sys::bytes(w)), look.dim());
    let head = title(look, sc, "disk", vec![]);
    let inner = frame(f, look, sc, area, head, Some(Line::from(vec![io, Span::raw(" ")])), None);
    if inner.width < 12 || inner.height == 0 {
        return;
    }
    let buf = f.buffer_mut();
    let two = inner.height as usize >= app.disks.list.len() * 2;
    let name_w = 10u16.min(inner.width / 3);
    let mw = inner.width.saturating_sub(name_w + 1 + 17);
    let mut y = inner.y;
    for d in &app.disks.list {
        if y >= inner.bottom() {
            break;
        }
        let frac = d.used as f32 / d.total.max(1) as f32;
        let mut name: String = d.mount.clone();
        if name.chars().count() > name_w as usize {
            name = format!("…{}", name.chars().rev().take(name_w as usize - 1).collect::<Vec<_>>().into_iter().rev().collect::<String>());
        }
        put(buf, inner, inner.x, y, &name, look.text());
        let x = inner.x + name_w + 1;
        if mw >= 3 {
            meter(buf, look, sc, x, y, mw, frac);
        }
        let x = x + if mw >= 3 { mw } else { 0 };
        let x = put(buf, inner, x, y, &pct(frac), look.value(sc, frac));
        put(buf, inner, x, y, &format!(" {:>5}/{:<5}", sys::bytes(d.used as f64), sys::bytes(d.total as f64)), look.dim());
        y += 1;
        if two && y < inner.bottom() {
            put(buf, inner, inner.x + 1, y, &format!("{} · r {}/s  w {}/s", d.fs, sys::bytes(d.read), sys::bytes(d.write)), look.dim());
            y += 1;
        }
    }
}

fn draw_net(f: &mut Frame, app: &App, look: &Look, area: Rect) {
    let sc = look.s.scheme_for(BoxName::Net);
    let n = &app.net;
    let iface = if n.iface.is_empty() { "no network".to_string() } else { n.iface.clone() };
    let head = title(look, sc, "net", vec![Span::styled(iface, look.dim())]);
    let inner = frame(f, look, sc, area, head, None, None);
    if inner.width < 10 || inner.height < 2 {
        return;
    }
    // each direction scales to its own busiest moment on screen, at least 10 KiB/s
    let cols = inner.width as usize * if look.s.graph == Graph::Braille { 2 } else { 1 };
    let peak = |h: &VecDeque<f32>| h.iter().rev().take(cols).cloned().fold(10240.0f32, f32::max);
    let (rx_max, tx_max) = (peak(&app.rx_hist.0), peak(&app.tx_hist.0));
    let buf = f.buffer_mut();
    let down = format!("▼ {}/s", sys::bytes(n.rx));
    let up = format!("▲ {}/s", sys::bytes(n.tx));
    if inner.height >= 4 {
        let gh = inner.height - 2;
        let top = Rect { y: inner.y + 1, height: gh.div_ceil(2), ..inner };
        let bottom = Rect { y: top.bottom(), height: gh / 2, ..inner };
        graph(buf, look, sc, top, &app.rx_hist.0, rx_max, false);
        graph(buf, look, sc, bottom, &app.tx_hist.0, tx_max, true);
    }
    // labels on top of the graphs: rates on the left, totals and scale on the right
    let x = put(buf, inner, inner.x, inner.y, &down, look.title(sc));
    put(buf, inner, x + 1, inner.y, &format!("total {}", sys::bytes(n.rx_total as f64)), look.dim());
    let scale = format!("{}/s", sys::bytes(rx_max as f64));
    put(buf, inner, inner.right().saturating_sub(scale.len() as u16), inner.y, &scale, look.dim());
    let yb = inner.bottom() - 1;
    let x = put(buf, inner, inner.x, yb, &up, look.title(sc));
    put(buf, inner, x + 1, yb, &format!("total {}", sys::bytes(n.tx_total as f64)), look.dim());
    let scale = format!("{}/s", sys::bytes(tx_max as f64));
    put(buf, inner, inner.right().saturating_sub(scale.len() as u16), yb, &scale, look.dim());
}

fn state_name(c: char) -> &'static str {
    match c {
        'R' => "running",
        'S' => "sleeping",
        'D' => "waiting on disk",
        'Z' => "zombie",
        'T' => "stopped",
        't' => "traced",
        'I' => "idle",
        'X' => "dead",
        _ => "?",
    }
}

fn draw_procs(f: &mut Frame, app: &App, look: &Look, area: Rect) {
    let s = look.s;
    let sc = &s.scheme;
    let arrow = if s.reverse { "▲" } else { "▼" };
    let mut right = vec![Span::styled(format!("{} {arrow}", s.sort.name()), look.text())];
    if s.tree {
        right.push(Span::styled(" · tree", look.text()));
    }
    if !app.filter.is_empty() || app.mode == crate::app::Mode::Filter {
        right.push(Span::styled(format!(" · /{}", app.filter), look.title(sc)));
    }
    if app.paused {
        right.push(Span::styled(" · paused", look.title(sc)));
    }
    right.push(Span::raw(" "));
    let head = title(look, sc, "proc", vec![Span::styled(app.rows.len().to_string(), look.dim())]);
    let inner = frame(f, look, sc, area, head, Some(Line::from(right)), None);
    if inner.width < 20 || inner.height < 2 {
        return;
    }
    let buf = f.buffer_mut();
    // the details of the selected process take the bottom lines
    let detail_h: u16 = if app.detail && inner.height >= 10 { 4 } else { 0 };
    let list = Rect { height: inner.height - detail_h, ..inner };

    // columns: pid user thr cpu% mem mem% time command; narrow windows drop some
    let w = list.width;
    let wide = w >= 100;
    let show_user = w >= 60;
    let show_thr = w >= 72;
    let show_time = w >= 86;
    let mini = if wide { 6u16 } else { 0 };
    let mut header = vec![("PID", 7usize, true)];
    if show_user {
        header.push(("USER", 9, false));
    }
    if show_thr {
        header.push(("THR", 4, true));
    }
    header.push(("CPU%", 6 + mini as usize, true));
    header.push(("MEM", 6, true));
    header.push(("MEM%", 6, true));
    if show_time {
        header.push(("TIME", 8, true));
    }
    let mut x = list.x;
    for (name, width, num) in &header {
        let txt = if *num { format!("{name:>width$}") } else { format!("{name:<width$}") };
        x = put(buf, list, x, list.y, &txt, look.title(sc)) + 1;
    }
    put(buf, list, x, list.y, "COMMAND", look.title(sc));

    let rows_h = list.height.saturating_sub(1) as usize;
    app.page.set(rows_h);
    // keep the selection in view, a few lines from the edge where possible
    let mut scroll = app.scroll.get();
    let margin = 2.min(rows_h / 4);
    if app.sel_idx < scroll + margin {
        scroll = app.sel_idx.saturating_sub(margin);
    } else if app.sel_idx + margin >= scroll + rows_h {
        scroll = app.sel_idx + margin + 1 - rows_h.max(1);
    }
    scroll = scroll.min(app.rows.len().saturating_sub(rows_h));
    app.scroll.set(scroll);

    let total_mem = app.mem.total.max(1) as f32;
    let sel_bg = match s.color_mode {
        ColorMode::Term => None,
        _ => Some(look.fg(look.rgb(sc, 0.5, 0.5).scale(0.35))),
    };
    for (k, row) in app.rows.iter().enumerate().skip(scroll).take(rows_h) {
        let p = &app.procs.list[row.idx];
        let y = list.y + 1 + (k - scroll) as u16;
        let selected = k == app.sel_idx;
        let base = if selected {
            match sel_bg {
                Some(bg) => Style::new().bg(bg),
                None => Style::new().add_modifier(Modifier::REVERSED),
            }
        } else {
            look.text()
        };
        if selected {
            buf.set_style(Rect { y, height: 1, ..list }, base);
        }
        let dim = if selected { base } else { look.dim() };
        let cpu = app.proc_cpu(p);
        let memf = p.mem as f32 / total_mem;
        let colored = |v: f32| if selected { base.add_modifier(Modifier::BOLD) } else { look.value(sc, v) };
        let mut x = list.x;
        for (name, width, _) in &header {
            let (txt, st) = match *name {
                "PID" => (format!("{:>width$}", p.pid), dim),
                "USER" => (format!("{:<width$}", p.user.chars().take(*width).collect::<String>()), base),
                "THR" => (format!("{:>width$}", p.threads), dim),
                "CPU%" => {
                    if mini > 0 {
                        meter(buf, look, sc, x, y, mini - 1, cpu);
                        if selected {
                            // keep the selection bar unbroken under the meter's empty cells
                            for i in 0..mini - 1 {
                                let c = &mut buf[(x + i, y)];
                                if c.symbol() == "■" && c.fg == Color::DarkGray {
                                    c.set_bg(sel_bg.unwrap_or(Color::Reset));
                                }
                            }
                        }
                        x += mini;
                    }
                    (format!("{:>6.1}", cpu * 100.0), colored(cpu.min(1.0)))
                }
                "MEM" => (format!("{:>width$}", sys::bytes(p.mem as f64)), base),
                "MEM%" => (format!("{:>6.1}", memf * 100.0), colored((memf * 4.0).min(1.0))),
                "TIME" => (format!("{:>width$}", sys::duration(p.time)), dim),
                _ => (String::new(), base),
            };
            x = put(buf, list, x, y, &txt, st) + 1;
        }
        // the command: tree branches, the name bright, its arguments dim
        let x = put(buf, list, x, y, &row.prefix, look.border(sc).patch(if selected { base } else { Style::new() }));
        let (prog, args) = p.cmd.split_once(' ').unwrap_or((&p.cmd, ""));
        // the kernel cuts names at 15 characters; the command line has the whole one
        let prog = prog.rsplit('/').next().unwrap_or(prog);
        let name = if !p.kthread && prog.starts_with(&p.name) { prog } else { &p.name };
        let x = put(buf, list, x, y, name, base.add_modifier(Modifier::BOLD));
        if !args.is_empty() && !p.kthread {
            put(buf, list, x + 1, y, args, dim);
        }
    }
    if app.rows.is_empty() {
        let msg = if app.filter.is_empty() { "no processes".into() } else { format!("nothing matches /{}", app.filter) };
        put(buf, list, list.x + 1, list.y + 2, &msg, look.dim());
    }

    if detail_h > 0 {
        let d = Rect { y: list.bottom(), height: detail_h, ..inner };
        for x in d.x..d.right() {
            buf[(x, d.y)].set_char('─').set_style(look.border(sc));
        }
        if let Some(p) = app.selected_proc() {
            let age = (app.cpu.uptime - p.start).max(0.0);
            let l1 = format!(
                "{} ({})  user {}  parent {}  {}  {} threads",
                p.name,
                p.pid,
                p.user,
                p.ppid,
                state_name(p.state),
                p.threads
            );
            let l2 = format!(
                "cpu {:.1}%  mem {} ({:.1}%)  cpu time {}  started {} ago",
                app.proc_cpu(p) * 100.0,
                sys::bytes(p.mem as f64),
                p.mem as f32 / total_mem * 100.0,
                sys::duration(p.time),
                sys::duration(age)
            );
            put(buf, d, d.x, d.y + 1, &l1, look.title(sc));
            put(buf, d, d.x, d.y + 2, &l2, look.text());
            put(buf, d, d.x, d.y + 3, &p.cmd, look.dim());
        }
    }
}

const HELP: &[(&str, &str)] = &[
    ("j k  ↓ ↑", "move through processes"),
    ("gg  G", "first / last"),
    ("^d ^u  ^f ^b", "half a page / a page down, up"),
    ("Enter", "details of the selected process"),
    ("/", "filter by name, command, user or pid (Esc clears)"),
    ("x  X", "send TERM / KILL to it (asks first)"),
    ("s  S", "next / previous sort: cpu, mem, pid, name, user, threads, time"),
    ("r", "reverse the sort"),
    ("t", "tree view"),
    ("K", "kernel threads shown / hidden"),
    ("1 … 5", "show / hide cpu, mem, disk, net, proc"),
    ("e", "per-core meters"),
    ("c  C", "next / previous color"),
    ("v", "graphs: braille / blocks"),
    ("M", "meters: squares, blocks, line"),
    ("b", "borders: rounded, plain, thick, double, none"),
    ("m", "color mode: truecolor, 256, term (your theme's colors)"),
    ("+  -", "update faster / slower"),
    ("Space  p", "pause"),
    (":", ":set color=fire  :kill HUP  :sort mem  :w saves  :q quits"),
    ("?", "this help"),
    ("q  Esc", "quit"),
];

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = HELP
        .iter()
        .map(|(k, d)| {
            Line::from(vec![
                Span::styled(format!(" {k:<13}"), Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                Span::raw(*d),
            ])
        })
        .collect();
    lines.push(Line::raw(""));
    let mut row = String::new();
    for word in app.settings.summary().split(' ') {
        if !row.is_empty() && row.len() + word.len() > 70 {
            lines.push(Line::styled(format!(" {row}"), Style::new().fg(Color::DarkGray)));
            row.clear();
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(word);
    }
    if !row.is_empty() {
        lines.push(Line::styled(format!(" {row}"), Style::new().fg(Color::DarkGray)));
    }
    lines.push(Line::styled(" any key closes this", Style::new().fg(Color::DarkGray)));
    let w = lines.iter().map(|l| l.width() as u16).max().unwrap_or(0).saturating_add(4).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" vtop ")
        .style(Style::new().fg(Color::White).bg(Color::Black));
    f.render_widget(Paragraph::new(lines).block(block), r);
}

/// A little graph of a color, for `vtop --list`.
pub fn swatch(scheme: &Scheme) -> String {
    const H: [f32; 10] = [0.2, 0.35, 0.3, 0.55, 0.8, 1.0, 0.7, 0.45, 0.6, 0.3];
    let mut out = String::new();
    for (i, &h) in H.iter().enumerate() {
        let fx = i as f32 / 9.0;
        let c = scheme.at(fx, 1.0 - h, 1.5, 40.0);
        out += &format!("\x1b[38;2;{};{};{}m{}", c.0, c.1, c.2, LOWER[(h * 8.0).round() as usize]);
    }
    out + "\x1b[0m"
}
