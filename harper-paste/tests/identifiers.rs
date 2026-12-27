//! Names the compiler takes as identifiers, although a mark in them is no letter by itself.

macro_rules! named {
    ($name:ident) => {
        harper_paste::paste! {
            fn [< get_ $name >]() -> &'static str {
                stringify!([< get_ $name >])
            }
        }
    };
}

// An x with a circumflex: Unicode has no single character for it.
named!(x̂);
// The fourth character is a virama, which only joins the letters around it.
named!(हिन्दी);

#[test]
fn marks_are_part_of_a_name() {
    assert_eq!(get_x̂(), "get_x\u{302}");
    assert_eq!(
        get_हिन्दी(),
        "get_\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}"
    );
}

/// The compiler joins a letter and its mark into one character where Unicode has one. It does so
/// in the names it reads, so a name pasted from text has to end up the same.
#[test]
fn pasted_text_names_what_the_compiler_reads() {
    harper_paste::paste! {
        fn [< "café" _name >]() -> u8 { 7 }
    }
    assert_eq!(café_name(), 7);
}

/// Lowercasing `İ` gives an i and a dot above, which has no single character.
#[test]
fn a_modifier_may_bring_a_mark() {
    harper_paste::paste! {
        fn [< to_ İzmir:snake >]() -> u8 { 35 }
    }
    assert_eq!(to_i̇zmir(), 35);
}
