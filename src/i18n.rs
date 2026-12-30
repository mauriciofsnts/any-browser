//! The languages of the interface. Every text is written in all of them where
//! it is used, with `tr!` or `trf!`, so a missing translation does not compile.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Pt,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Pt];

    /// How it is saved in the settings.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Pt => "pt",
        }
    }

    /// Its name in the language itself.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Pt => "Português",
        }
    }

    /// From a code or a system locale, such as "pt", "pt-BR" or "pt_BR.UTF-8".
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default().to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| l.code() == language)
    }

    pub fn system() -> Lang {
        sys_locale::get_locale().and_then(|l| Lang::from_locale(&l)).unwrap_or(Lang::En)
    }
}

#[cfg(not(test))]
mod current {
    use super::Lang;
    use std::sync::atomic::{AtomicU8, Ordering};

    static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

    pub fn lang() -> Lang {
        if CURRENT.load(Ordering::Relaxed) == Lang::Pt as u8 { Lang::Pt } else { Lang::En }
    }

    pub fn set_lang(lang: Lang) {
        CURRENT.store(lang as u8, Ordering::Relaxed);
    }
}

/// Tests run in parallel, so each thread has its own language.
#[cfg(test)]
mod current {
    use super::Lang;
    use std::cell::Cell;

    thread_local!(static CURRENT: Cell<Lang> = const { Cell::new(Lang::En) });

    pub fn lang() -> Lang {
        CURRENT.get()
    }

    pub fn set_lang(lang: Lang) {
        CURRENT.set(lang);
    }
}

pub use current::{lang, set_lang};

/// A text in the current language: `tr!("Empty folder", "Pasta vazia")`.
macro_rules! tr {
    ($en:literal, $pt:literal) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::En => $en,
            $crate::i18n::Lang::Pt => $pt,
        }
    };
}

/// Like `format!`, with one format per language: `trf!("{n} items", "{n} itens")`.
macro_rules! trf {
    ($en:literal, $pt:literal $(, $($arg:tt)*)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::En => format!($en $(, $($arg)*)?),
            $crate::i18n::Lang::Pt => format!($pt $(, $($arg)*)?),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_locales() {
        for (locale, lang) in [
            ("pt", Some(Lang::Pt)),
            ("pt-BR", Some(Lang::Pt)),
            ("pt_PT.UTF-8", Some(Lang::Pt)),
            ("en-US", Some(Lang::En)),
            ("C", None),
            ("", None),
        ] {
            assert_eq!(Lang::from_locale(locale), lang, "{locale}");
        }
    }

    #[test]
    fn follows_the_language() {
        let n = 2;
        assert_eq!((tr!("Trash", "Lixeira"), trf!("{n} items", "{n} itens")), ("Trash", "2 items".into()));
        set_lang(Lang::Pt);
        assert_eq!((tr!("Trash", "Lixeira"), trf!("{n} items", "{n} itens")), ("Lixeira", "2 itens".into()));
    }
}
