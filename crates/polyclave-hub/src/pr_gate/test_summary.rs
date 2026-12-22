//! Reads the libtest summary lines of a finished `cargo test`, so a check that
//! names a test cannot pass on its exit status alone.
use polyclave_store::PrGateTestCounts;
use std::path::Path;

const SUMMARY_PREFIX: &[u8] = b"test result:";
const MAX_SUMMARY_LINE: usize = 1024;

/// Cargo options, before `--`, whose value is the next argument. In the
/// `--option=value` form the value is part of the option itself.
const CARGO_VALUE_OPTIONS: &[&str] = &[
    "-C",
    "--explain",
    "-p",
    "--package",
    "--exclude",
    "--bin",
    "--example",
    "--test",
    "--bench",
    "-F",
    "--features",
    "-j",
    "--jobs",
    "--profile",
    "--target",
    "--target-dir",
    "-m",
    "--manifest-path",
    "--lockfile-path",
    "--message-format",
    "--color",
    "--config",
    "-Z",
];

/// The same for libtest, after `--`. Its `--test` and `--bench` are flags.
const LIBTEST_VALUE_OPTIONS: &[&str] = &[
    "--skip",
    "--test-threads",
    "--format",
    "--color",
    "--logfile",
    "--shuffle-seed",
    "-Z",
];

/// The arguments that are neither options nor option values.
fn positionals(args: &[String]) -> impl Iterator<Item = &str> {
    let mut parts = args.splitn(2, |arg| arg == "--");
    let cargo = parts.next().unwrap_or_default();
    let libtest = parts.next().unwrap_or_default();
    without_options(cargo, CARGO_VALUE_OPTIONS)
        .chain(without_options(libtest, LIBTEST_VALUE_OPTIONS))
}

fn without_options<'a>(
    args: &'a [String],
    value_options: &'static [&'static str],
) -> impl Iterator<Item = &'a str> {
    let mut value_follows = false;
    args.iter().map(String::as_str).filter(move |arg| {
        if std::mem::take(&mut value_follows) {
            return false;
        }
        value_follows = value_options.contains(arg);
        !arg.starts_with('-') && !arg.starts_with('+')
    })
}

/// Drops terminal escape sequences and the shift-in byte, which libtest writes
/// around `ok` and `FAILED` when color is forced.
fn without_terminal_codes(line: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(line.len());
    let mut bytes = line.iter().copied();
    while let Some(byte) = bytes.next() {
        match byte {
            // `ESC [ … letter`, or `ESC`, intermediates and one final byte.
            0x1b => match bytes.next() {
                Some(b'[') => {
                    bytes.find(|byte| (0x40..=0x7e).contains(byte));
                }
                Some(0x20..=0x2f) => {
                    bytes.find(|byte| !(0x20..=0x2f).contains(byte));
                }
                _ => {}
            },
            0x0f => {}
            _ => plain.push(byte),
        }
    }
    plain
}

pub(super) fn is_cargo_test(program: &str, args: &[String]) -> bool {
    Path::new(program)
        .file_stem()
        .is_some_and(|stem| stem == "cargo")
        && matches!(positionals(args).next(), Some("test" | "t"))
}

/// A `cargo test` with a test-name filter, before or after `--`.
pub(super) fn names_a_test(program: &str, args: &[String]) -> bool {
    is_cargo_test(program, args) && positionals(args).nth(1).is_some()
}

/// Fed with the whole stdout stream, so the bound on stored output cannot hide
/// a summary line.
#[derive(Default)]
pub(super) struct SummaryScanner {
    line: Vec<u8>,
    overflow: bool,
    totals: PrGateTestCounts,
    summaries: usize,
    unreadable: bool,
}

impl SummaryScanner {
    pub(super) fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' {
                self.end_line();
            } else if self.line.len() < MAX_SUMMARY_LINE {
                self.line.push(byte);
            } else {
                self.overflow = true;
            }
        }
    }

    fn end_line(&mut self) {
        let line = without_terminal_codes(&self.line);
        if line.starts_with(SUMMARY_PREFIX) {
            let added = parse_summary(&line)
                .filter(|_| !self.overflow)
                .and_then(|one| {
                    Some(PrGateTestCounts {
                        passed: self.totals.passed.checked_add(one.passed)?,
                        failed: self.totals.failed.checked_add(one.failed)?,
                        ignored: self.totals.ignored.checked_add(one.ignored)?,
                    })
                });
            match added {
                Some(totals) => {
                    self.totals = totals;
                    self.summaries += 1;
                }
                None => self.unreadable = true,
            }
        }
        self.line.clear();
        self.overflow = false;
    }

    /// The summed counts, or why they are unknown.
    pub(super) fn finish(mut self) -> Result<PrGateTestCounts, &'static str> {
        self.end_line();
        if self.unreadable {
            Err("a test summary line could not be read")
        } else if self.summaries == 0 {
            Err("the output has no test summary line")
        } else {
            Ok(self.totals)
        }
    }
}

fn parse_summary(line: &[u8]) -> Option<PrGateTestCounts> {
    let line = std::str::from_utf8(line).ok()?;
    let rest = line
        .strip_prefix("test result: ok. ")
        .or_else(|| line.strip_prefix("test result: FAILED. "))?;
    let mut fields = rest.split(';');
    let mut count = |label: &str| -> Option<u32> {
        let (number, name) = fields.next()?.trim().split_once(' ')?;
        (name == label).then(|| number.parse().ok())?
    };
    Some(PrGateTestCounts {
        passed: count("passed")?,
        failed: count("failed")?,
        ignored: count("ignored")?,
    })
}

/// Why a named check that exited successfully must still fail. Ignored tests
/// did not run.
pub(super) fn nothing_ran_reason(
    summary: &Result<PrGateTestCounts, &'static str>,
) -> Option<String> {
    match summary {
        Ok(counts) if counts.passed > 0 || counts.failed > 0 => None,
        Ok(counts) => Some(format!(
            "no test ran: the test filter matched nothing to run ({} ignored)",
            counts.ignored
        )),
        Err(why) => Some(format!("no test ran that can be confirmed: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn scan(chunks: &[&str]) -> Result<PrGateTestCounts, &'static str> {
        let mut scanner = SummaryScanner::default();
        for chunk in chunks {
            scanner.feed(chunk.as_bytes());
        }
        scanner.finish()
    }

    #[test]
    fn only_a_cargo_test_with_a_filter_names_a_test() {
        for named in [
            "test --locked -p polyclave-proto generated_types_match_source_control",
            "test name",
            "--locked test name",
            "test -p one -- name --exact",
            // libtest's --test and --bench take no value, so a filter follows.
            "test -p x -- --test no_such_name",
            "test -p x -- --bench no_such_name",
        ] {
            assert!(names_a_test("cargo", &args(named)), "{named}");
        }
        for unnamed in [
            "test --locked --workspace",
            "test -p polyclave-proto --test wire",
            "test --workspace -- --skip slow --test-threads 1",
            "clippy --locked --workspace -- -D warnings",
            "fmt --all -- --check",
            "test -m crates/one/Cargo.toml",
            "-C crates/one test",
            "--explain E0001 test",
            "test --manifest-path=crates/one/Cargo.toml --features=a",
            "test -- --skip=slow --test-threads=1 --color=always",
            "test -- --logfile out.log --format terse --shuffle-seed 1 -Z unstable-options",
        ] {
            assert!(!names_a_test("cargo", &args(unnamed)), "{unnamed}");
        }
        for test in ["-C crates/one test", "-m crates/one/Cargo.toml test"] {
            assert!(is_cargo_test("cargo", &args(test)), "{test}");
        }
        assert!(!names_a_test("npm", &args("test name")));
    }

    #[test]
    fn summaries_are_summed_across_chunk_boundaries_and_crlf() {
        let counts = scan(&[
            "running 1 test\ntest result: ok. 1 pas",
            "sed; 0 failed; 2 ignored; 0 measured; 3 filtered out\r\n",
            "test result: FAILED. 4 passed; 5 failed; 0 ignored; 0 measured",
        ])
        .unwrap();
        assert_eq!((counts.passed, counts.failed, counts.ignored), (5, 5, 2));
        assert_eq!(nothing_ran_reason(&Ok(counts)), None);
    }

    #[test]
    fn colored_summaries_are_read() {
        // `ESC ( B` and SI come from the terminfo reset of common terminals.
        let counts = scan(&[
            "test result: \x1b[32mok\x1b(B\x1b[m. 2 passed; 0 failed; 0 ignored; 0 measured\n",
            "test result: \x1b[31mFAILED\x1b[",
            "m\x0f. 0 passed; 1 failed; 0 ignored; 0 measured\n",
            "\x1b[1mtest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\x1b[0m",
        ])
        .unwrap();
        assert_eq!((counts.passed, counts.failed, counts.ignored), (3, 1, 0));
    }

    /// Runs this test binary, so the arguments and the colored output are read
    /// by the installed libtest rather than imitated.
    #[test]
    fn real_libtest_output_is_read_and_its_test_flag_takes_no_value() {
        let run = |filter: &[&str]| {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--color", "always"])
                .args(filter)
                .env("TERM", "xterm-256color")
                .output()
                .unwrap();
            let mut scanner = SummaryScanner::default();
            scanner.feed(&output.stdout);
            scanner.finish()
        };

        let filter = ["--test", "matches_no_test_at_all"];
        let mut cargo_args = args("test -p x --");
        cargo_args.extend(filter.map(str::to_owned));
        assert!(names_a_test("cargo", &cargo_args));
        let none = run(&filter).unwrap();
        assert_eq!((none.passed, none.failed), (0, 0));

        let one = run(&[
            "--exact",
            "pr_gate::test_summary::tests::colored_summaries_are_read",
        ])
        .unwrap();
        assert_eq!((one.passed, one.failed), (1, 0));
    }

    #[test]
    fn empty_ignored_missing_and_unreadable_summaries_run_nothing() {
        let ok = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n";
        let long = format!(
            "test result: ok. 1 passed; 0 failed; 0 ignored; {}\n",
            "x".repeat(MAX_SUMMARY_LINE)
        );
        for output in [
            "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured\n",
            "test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured\n",
            "",
            "test result: ok. many passed\n",
            &format!("{ok}test result: ok.\n"),
            &long,
        ] {
            let reason = nothing_ran_reason(&scan(&[output])).expect(output);
            assert!(reason.starts_with("no test ran"), "{reason}");
        }
    }
}
