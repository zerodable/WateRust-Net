use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Id = 0,
    En = 1,
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn current_lang() -> Lang {
    if ACTIVE_LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Id
    }
}

#[inline]
pub fn set_lang(lang: Lang) {
    ACTIVE_LANG.store(lang as u8, Ordering::Relaxed);
}

#[inline]
pub fn toggle_lang() -> Lang {
    let next = match current_lang() {
        Lang::Id => Lang::En,
        Lang::En => Lang::Id,
    };
    set_lang(next);
    next
}

/// Instant zero-allocation bilingual selector (`Bahasa Indonesia`, `English`).
#[inline]
pub fn tr<'a>(id: &'a str, en: &'a str) -> &'a str {
    match current_lang() {
        Lang::Id => id,
        Lang::En => en,
    }
}
