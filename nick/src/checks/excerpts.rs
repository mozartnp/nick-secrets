//! Failure excerpts in log order. Line numbers are one-based and inclusive.

use super::{OUTPUT_CLOSE, OUTPUT_OPEN, neutralize, shown_line};

const BEFORE: usize = 3;
const AFTER: usize = 10;
const DEFAULT_SIGNALS: &[&str] = &[
    "FAILED",
    "FAIL",
    "FAILURES",
    "ERROR",
    "panicked at",
    "Traceback",
    "AssertionError",
    "E   ",
    "error: ",
    "error[",
    "Diff in ",
    ": *** ",
    "command not found",
    "comando não encontrado",
    "syntax error",
    "erro de sintaxe",
    "unbound variable",
    "variável não associada",
];

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn first_plain_signal(line: &str, extra: &[String]) -> Option<usize> {
    let custom = extra.iter().filter_map(|signal| line.find(signal));
    let defaults = DEFAULT_SIGNALS.iter().filter_map(|&signal| {
        line.match_indices(signal).find_map(|(start, _)| {
            let inside = signal.starts_with(char::is_alphanumeric) && line[..start].ends_with(word)
                || signal.ends_with(char::is_alphanumeric)
                    && line[start + signal.len()..].starts_with(word);
            (!inside).then_some(start)
        })
    });
    custom.chain(defaults).min()
}

/// Each uncolored slice and its byte offset in the original line.
fn plain_parts(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut rest = line;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let offset = line.len() - rest.len();
        let Some((part, escape)) = rest.split_once("\x1b[") else {
            return Some((offset, std::mem::take(&mut rest)));
        };
        rest = escape
            .split_once(|c: char| ('@'..='~').contains(&c))
            .map_or("", |(_, tail)| tail);
        Some((offset, part))
    })
}

/// Return the byte offset in the original line, including any preceding color escapes.
pub(super) fn first_signal(line: &str, extra: &[String]) -> Option<usize> {
    if !line.contains("\x1b[") {
        return first_plain_signal(line, extra);
    }
    let plain: String = plain_parts(line).map(|(_, part)| part).collect();
    let mut index = first_plain_signal(&plain, extra)?;
    for (offset, part) in plain_parts(line) {
        if index < part.len() {
            return Some(offset + index);
        }
        index -= part.len();
    }
    None
}

fn matches_line(line: &str, extra: &[String]) -> bool {
    first_signal(line, extra).is_some()
}

fn excerpt_line(line: &str, extra: &[String]) -> String {
    if let Some(index) = first_signal(line, extra) {
        return super::shown_around(line, index);
    }
    shown_line(line)
}

pub(super) fn has_signal(log: &str, extra: &[String]) -> bool {
    log.lines().any(|line| matches_line(line, extra))
}

#[derive(Default)]
pub(super) struct Excerpts {
    pub text: String,
    pub omitted: usize,
}

struct Span {
    start: usize,
    first_hit: usize,
    end: usize,
}

impl Span {
    fn header(&self, end: usize) -> String {
        let cut = if end < self.end {
            " (trecho cortado)"
        } else {
            ""
        };
        format!(
            "Linhas {} a {end} do log{cut}:\n{OUTPUT_OPEN}\n",
            self.start
        )
    }

    /// Stop at the first line that cannot fit, including the closing tag and any cut notice.
    fn append<'a>(
        &self,
        lines: impl Iterator<Item = &'a str>,
        extra: &[String],
        text: &mut String,
        budget: usize,
    ) -> bool {
        let mut body = String::new();
        let mut end = self.start - 1;
        let space = budget.saturating_sub(text.len() + OUTPUT_CLOSE.len() + 1);
        let header_size = self.header(self.end).len();
        for line in lines {
            let shown = neutralize(&excerpt_line(line, extra));
            if body.len() + shown.len() + 1 + header_size > space {
                break;
            }
            body.push_str(&shown);
            body.push('\n');
            end += 1;
        }
        while end >= self.first_hit {
            let header = self.header(end);
            if header.len() + body.len() <= space {
                text.push_str(&header);
                text.push_str(&body);
                text.push_str(OUTPUT_CLOSE);
                text.push('\n');
                return end == self.end;
            }
            body.pop();
            body.truncate(body.rfind('\n').map_or(0, |index| index + 1));
            end -= 1;
        }
        false
    }
}

pub(super) fn collect(log: &str, extra: &[String], budget: usize) -> Excerpts {
    let mut result = Excerpts::default();
    let count = log.lines().count();
    let mut hits = log
        .lines()
        .enumerate()
        .filter_map(|(i, line)| matches_line(line, extra).then_some(i + 1))
        .peekable();
    let mut lines = log.lines();
    let mut consumed = 0;
    let mut full = false;
    while let Some(first_hit) = hits.next() {
        let start = first_hit.saturating_sub(BEFORE).max(1);
        let mut end = first_hit + AFTER;
        while let Some(next) = hits.next_if(|&next| next <= end + 1 + BEFORE) {
            end = next + AFTER;
        }
        if full {
            result.omitted += 1;
            continue;
        }
        let end = end.min(count);
        let span = Span {
            start,
            first_hit,
            end,
        };
        let selected = lines
            .by_ref()
            .skip(start - 1 - consumed)
            .take(end - start + 1);
        let previous = result.text.len();
        full = !span.append(selected, extra, &mut result.text, budget);
        if result.text.len() == previous {
            result.omitted += 1;
        }
        consumed = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(log: &str, budget: usize) -> (String, usize) {
        let result = collect(log, &[], budget);
        (result.text, result.omitted)
    }

    #[test]
    fn tools_keep_the_failure_and_its_location() {
        for log in [
            "test foo ... FAILED\nthread 'foo' panicked at src/lib.rs:2:3",
            "error[E001]: missing\n --> main.rs:3:1",
            "error: bad\n --> main.rs:5",
            "Diff in src/lib.rs:8:\n-fn foo() {}",
            "test_a.py:2: AssertionError\nE   assert 1 == 2",
            "test_b.py:4\nE   ValueError: bad",
            "ERROR collecting test_c.py\nTraceback\nc.py:3",
            "FAIL test.ts > foo\n1\n2\n3\n4\n5\n6\n7\n8\n9\n❯ test.ts:5",
            "a.sh: line 3: foo: command not found",
            "a.sh: linha 3: foo: comando não encontrado",
            "make: *** [Makefile:4: test] Error 1",
            "make[1]: *** [Makefile:2: all] Error 1",
        ] {
            assert!(render(log, 4096).0.contains(log), "{log}");
        }
    }

    #[test]
    fn only_default_signals_need_word_boundaries() {
        for line in [
            "0 failed",
            "XFAIL",
            "FAILSAFE",
            "db::error::tests::x ... ok",
            "test x_FAIL_y ... ok",
            "éERROR",
            "3FAIL",
            "FAIL_",
            "err_",
        ] {
            assert!(!matches_line(line, &["ERR_".into()]), "{line}");
        }
        for line in [
            "ERR_PNPM",
            "XFAIL FAIL",
            "\x1b[31mFAILED\x1b[0m",
            "FAILURES",
            "panicked at",
            "Traceback",
            "AssertionError",
            "E   x",
            "syntax error",
            "erro de sintaxe",
            "unbound variable",
            "variável não associada",
        ] {
            assert!(matches_line(line, &["ERR_".into()]), "{line}");
        }
        assert!(!matches_line("X\x1b[31mFAIL", &[]));
    }

    #[test]
    fn overlapping_and_adjacent_ranges_merge_in_order() {
        let log: String = (1..=50)
            .map(|n| {
                if [1, 3, 17, 32].contains(&n) {
                    format!("FAIL {n}\n")
                } else {
                    format!("{n}\n")
                }
            })
            .collect();
        let (text, omitted) = render(&log, 4096);
        assert_eq!(omitted, 0);
        assert_eq!(text.matches("Linhas ").count(), 2);
        assert!(text.starts_with("Linhas 1 a 27 do log:"));
        assert!(text.contains("27\n</saida_do_comando>\nLinhas 29 a 42 do log:"));
        assert!(text.ends_with("42\n</saida_do_comando>\n"));
    }

    #[test]
    fn context_alone_is_omitted_even_when_it_fits() {
        let log = format!("a\nb\nc\nFAIL {}", "x".repeat(100));
        assert_eq!(render(&log, 110), (String::new(), 1));
    }

    #[test]
    fn headers_and_tags_count_and_a_cut_must_retain_a_signal() {
        let log = format!("a\nb\nc\nFAIL\n{}", "long line\n".repeat(11));
        let many = log.repeat(100);
        let (full, _) = render(&log, 4096);
        let (two, omitted) = render(&many, full.len() * 2 + 4);
        assert!(two.len() <= full.len() * 2 + 4);
        assert_eq!(omitted, 98);
        let (cut, omitted) = render(&many, full.len() - 1);
        assert_eq!(omitted, 99);
        assert!(cut.contains("cortado") && cut.contains("\nFAIL\n"));
        assert!(cut.len() < full.len());
        assert_eq!(render(&many, 1), (String::new(), 100));
        assert_eq!(
            render(&format!("{}\nFAIL", "x".repeat(200)), 100),
            (String::new(), 1)
        );
    }
}
