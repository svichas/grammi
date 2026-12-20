//! `Terminal::feed` throughput on about 10 MB of generated output per workload, and how
//! long `Terminal::update_snapshot` holds the UI's lock after full damage.
//!
//! `cargo bench -p grammi-core`. Indicative while the toolchain is x86_64 under Rosetta (D2).

use std::fmt::Write;
use std::time::{Duration, Instant};

use criterion::{Criterion, SamplingMode, Throughput, criterion_group, criterion_main};
use grammi_core::alacritty_terminal::grid::Scroll;
use grammi_core::{PaneSize, Snapshot, Terminal};

const SIZE: PaneSize = PaneSize {
    cols: 200,
    rows: 60,
    cell_width: 8,
    cell_height: 16,
};
/// Bytes per workload.
const TARGET: usize = 10_000_000;
/// The reader thread feeds the PTY output in chunks this big.
const CHUNK: usize = 0x10000;

fn terminal() -> Terminal {
    Terminal::new(SIZE, 10_000)
}

/// Calls `chunk(out, i)` for i = 0, 1, ... until `out` holds `TARGET` bytes.
fn generate(chunk: fn(&mut String, usize)) -> Vec<u8> {
    let mut out = String::with_capacity(TARGET + 0x4000);
    let mut i = 0;
    while out.len() < TARGET {
        chunk(&mut out, i);
        i += 1;
    }
    out.into_bytes()
}

fn plain(out: &mut String, i: usize) {
    let text = "The quick brown fox jumps over the lazy dog; pack my box with five dozen jugs.";
    write!(out, "{i:08} {text}\r\n").unwrap();
}

/// `git log --color` and `ls --color` style: short runs in 256 colors and truecolor.
fn sgr(out: &mut String, i: usize) {
    let (a, b) = (i % 256, i * 7 % 256);
    write!(
        out,
        "\x1b[33mcommit {i:040x}\x1b[m \x1b[1;34mdir/\x1b[0m \x1b[38;5;{a}mmain.rs\x1b[0m \
         \x1b[38;2;{a};{b};200mlib.rs\x1b[0m \x1b[48;5;{b}m M \x1b[0m \x1b[3;38;2;90;{b};{a}mtext\x1b[0m\r\n"
    )
    .unwrap();
}

/// CJK and emoji (two cells each) and combining marks (zero-width) among Latin, Greek and Cyrillic.
fn unicode(out: &mut String, i: usize) {
    let text = "日本語のテキスト 中文 한국어 😀🚀🎉 cafe\u{301} nai\u{308}ve Ελληνικά Русский ✓";
    write!(out, "{i:06} {text}\r\n").unwrap();
}

/// One full-screen frame, like vim or htop: CUP to each row, a color, text, erase the rest.
fn redraw(out: &mut String, frame: usize) {
    for row in 1..=SIZE.rows {
        let color = row % 8;
        let text = "process  12.3%  4.5%  /usr/bin/something --flag ";
        write!(
            out,
            "\x1b[{row};1H\x1b[3{color}m{frame:6} {text}{text}\x1b[m\x1b[K"
        )
        .unwrap();
    }
}

fn feed(c: &mut Criterion) {
    let mut group = c.benchmark_group("feed");
    // An iteration takes tens of milliseconds: a few equal samples, not criterion's growing ones.
    group.sampling_mode(SamplingMode::Flat);
    for (name, chunk) in [
        ("plain", plain as fn(&mut String, usize)),
        ("sgr", sgr),
        ("unicode", unicode),
        ("cursor_redraw", redraw),
    ] {
        let bytes = generate(chunk);
        group.throughput(Throughput::BytesDecimal(bytes.len() as u64));
        // One terminal for all iterations, so the scrollback is full as in a long `cat`.
        let mut term = terminal();
        group.bench_function(name, |b| {
            b.iter(|| {
                for chunk in bytes.chunks(CHUNK) {
                    term.feed(chunk);
                }
            })
        });
    }
    group.finish();
}

fn update_snapshot(c: &mut Criterion) {
    let mut term = terminal();
    let mut screen = String::new();
    for i in 0..2 * SIZE.rows as usize {
        sgr(&mut screen, i);
    }
    term.feed(screen.as_bytes());
    let mut snapshot = Snapshot::default();
    // Moving the view damages every row.
    let damage_all = |term: &mut Terminal| {
        term.term_mut().scroll_display(Scroll::Delta(1));
        term.term_mut().scroll_display(Scroll::Bottom);
    };
    term.update_snapshot(&mut snapshot);
    damage_all(&mut term);
    term.update_snapshot(&mut snapshot);
    assert_eq!(snapshot.damaged_rows.len(), SIZE.rows as usize);

    c.bench_function("update_snapshot/full_damage_200x60", |b| {
        b.iter_custom(|iters| {
            let mut locked = Duration::ZERO;
            for _ in 0..iters {
                damage_all(&mut term);
                let start = Instant::now();
                term.update_snapshot(&mut snapshot);
                locked += start.elapsed();
            }
            locked
        })
    });
}

criterion_group! {
    name = benches;
    // Small samples and short runs: the whole suite takes well under 2 minutes.
    config = Criterion::default()
        .sample_size(10)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3));
    targets = feed, update_snapshot
}
criterion_main!(benches);
