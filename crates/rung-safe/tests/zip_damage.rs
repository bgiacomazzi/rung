//! Cut, flipped and scrambled archives: the zip reader must answer with a
//! result or an error, never panic, and never hold more memory than its
//! caps allow.
//!
//! Memory is measured with a counting allocator, so this file is one test:
//! a second test running beside it would be counted too.

#[path = "support/zip_writer.rs"]
mod zip_writer;

use rung_safe::zip::{Archive, ZipLimits};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip_writer::{build_with, entry, stored, unix, Entry, Tail};

static IN_USE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every call is passed straight to the system allocator; the
// counters are only read by the test.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = IN_USE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        System.dealloc(pointer, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The caps for this test: small, so that going past them would show.
const LIMITS: ZipLimits = ZipLimits {
    max_entries: 64,
    max_entry_bytes: 64 * 1024,
    max_total_bytes: 256 * 1024,
    max_ratio: 200,
    ratio_floor_bytes: 16 * 1024,
    max_name_bytes: 1024,
    max_name_depth: 32,
};

/// Everything read (256 kB), the reader's own tables for 64 entries, and
/// room for a buffer that had grown to twice an entry before the cap cut in.
const MOST_MEMORY: usize = 256 * 1024 + 2 * 64 * 1024 + 128 * 1024;

/// Opens and expands the archive; returns how much memory that took at most.
fn attempt(bytes: &[u8]) -> usize {
    let before = IN_USE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    if let Ok(mut archive) = Archive::open(bytes, &LIMITS) {
        for index in 0..archive.len() {
            let _ = archive.name(index);
            let _ = archive.read(index);
        }
        let _ = archive.read_all();
        let _ = archive.read_nested(bytes);
    }
    PEAK.load(Ordering::Relaxed).saturating_sub(before)
}

/// A fixed sequence of numbers, the same on every machine.
struct Sequence(u64);

impl Sequence {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize
    }
}

fn samples() -> Vec<Vec<u8>> {
    let text =
        b"<TcPlcObject><POU Name=\"MAIN\"><ST>a := a + 1;</ST></POU></TcPlcObject>\n".repeat(40);
    let plain = vec![
        stored("Line4.tsproj", b"<TcSmProject TcVersion=\"3.1.4024.53\"/>"),
        stored("PLC/", b""),
        entry("PLC/PLC.plcproj", &text[..600]),
        entry("PLC/POUs/MAIN.TcPOU", &text),
        Entry {
            descriptor: true,
            ..entry("PLC/POUs/FB_A.TcPOU", &text[..900])
        },
        unix("PLC/run.sh", b"echo", 0o100755),
        entry("zeros.bin", &[0u8; 8000]),
    ];
    let honest = Tail {
        zip64_disks: 1,
        ..Tail::default()
    };
    let wide = vec![
        Entry {
            zip64: true,
            ..entry("wide.txt", &text)
        },
        stored("n.txt", b"n"),
    ];
    let inner = build_with(&plain, &honest);
    vec![
        build_with(
            &plain,
            &Tail {
                comment: b"a comment at the end".to_vec(),
                ..honest.clone()
            },
        ),
        build_with(
            &wide,
            &Tail {
                zip64_entries: Some(2),
                ..honest.clone()
            },
        ),
        build_with(
            &[stored("inner.zip", &inner), entry("readme.txt", b"read me")],
            &honest,
        ),
        // An archive that claims far more than it holds.
        build_with(
            &[Entry {
                central_size: Some(60_000),
                local_size: Some(60_000),
                ..entry("bomb.bin", &vec![0u8; 8 << 20])
            }],
            &honest,
        ),
    ]
}

#[test]
fn damaged_archives_are_answered_within_the_caps() {
    let mut attempts = 0usize;
    let mut worst = 0usize;
    let mut check = |bytes: &[u8], what: &str| {
        let used = attempt(bytes);
        assert!(
            used <= MOST_MEMORY,
            "{what}: {used} bytes held, the caps allow {MOST_MEMORY}"
        );
        worst = worst.max(used);
        attempts += 1;
    };
    for (number, sample) in samples().iter().enumerate() {
        check(sample, "as built");
        // Cut at every length (every 7th in the long middle of the largest sample).
        for cut in 0..sample.len() {
            if sample.len() > 20_000 && cut % 7 != 0 && cut + 200 < sample.len() {
                continue;
            }
            check(&sample[..cut], &format!("sample {number} cut at {cut}"));
        }
        // One bit flipped, at every byte of the records and a spread of the data.
        let mut damaged = sample.clone();
        for at in 0..sample.len() {
            if sample.len() > 20_000 && at % 5 != 0 && at + 2_000 < sample.len() {
                continue;
            }
            for bit in [0x01u8, 0x10, 0x80] {
                damaged[at] ^= bit;
                check(
                    &damaged,
                    &format!("sample {number} bit {bit:#x} flipped at {at}"),
                );
                damaged[at] ^= bit;
            }
        }
        // Several bytes overwritten at once, mostly near the end where the
        // directory and its counts are.
        let mut sequence = Sequence(0x9e37_79b9_7f4a_7c15 + number as u64);
        for round in 0..4_000 {
            let mut damaged = sample.clone();
            for _ in 0..1 + sequence.next() % 4 {
                let span = if sequence.next() % 3 == 0 {
                    sample.len()
                } else {
                    sample.len().min(400)
                };
                let at = sample.len() - 1 - sequence.next() % span;
                damaged[at] = match sequence.next() % 4 {
                    0 => 0xff,
                    1 => 0x00,
                    2 => 0x7f,
                    _ => sequence.next() as u8,
                };
            }
            check(&damaged, &format!("sample {number} scramble {round}"));
        }
    }
    assert!(
        attempts > 20_000,
        "only {attempts} damaged archives were tried"
    );
    assert!(worst > 0);
}
