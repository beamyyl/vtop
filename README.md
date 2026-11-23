# vtop

A system monitor for your terminal, made to sit in a rice next to vrain and vbars: the same
colors, a transparent background, vim keys, and everything can be changed live with a `:` command
line. CPU, memory, disks, network, battery and processes, read straight from `/proc` and `/sys`.

## Install

```sh
make install                  # ~/.local/bin
sudo make install             # /usr/bin
```

Building needs a Rust toolchain (edition 2024). Linux only.

## Usage

```sh
vtop                          # everything, in vaporwave
vtop -c fire                  # yellow to red
vtop -s mem -t                # sorted by memory, as a tree
vtop -f firefox               # only processes matching firefox
vtop --boxes=cpu,proc         # just the cpu graph and the processes
vtop --list                   # every color, with samples
```

Any option below also works on the command line as `--name=value` (`--interval=500`,
`--bg=#1e1e2e`), and `--noname` turns one off (`--nopercore`).

### The screen

- **cpu:** usage over time, a meter per core, and along the bottom the clock speed, temperature,
  load, uptime and battery (charge, time left and watts).
- **mem:** used, available, cache and swap, with used over time.
- **disk:** every real filesystem (snap and loop mounts left out), how full it is, and reads and
  writes per second.
- **net:** download growing up and upload hanging down, each scaled to its own busiest moment on
  screen, with totals.
- **proc:** every process, with its cpu, memory, threads and cpu time. The kernel cuts process names
  at 15 characters; vtop shows the whole name from the command line.

In a narrow window, mem, disk and net sit side by side above the processes.

### Keys

| Keys | Action |
| --- | --- |
| `j` `k` / `↓` `↑` | move through processes |
| `gg` `G` | first / last |
| `Ctrl-d` `Ctrl-u` / `Ctrl-f` `Ctrl-b` | half a page / a page down, up |
| `Enter` | details of the selected process: parent, state, start time, full command |
| `/` | filter by name, command, user or pid as you type (`Esc` clears) |
| `x` / `X` | send TERM / KILL to the selected process (asks first) |
| `s` `S` | next / previous sort: cpu, mem, pid, name, user, threads, time |
| `r` | reverse the sort |
| `t` | tree view |
| `K` | kernel threads shown / hidden |
| `1` … `5` | show / hide cpu, mem, disk, net, proc |
| `e` | per-core meters on / off |
| `c` `C` | next / previous color |
| `v` | graphs: braille / blocks |
| `M` | meters: squares, blocks, line |
| `b` | borders: rounded, plain, thick, double, none |
| `m` | color mode: truecolor, 256, term |
| `+` `-` | update faster / slower |
| `Space` `p` | pause |
| `:` | command line (below) |
| `?` `F1` | help |
| `q` `Esc` `Ctrl-c` | quit |

### Commands

| Command | Action |
| --- | --- |
| `:set color=fire sort=mem` | change options, several at once (`:set` alone shows the current ones) |
| `:color=pink`, `:tree` | the same, without the `set` |
| `:kill HUP` | send a signal to the selected process: TERM, KILL, HUP, INT, STOP, CONT, USR1, USR2 or a number (asks first) |
| `:sort mem` | sort by something |
| `:filter text` | filter, like `/` |
| `:w` | save everything as it is now to `~/.config/vtop/vtoprc` |
| `:reset` | back to the defaults |
| `:q` `:wq` | quit (`:wq` saves first) |

`Tab` completes commands, option names and their values (`:set iface=` lists your interfaces),
and `↑` / `↓` go through earlier commands.

## Options

| Option | Default | Meaning |
| --- | --- | --- |
| `interval=1000` | `1000` | milliseconds between updates (100 to 60000) |
| `color=...` | `vaporwave` | a name, `#rrggbb`, a top-to-bottom gradient `#top:#bottom`, `rainbow` or `cycle`. Graphs and meters go from the bottom color (low) to the top color (high) |
| `cpucolor=auto` `memcolor=auto` `netcolor=auto` `diskcolor=auto` | `auto` | a box's own color; `auto` follows `color` |
| `bordercolor=auto` | `auto` | `#rrggbb`, or a dim shade of the color |
| `colormode=...` | detected | `truecolor`, `256`, or `term`: only your terminal's 16 colors, so vtop follows your theme (pywal, wallust, base16...) |
| `bg=none` | `none` | fill the background with `#rrggbb` instead of leaving it transparent |
| `huespeed=20` | `20` | degrees per second, for `rainbow` and `cycle` |
| `boxes=cpu,mem,disk,net,proc` | all | which boxes show |
| `cpuheight=0.33` | `0.33` | how much of the height the cpu box takes |
| `percore` / `nopercore` | on | a meter for every core |
| `graph=braille` | `braille` | `braille` (fine dots) or `blocks` |
| `meter=squares` | `squares` | `squares`, `blocks` or `line` |
| `border=rounded` | `rounded` | `rounded`, `plain`, `thick`, `double` or `none` |
| `sort=cpu` | `cpu` | `cpu`, `mem`, `pid`, `name`, `user`, `threads` or `time` |
| `reverse` / `noreverse` | off | smallest first |
| `tree` / `notree` | off | children under their parents |
| `kthreads` / `nokthreads` | off | show kernel threads |
| `cpupercent=core` | `core` | `core`: 100% is one core, like top. `all`: 100% is the whole machine |
| `iface=auto` | `auto` | the network interface to watch; `auto` is the one the internet goes through |
| `temp=c` | `c` | `c` or `f` |
| `status` / `nostatus` | on | show what a key changed, in the corner |

**Colors:** all of vrain's: green, cyan, blue, purple, magenta, pink, red, orange, yellow, white,
rainbow, cycle, and the gradients vaporwave, sunset, ocean, toxic, fire and ice. `vtop --list`
shows them all.

## vtoprc

`~/.config/vtop/vtoprc` holds `set` lines, run at startup. Lines starting with `"` or `#` are
comments. Three ways to get one with every option in it, each explained:

- `:w` inside vtop saves what's on screen (and overwrites the file, like vim).
- `vtop --write-config` writes one, but won't overwrite yours. Other options on the line go in too:
  `vtop -c fire -s mem --write-config`.
- `vtop --print-config` only prints it.

```vim
" fire for the cpu, ocean for the rest, as a tree
set color=ocean cpucolor=fire
set tree sort=mem
set border=thick meter=line
```

Command-line options override vtoprc.
