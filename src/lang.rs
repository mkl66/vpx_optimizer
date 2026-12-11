//! Language of the output: English, German with -g, French with -f.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    English = 0,
    German = 1,
    French = 2,
}

static LANG: AtomicU8 = AtomicU8::new(Lang::English as u8);

pub fn set(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn get() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::German,
        2 => Lang::French,
        _ => Lang::English,
    }
}

/// The language the command line asks for (-g / --german, -f / --french, also in a group of short
/// switches), known before clap parses it, so that the help text is in that language too
pub fn requested() -> Lang {
    let mut lang = Lang::English;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--" => break,
            "--german" => lang = Lang::German,
            "--french" => lang = Lang::French,
            "-o" | "--output" => {
                args.next(); // the file name
            }
            _ => {
                if let Some(short) = a.strip_prefix('-').filter(|s| !s.starts_with('-')) {
                    // Short switches up to 'o', whose value may follow directly
                    for c in short.split('o').next().unwrap_or("").chars() {
                        match c {
                            'g' => lang = Lang::German,
                            'f' => lang = Lang::French,
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    lang
}

/// The English, German or French text (format strings with the same arguments)
#[macro_export]
macro_rules! tr {
    ($en:literal, $de:literal, $fr:literal) => {
        match $crate::lang::get() {
            $crate::lang::Lang::English => format!($en),
            $crate::lang::Lang::German => format!($de),
            $crate::lang::Lang::French => format!($fr),
        }
    };
    ($en:literal, $de:literal, $fr:literal, $($arg:tt)*) => {
        match $crate::lang::get() {
            $crate::lang::Lang::English => format!($en, $($arg)*),
            $crate::lang::Lang::German => format!($de, $($arg)*),
            $crate::lang::Lang::French => format!($fr, $($arg)*),
        }
    };
}
