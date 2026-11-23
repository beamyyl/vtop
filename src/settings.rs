//! Options: the same `name=value` words on the command line (`--color=pink`), in vtoprc
//! (`set color=pink`) and at the `:` prompt (`:set color=pink`).

use std::path::PathBuf;

use crate::color::{self, ColorMode, Rgb, Scheme};

/// enums named by a word: `name()`, `parse()`, `step()`
macro_rules! words {
    ($t:ident { $($v:ident = $s:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $t { $($v),+ }
        impl $t {
            pub const ALL: &[$t] = &[$($t::$v),+];
            pub const NAMES: &[&str] = &[$($s),+];
            pub fn name(self) -> &'static str {
                match self { $($t::$v => $s),+ }
            }
            pub fn parse(s: &str) -> Option<$t> {
                Self::ALL.iter().copied().find(|x| x.name() == s)
            }
            #[allow(dead_code)]
            pub fn step(self, back: bool) -> $t {
                let n = Self::ALL.len();
                let i = Self::ALL.iter().position(|&x| x == self).unwrap();
                Self::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
            }
        }
    };
}

words!(Sort {
    Cpu = "cpu",
    Mem = "mem",
    Pid = "pid",
    Name = "name",
    User = "user",
    Threads = "threads",
    Time = "time",
});

words!(Graph {
    Braille = "braille",
    Blocks = "blocks",
});

words!(Meter {
    Squares = "squares",
    Blocks = "blocks",
    Line = "line",
});

words!(Border {
    Rounded = "rounded",
    Plain = "plain",
    Thick = "thick",
    Double = "double",
    None = "none",
});

words!(BoxName {
    Cpu = "cpu",
    Mem = "mem",
    Disk = "disk",
    Net = "net",
    Proc = "proc",
});

/// a color option: a scheme, or "auto" (follow `color`)
#[derive(Clone)]
pub struct BoxColor {
    pub name: String,
    pub scheme: Option<Scheme>,
}

impl BoxColor {
    fn auto() -> BoxColor {
        BoxColor { name: "auto".into(), scheme: None }
    }
}

pub struct Settings {
    /// milliseconds between updates
    pub interval: u32,
    pub color_name: String,
    pub scheme: Scheme,
    pub cpu_color: BoxColor,
    pub mem_color: BoxColor,
    pub net_color: BoxColor,
    pub disk_color: BoxColor,
    pub border_color: Option<Rgb>,
    pub color_mode: ColorMode,
    pub background: Option<Rgb>,
    pub hue_speed: f32,
    pub graph: Graph,
    pub meter: Meter,
    pub border: Border,
    /// which boxes show, in no particular order
    pub boxes: Vec<BoxName>,
    /// how much of the height the cpu box takes
    pub cpu_height: f32,
    pub per_core: bool,
    pub sort: Sort,
    pub reverse: bool,
    pub tree: bool,
    pub kthreads: bool,
    /// a process's cpu as a share of one core (top's way), or of the whole machine
    pub per_core_pct: bool,
    pub iface: String,
    pub fahrenheit: bool,
    pub status: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interval: 1000,
            color_name: "vaporwave".into(),
            scheme: Scheme::parse("vaporwave").unwrap(),
            cpu_color: BoxColor::auto(),
            mem_color: BoxColor::auto(),
            net_color: BoxColor::auto(),
            disk_color: BoxColor::auto(),
            border_color: None,
            color_mode: ColorMode::detect(),
            background: None,
            hue_speed: 20.0,
            graph: Graph::Braille,
            meter: Meter::Squares,
            border: Border::Rounded,
            boxes: BoxName::ALL.to_vec(),
            cpu_height: 0.33,
            per_core: true,
            sort: Sort::Cpu,
            reverse: false,
            tree: false,
            kthreads: false,
            per_core_pct: true,
            iface: "auto".into(),
            fahrenheit: false,
            status: true,
        }
    }
}

/// option names, for Tab at the prompt and the help
pub const OPTIONS: &[&str] = &[
    "interval", "color", "cpucolor", "memcolor", "netcolor", "diskcolor", "bordercolor", "colormode", "bg", "huespeed",
    "graph", "meter", "border", "boxes", "cpuheight", "percore", "sort", "reverse", "tree", "kthreads", "cpupercent",
    "iface", "temp", "status",
];

const FLAGS: &[&str] = &["percore", "reverse", "tree", "kthreads", "status"];

pub fn config_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("vtop").join("vtoprc")
}

fn num<T: std::str::FromStr>(v: &str, what: &str) -> Result<T, String> {
    v.trim().parse().map_err(|_| format!("{what}: not a number: {v}"))
}

fn one_of<T>(v: &str, what: &str, parse: fn(&str) -> Option<T>, names: &[&str]) -> Result<T, String> {
    parse(v).ok_or_else(|| format!("{what}: {}, not {v}", names.join(", ")))
}

fn box_color(v: &str, what: &str) -> Result<BoxColor, String> {
    if v == "auto" {
        return Ok(BoxColor::auto());
    }
    let scheme = Scheme::parse(v).ok_or_else(|| format!("{what}: auto, a name (vtop --list), #rrggbb or #top:#bottom, not {v}"))?;
    Ok(BoxColor { name: v.to_ascii_lowercase(), scheme: Some(scheme) })
}

impl Settings {
    /// One option: `name=value`, `name` (on), `noname` (off), `name!` (toggle).
    pub fn set(&mut self, word: &str) -> Result<(), String> {
        let (key, val) = match word.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (word.trim(), None),
        };
        let flag = |k: &str| -> Option<(&'static str, Option<bool>)> {
            FLAGS.iter().find_map(|&name| {
                if k == name {
                    Some((name, Some(true)))
                } else if k.strip_prefix("no") == Some(name) {
                    Some((name, Some(false)))
                } else if k.strip_suffix('!') == Some(name) || k.strip_prefix("inv") == Some(name) {
                    Some((name, None))
                } else {
                    None
                }
            })
        };
        let Some(v) = val else {
            if let Some((name, on)) = flag(key) {
                let slot = match name {
                    "percore" => &mut self.per_core,
                    "reverse" => &mut self.reverse,
                    "tree" => &mut self.tree,
                    "kthreads" => &mut self.kthreads,
                    _ => &mut self.status,
                };
                *slot = on.unwrap_or(!*slot);
                return Ok(());
            }
            return match key {
                "" => Ok(()),
                _ if OPTIONS.contains(&key) => Err(format!("{key} needs a value: {key}=...")),
                _ => Err(format!("unknown option: {key}")),
            };
        };
        match key {
            "interval" => self.interval = num::<u32>(v, key)?.clamp(100, 60000),
            "color" | "colour" => {
                self.scheme = Scheme::parse(v)
                    .ok_or_else(|| format!("color: a name (vtop --list), #rrggbb or a gradient #top:#bottom, not {v}"))?;
                self.color_name = v.to_ascii_lowercase();
            }
            "cpucolor" => self.cpu_color = box_color(v, key)?,
            "memcolor" => self.mem_color = box_color(v, key)?,
            "netcolor" => self.net_color = box_color(v, key)?,
            "diskcolor" => self.disk_color = box_color(v, key)?,
            "bordercolor" => {
                self.border_color = match v {
                    "auto" | "" => None,
                    _ => Some(Rgb::parse(v).ok_or(format!("bordercolor: #rrggbb or auto, not {v}"))?),
                }
            }
            "colormode" => self.color_mode = ColorMode::parse(v).ok_or("colormode: truecolor, 256 or term")?,
            "bg" | "background" => {
                self.background = match v {
                    "none" | "transparent" | "" => None,
                    _ => Some(Rgb::parse(v).ok_or(format!("bg: #rrggbb or none, not {v}"))?),
                }
            }
            "huespeed" => self.hue_speed = num(v, key)?,
            "graph" => self.graph = one_of(v, key, Graph::parse, Graph::NAMES)?,
            "meter" => self.meter = one_of(v, key, Meter::parse, Meter::NAMES)?,
            "border" => self.border = one_of(v, key, Border::parse, Border::NAMES)?,
            "boxes" => {
                let mut boxes = vec![];
                for b in v.split(',').map(str::trim).filter(|b| !b.is_empty()) {
                    let b = one_of(b, key, BoxName::parse, BoxName::NAMES)?;
                    if !boxes.contains(&b) {
                        boxes.push(b);
                    }
                }
                self.boxes = boxes;
            }
            "cpuheight" => self.cpu_height = num::<f32>(v, key)?.clamp(0.1, 0.9),
            "sort" => self.sort = one_of(v, key, Sort::parse, Sort::NAMES)?,
            "cpupercent" => {
                self.per_core_pct = match v {
                    "core" => true,
                    "all" => false,
                    _ => return Err("cpupercent: core (100% is one core) or all (100% is every core)".into()),
                }
            }
            "iface" | "interface" => self.iface = v.to_string(),
            "temp" => {
                self.fahrenheit = match v {
                    "c" | "celsius" => false,
                    "f" | "fahrenheit" => true,
                    _ => return Err("temp: c or f".into()),
                }
            }
            _ if flag(key).is_some() => return Err(format!("{key} is on/off: {key} or no{key}")),
            _ => return Err(format!("unknown option: {key}")),
        }
        Ok(())
    }

    pub fn shows(&self, b: BoxName) -> bool {
        self.boxes.contains(&b)
    }

    pub fn toggle_box(&mut self, b: BoxName) {
        if self.shows(b) {
            self.boxes.retain(|&x| x != b);
        } else {
            self.boxes.push(b);
        }
    }

    /// a box's colors: its own, or the main one
    pub fn scheme_for(&self, b: BoxName) -> &Scheme {
        let c = match b {
            BoxName::Cpu => &self.cpu_color,
            BoxName::Mem => &self.mem_color,
            BoxName::Net => &self.net_color,
            BoxName::Disk => &self.disk_color,
            BoxName::Proc => return &self.scheme,
        };
        c.scheme.as_ref().unwrap_or(&self.scheme)
    }

    fn boxes_word(&self) -> String {
        // in a fixed order, so the file doesn't change with the order they were toggled in
        let v: Vec<&str> = BoxName::ALL.iter().filter(|b| self.shows(**b)).map(|b| b.name()).collect();
        v.join(",")
    }

    /// vtoprc with every option, commented, set to the current values: what `:w` and
    /// `vtop --write-config` write, and `vtop --print-config` prints.
    pub fn to_rc(&self) -> String {
        let onoff = |b: bool, name: &str| if b { name.to_string() } else { format!("no{name}") };
        let colormode = if self.color_mode == ColorMode::detect() {
            format!("\" set colormode={}", self.color_mode.name())
        } else {
            format!("set colormode={}", self.color_mode.name())
        };
        let colors: Vec<&str> = color::PRESETS.iter().map(|(n, _)| *n).collect();
        format!(
            r#"" vtoprc: options for vtop, run at startup. :w inside vtop writes this file with what you
" see on screen; vtop --print-config shows it. Lines starting with " or # are comments.
" On/off options: `set name` is on, `set noname` off. Command-line options override this file.

" --- update ------------------------------------------------------------------------------------

" milliseconds between updates (100 to 60000)
set interval={interval}

" --- color -------------------------------------------------------------------------------------

" a name: {colors}
" or #rrggbb, or a top-to-bottom gradient #top:#bottom (set color=#ff00aa:#00ffee).
" Graphs go from the bottom color (low) to the top color (high), and so do meters, left to right
set color={color}
" a box's own color, or auto (the one above)
set cpucolor={cpucolor}
set memcolor={memcolor}
set netcolor={netcolor}
set diskcolor={diskcolor}
" the boxes' borders: #rrggbb, or auto (a dim shade of the color)
set bordercolor={bordercolor}
" how fast rainbow and cycle go round, in degrees per second
set huespeed={huespeed}
" truecolor, 256, or term: only your terminal's 16 colors, so vtop follows your theme
" (pywal, wallust...). Unset: detected from $COLORTERM
{colormode}
" fill the background with #rrggbb; none keeps your terminal's (transparent) background
set bg={bg}

" --- layout ------------------------------------------------------------------------------------

" which boxes show: any of cpu,mem,disk,net,proc
set boxes={boxes}
" how much of the height the cpu box takes, 0.1 to 0.9
set cpuheight={cpuheight}
" a meter for every core in the cpu box
set {percore}
" graphs: braille (fine dots) or blocks
set graph={graph}
" meters: squares, blocks or line
set meter={meter}
" borders: rounded, plain, thick, double or none
set border={border}

" --- processes ---------------------------------------------------------------------------------

" sort by cpu, mem, pid, name, user, threads or time
set sort={sort}
" smallest first
set {reverse}
" children under their parents
set {tree}
" show kernel threads
set {kthreads}
" a process's cpu: core (100% is one core, like top) or all (100% is the whole machine)
set cpupercent={cpupercent}

" --- other -------------------------------------------------------------------------------------

" the network interface to watch, or auto (the one the internet goes through)
set iface={iface}
" temperatures in c or f
set temp={temp}
" show what a key changed, in the corner
set {status}
"#,
            interval = self.interval,
            colors = colors.join(", "),
            color = self.color_name,
            cpucolor = self.cpu_color.name,
            memcolor = self.mem_color.name,
            netcolor = self.net_color.name,
            diskcolor = self.disk_color.name,
            bordercolor = self.border_color.map(Rgb::hex).unwrap_or("auto".into()),
            huespeed = self.hue_speed,
            bg = self.background.map(Rgb::hex).unwrap_or("none".into()),
            boxes = self.boxes_word(),
            cpuheight = self.cpu_height,
            percore = onoff(self.per_core, "percore"),
            graph = self.graph.name(),
            meter = self.meter.name(),
            border = self.border.name(),
            sort = self.sort.name(),
            reverse = onoff(self.reverse, "reverse"),
            tree = onoff(self.tree, "tree"),
            kthreads = onoff(self.kthreads, "kthreads"),
            cpupercent = if self.per_core_pct { "core" } else { "all" },
            iface = self.iface,
            temp = if self.fahrenheit { "f" } else { "c" },
            status = onoff(self.status, "status"),
        )
    }

    /// `:set` with no arguments
    pub fn summary(&self) -> String {
        format!(
            "color={} interval={} boxes={} sort={}{}{} graph={} meter={} border={}",
            self.color_name,
            self.interval,
            self.boxes_word(),
            self.sort.name(),
            if self.reverse { " reverse" } else { "" },
            if self.tree { " tree" } else { "" },
            self.graph.name(),
            self.meter.name(),
            self.border.name(),
        )
    }

    /// `c` / `C`: the next or previous color preset
    pub fn step_color(&mut self, back: bool) {
        let n = color::PRESETS.len();
        let i = color::PRESETS.iter().position(|(name, _)| *name == self.color_name);
        let j = match (i, back) {
            (None, _) => 0,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        let _ = self.set(&format!("color={}", color::PRESETS[j].0));
    }

    /// vtoprc: `set a=1 b=2` lines, `"` or `#` comments. Returns the errors, with line numbers.
    pub fn load_rc(&mut self) -> Vec<String> {
        let Ok(rc) = std::fs::read_to_string(config_file()) else { return vec![] };
        let mut errs = vec![];
        for (i, line) in rc.lines().enumerate() {
            let line = line.trim().trim_start_matches(':');
            if line.is_empty() || line.starts_with('"') || line.starts_with('#') {
                continue;
            }
            if let Err(e) = self.command_set(line) {
                errs.push(format!("vtoprc line {}: {e}", i + 1));
            }
        }
        errs
    }

    /// `set a=1 b=2`
    pub fn command_set(&mut self, line: &str) -> Result<(), String> {
        let rest = line
            .strip_prefix("set ")
            .or_else(|| line.strip_prefix("se "))
            .ok_or_else(|| format!("not a set line: {line}"))?;
        for word in rest.split_whitespace() {
            self.set(word)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let mut s = Settings::default();
        s.set("sort=mem").unwrap();
        assert_eq!(s.sort, Sort::Mem);
        assert!(s.set("sort=size").is_err());
        s.set("tree").unwrap();
        assert!(s.tree);
        s.set("tree!").unwrap();
        assert!(!s.tree);
        s.set("boxes=cpu,proc").unwrap();
        assert!(s.shows(BoxName::Proc) && !s.shows(BoxName::Mem));
        assert!(s.set("boxes=cpu,gpu").is_err());
        s.set("memcolor=fire").unwrap();
        assert!(matches!(s.scheme_for(BoxName::Mem), Scheme::Gradient(..)));
        assert!(s.set("netcolor=puce").is_err());
        s.set("interval=5").unwrap();
        assert_eq!(s.interval, 100);
        assert!(s.set("bogus=1").is_err());
        assert!(s.set("tree=3").is_err());
    }

    #[test]
    fn rc_round_trip() {
        let mut a = Settings::default();
        a.command_set("set color=sunset memcolor=ocean boxes=proc,cpu sort=name reverse tree border=double temp=f")
            .unwrap();
        let mut b = Settings::default();
        for line in a.to_rc().lines().filter(|l| l.starts_with("set ")) {
            b.command_set(line).unwrap();
        }
        assert_eq!(b.color_name, "sunset");
        assert_eq!(b.mem_color.name, "ocean");
        assert_eq!(b.boxes_word(), "cpu,proc");
        assert_eq!(b.sort, Sort::Name);
        assert!(b.reverse && b.tree && b.fahrenheit);
        assert_eq!(b.border, Border::Double);
    }

    #[test]
    fn template_has_everything() {
        let rc = Settings::default().to_rc();
        for opt in OPTIONS {
            let found = rc.contains(&format!("set {opt}="))
                || rc.contains(&format!("set {opt}\n"))
                || rc.contains(&format!("set no{opt}\n"));
            assert!(found, "{opt} is missing from the template");
        }
        let mut s = Settings::default();
        for line in rc.lines().filter_map(|l| l.strip_prefix("\" set ")) {
            s.command_set(&format!("set {line}")).unwrap();
        }
    }
}
