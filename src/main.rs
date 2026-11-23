mod app;
mod color;
mod settings;
mod sys;
mod ui;

use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::App;
use settings::Settings;

const USAGE: &str = "\
vtop - a system monitor for your terminal, with a transparent background

usage: vtop [options]

  -c, --color C        a name (vtop --list), #rrggbb, a gradient #top:#bottom,
                       rainbow, or cycle                                  [vaporwave]
  -d, --interval MS    milliseconds between updates                       [1000]
  -s, --sort KEY       cpu, mem, pid, name, user, threads or time         [cpu]
  -t, --tree           processes as a tree
  -f, --filter TEXT    only processes matching TEXT
  -l, --list           list the colors
  --print-config       print a vtoprc with every option, set as they are now
  --write-config       save that as ~/.config/vtop/vtoprc (if you don't have one yet);
                       other options on the line go in too: vtop -c fire --write-config
  --OPTION=VALUE       any option below, like in vtoprc; --noOPTION turns one off
  -h, --help           this help
  -V, --version        version

options (also :set at the : prompt, and `set` lines in ~/.config/vtop/vtoprc):
  interval=1000  color=...  cpucolor= memcolor= netcolor= diskcolor=auto|...
  bordercolor=auto|#rrggbb  colormode=truecolor|256|term  bg=none|#rrggbb  huespeed=20
  boxes=cpu,mem,disk,net,proc  cpuheight=0.33  percore  graph=braille|blocks
  meter=squares|blocks|line  border=rounded|plain|thick|double|none
  sort=cpu  reverse  tree  kthreads  cpupercent=core|all  iface=auto  temp=c|f  status

keys: j k move, gg G ends, Enter details, / filter, x X kill, s sort, r reverse, t tree,
      1-5 boxes, c color, v graph, M meter, b border, m color mode, + - speed,
      Space pause, : commands, :w saves, ? help, q quit";

fn main() -> anyhow::Result<()> {
    let mut settings = Settings::default();
    let rc_errors = settings.load_rc();
    let mut config_action: Option<&str> = None;
    let mut filter = String::new();

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| anyhow::anyhow!("{name} needs a value"));
        let res = match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("vtop {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-l" | "--list" => {
                println!("colors (c / C step through them; or #rrggbb, or a gradient #top:#bottom):");
                for (name, def) in color::PRESETS {
                    println!("  {}  {name:<10} {def}", ui::swatch(&color::Scheme::parse(def).unwrap()));
                }
                return Ok(());
            }
            "--print-config" => {
                config_action = Some("print");
                Ok(())
            }
            "--write-config" => {
                config_action = Some("write");
                Ok(())
            }
            "-c" | "--color" | "--colour" => settings.set(&format!("color={}", value(&a)?)),
            "-d" | "--delay" => settings.set(&format!("interval={}", value(&a)?)),
            "-s" => settings.set(&format!("sort={}", value(&a)?)),
            "-t" => settings.set("tree"),
            "-f" | "--filter" => {
                filter = value(&a)?;
                Ok(())
            }
            _ => match a.strip_prefix("--") {
                Some(opt) if opt.contains('=') || !settings::OPTIONS.contains(&opt) => settings.set(opt),
                Some(opt) if ["reverse", "tree", "kthreads", "percore", "status"].contains(&opt) => settings.set(opt),
                Some(opt) => settings.set(&format!("{opt}={}", value(&a)?)),
                None => Err(format!("unknown argument: {a} (vtop --help)")),
            },
        };
        res.map_err(anyhow::Error::msg)?;
    }

    match config_action {
        Some("print") => {
            print!("{}", settings.to_rc());
            return Ok(());
        }
        Some(_) => {
            let path = settings::config_file();
            if path.exists() {
                anyhow::bail!("{} already exists; :w inside vtop rewrites it, vtop --print-config shows it", path.display());
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, settings.to_rc())?;
            println!("wrote {}", path.display());
            return Ok(());
        }
        None => {}
    }

    let mut app = App::new(settings);
    app.filter = filter;
    app.rebuild_rows();
    if let Some(e) = rc_errors.first() {
        app.err(e.clone());
    }
    let mut terminal = ratatui::init();
    let res = run(&mut terminal, &mut app);
    ratatui::restore();
    res
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    loop {
        app.tick();
        terminal.draw(|f| ui::draw(f, app))?;
        // wake for the next update, a key, or (for rainbow / cycle and fading messages) soon
        let animated = matches!(app.settings.scheme, color::Scheme::Cycle | color::Scheme::Rainbow);
        let wait = app.until_update().min(Duration::from_millis(if animated { 100 } else { 500 }));
        if event::poll(wait)? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => app.on_key(k),
                _ => {}
            }
            // take any other keys waiting, so holding j doesn't lag behind
            while event::poll(Duration::ZERO)? {
                if let Event::Key(k) = event::read()?
                    && k.kind == KeyEventKind::Press
                {
                    app.on_key(k);
                }
                if app.quit {
                    break;
                }
            }
        }
        if app.quit {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod preview {
    /// `cargo test preview -- --ignored --nocapture`: draw the screen once, as text
    /// (VTOP_SET="..." for options, VTOP_SIZE=WxH, VTOP_DUMP=file for colors).
    #[test]
    #[ignore]
    fn screen() {
        let mut s = crate::settings::Settings::default();
        s.set("colormode=truecolor").unwrap();
        if let Ok(extra) = std::env::var("VTOP_SET") {
            s.command_set(&format!("set {extra}")).unwrap();
        }
        let (w, h) = std::env::var("VTOP_SIZE")
            .ok()
            .and_then(|v| {
                let (a, b) = v.split_once('x')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            })
            .unwrap_or((120u16, 36u16));
        let mut app = crate::app::App::new(s);
        // some history for the graphs
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            app.settings.interval = 50;
            app.tick();
        }
        if std::env::var("VTOP_DETAIL").is_ok() {
            app.detail = true;
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let buf = term.backend().buffer().clone();
        let mut dump = String::new();
        for y in 0..h {
            let row: String = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
            println!("{row}");
            for x in 0..w {
                let c = &buf[(x, y)];
                let rgb = |c: ratatui::style::Color| match c {
                    ratatui::style::Color::Rgb(r, g, b) => format!("{r},{g},{b}"),
                    ratatui::style::Color::DarkGray => "90,90,100".into(),
                    _ => "-".into(),
                };
                dump += &format!("{x} {y} {} {} {}\n", c.symbol().chars().next().unwrap_or(' ') as u32, rgb(c.fg), rgb(c.bg));
            }
        }
        if let Ok(p) = std::env::var("VTOP_DUMP") {
            std::fs::write(p, dump).unwrap();
        }
    }
}
