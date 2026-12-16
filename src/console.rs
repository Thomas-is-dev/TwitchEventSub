use chrono::{Local, NaiveDateTime};

use crate::i18n::Language;

fn format_timestamp(time: &NaiveDateTime, language: Language) -> String {
    let format = match language {
        Language::French => "%d/%m/%Y %H:%M:%S",
        Language::English => "%m/%d/%Y %H:%M:%S",
    };
    time.format(format).to_string()
}

pub fn timestamp() -> String {
    format_timestamp(&Local::now().naive_local(), crate::i18n::language())
}

macro_rules! console_out {
    ($($arg:tt)*) => {
        println!("[{}] {}", $crate::console::timestamp(), format_args!($($arg)*))
    };
}

macro_rules! console_err {
    ($($arg:tt)*) => {
        eprintln!("[{}] {}", $crate::console::timestamp(), format_args!($($arg)*))
    };
}

#[cfg(test)]
#[path = "../tests/unit/console.rs"]
mod tests;
