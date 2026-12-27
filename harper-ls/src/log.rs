//! The server's log on standard error. Standard output carries the protocol.

use std::fmt;
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Whether the log has the messages of `info!`.
pub const SHOWS_INFO: bool = false;

macro_rules! log_error {
    ($($message:tt)*) => {
        $crate::log::write("ERROR", module_path!(), format_args!($($message)*))
    };
}

macro_rules! log_warning {
    ($($message:tt)*) => {
        $crate::log::write("WARN", module_path!(), format_args!($($message)*))
    };
}

macro_rules! log_info {
    ($($message:tt)*) => {
        if $crate::log::SHOWS_INFO {
            $crate::log::write("INFO", module_path!(), format_args!($($message)*));
        }
    };
}

// `warn` is also the name of an attribute, so a macro defined with that name cannot be imported.
pub(crate) use log_error as error;
pub(crate) use log_info as info;
pub(crate) use log_warning as warn;

/// Writes a line to the log.
pub fn write(level: &str, module: &str, message: fmt::Arguments<'_>) {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    // When standard error is closed, there is nobody to tell.
    let _ = std::io::stderr().write_all(line(time, level, module, message).as_bytes());
}

fn line(time: Duration, level: &str, module: &str, message: fmt::Arguments<'_>) -> String {
    let mut line = format!("{} {level:>5} {module}: ", timestamp(time));

    for c in message.to_string().chars() {
        // Text from a document or from the client must not send commands to a terminal.
        if c.is_control() && !matches!(c, '\n' | '\t') {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }

    line.push('\n');
    line
}

/// The date and time in UTC, for the time since the start of 1970.
fn timestamp(time: Duration) -> String {
    let seconds = time.as_secs();

    // Take whole years and then whole months away.
    let mut days = seconds / 86_400;
    let mut year = 1970;
    while days >= days_in(year) {
        days -= days_in(year);
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }

    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}.{:06}Z",
        days + 1,
        seconds / 3_600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        time.subsec_micros(),
    )
}

fn days_in(year: u64) -> u64 {
    if is_leap(year) { 366 } else { 365 }
}

fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{line, timestamp};

    #[test]
    fn a_line_has_the_time_the_level_and_the_place() {
        let time = Duration::new(1_798_065_344, 123_456_789);

        assert_eq!(
            line(
                time,
                "WARN",
                "harper_ls::lsp::server",
                format_args!("message {}", 1)
            ),
            "2026-12-23T22:35:44.123456Z  WARN harper_ls::lsp::server: message 1\n"
        );
        assert_eq!(
            line(time, "ERROR", "harper_ls", format_args!("message")),
            "2026-12-23T22:35:44.123456Z ERROR harper_ls: message\n"
        );
    }

    #[test]
    fn dates_follow_the_calendar() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00.000000Z"),
            (951_868_799, "2000-02-29T23:59:59.000000Z"),
            (1_735_646_400, "2024-12-31T12:00:00.000000Z"),
            (4_107_542_400, "2100-03-01T00:00:00.000000Z"),
        ] {
            assert_eq!(timestamp(Duration::from_secs(seconds)), expected);
        }
    }

    #[test]
    fn a_message_cannot_control_a_terminal() {
        assert_eq!(
            line(
                Duration::ZERO,
                "ERROR",
                "harper_ls",
                format_args!("\u{1b}[2J\r\u{9b}2J\tnext\nline")
            ),
            "1970-01-01T00:00:00.000000Z ERROR harper_ls: \\u{1b}[2J\\r\\u{9b}2J\tnext\nline\n"
        );
    }

    #[test]
    fn info_does_not_evaluate_its_message() {
        let mut evaluated = false;

        super::info!("{}", {
            evaluated = true;
            "text"
        });

        assert!(!evaluated);
    }
}
