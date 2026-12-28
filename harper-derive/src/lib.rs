//! Derives for the structs and enums of Harper.
//!
//! - [`Is`]: a method for every variant that tells whether a value is that variant, and methods that
//!   borrow its fields.
//! - [`Variants`]: the list of all variants.
//! - [`FromName`], [`AsName`] and [`DisplayName`]: a variant from its name, and its name from a variant.
//! - [`Serialize`] and [`Deserialize`]: the traits of `harper-json`, which describes them.
//! - [`Arguments`] and [`Value`]: the traits of `harper-args`, which describes them.
//!
//! ```
//! use harper_derive::{AsName, DisplayName, FromName, Is, Variants};
//!
//! #[derive(Is)]
//! enum Shape {
//!     Dot,
//!     Circle(f64),
//!     TextBox { text: String },
//! }
//!
//! assert!(Shape::Dot.is_dot());
//! assert!(Shape::TextBox { text: "a".into() }.is_text_box());
//! assert_eq!(Shape::Circle(1.5).as_circle(), Some(&1.5));
//! assert_eq!(Shape::Dot.as_circle(), None);
//!
//! #[derive(AsName, Clone, Copy, Debug, DisplayName, FromName, PartialEq, Variants)]
//! enum Size {
//!     Small,
//!     Large,
//! }
//!
//! assert_eq!(Size::VARIANTS, [Size::Small, Size::Large]);
//! assert_eq!(Size::COUNT, 2);
//! assert_eq!(Size::iter().last(), Some(Size::Large));
//! assert_eq!("Large".parse(), Ok(Size::Large));
//! assert_eq!("large".parse::<Size>(), Err("not the name of a Size"));
//! assert_eq!(Size::Small.to_string(), "Small");
//! assert_eq!(Size::Small.as_ref(), "Small");
//! ```

mod args;
mod item;
mod json;

use proc_macro::{Group, TokenStream, TokenTree};

use item::{Failure, Fields, Item};

/// For a variant `TextBox`, a method `is_text_box`. For a variant with unnamed fields, also
/// `as_text_box` and `as_mut_text_box`, which borrow the field, or a tuple of several fields.
#[proc_macro_derive(Is)]
pub fn is(input: TokenStream) -> TokenStream {
    derive(input, |item| {
        let mut methods = TokenStream::new();

        for variant in item.variants()? {
            let (name, snake) = (&variant.name, snake(&variant.name.to_string()));

            methods.extend(code(
                &format!(
                    "pub const fn is_{snake}(&self) -> bool {{ ::core::matches!(self, Self::{name} {{ .. }}) }}"
                ),
                &[],
            ));

            let Fields::Unnamed(unnamed) = &variant.fields else {
                continue;
            };
            let count = unnamed.len();
            let fields: Vec<String> = (0..count).map(|i| format!("field_{i}")).collect();
            let holes: Vec<String> = (0..count).map(|i| format!("__TYPE_{i}")).collect();
            let types: Vec<(&str, TokenStream)> = holes
                .iter()
                .map(String::as_str)
                .zip(unnamed.iter().map(|field| field.kind.clone()))
                .collect();
            let pattern = fields.join(", ");
            let tuple = |parts: &[String]| match parts {
                [one] => one.clone(),
                several => format!("({})", several.join(", ")),
            };

            for (method, borrow) in [("as", "&"), ("as_mut", "&mut ")] {
                let result: Vec<String> = holes.iter().map(|t| format!("{borrow}{t}")).collect();
                methods.extend(code(
                    &format!(
                        "pub const fn {method}_{snake}({borrow}self) -> ::core::option::Option<{}> {{
                            match self {{
                                Self::{name}({pattern}) => ::core::option::Option::Some({}),
                                _ => ::core::option::Option::None,
                            }}
                        }}",
                        tuple(&result),
                        tuple(&fields),
                    ),
                    &types,
                ));
            }
        }

        Ok(code(
            &format!(
                "#[allow(dead_code, unreachable_patterns)] impl {} {{ __METHODS }}",
                item.name
            ),
            &[("__METHODS", methods)],
        ))
    })
}

/// The constants `VARIANTS` and `COUNT` and the function `iter`, for an enum without fields that is
/// `Copy`.
#[proc_macro_derive(Variants)]
pub fn variants(input: TokenStream) -> TokenStream {
    derive(input, |item| {
        let names = item.names_without_fields()?;
        let list: String = names.iter().map(|n| format!("Self::{n},")).collect();

        Ok(code(
            &format!(
                "impl {} {{
                    /// Every variant, in the order they are declared.
                    pub const VARIANTS: &'static [Self] = &[{list}];

                    /// The number of variants.
                    pub const COUNT: usize = {};

                    /// Every variant, in the order they are declared.
                    pub fn iter() -> ::core::iter::Copied<::core::slice::Iter<'static, Self>> {{
                        Self::VARIANTS.iter().copied()
                    }}
                }}",
                item.name,
                names.len()
            ),
            &[],
        ))
    })
}

/// `FromStr`, for the exact name of a variant without fields.
#[proc_macro_derive(FromName)]
pub fn from_name(input: TokenStream) -> TokenStream {
    derive(input, |item| {
        let name = &item.name;
        let arms: String = item
            .names_without_fields()?
            .iter()
            .map(|n| format!("{n:?} => ::core::result::Result::Ok(Self::{n}),"))
            .collect();

        Ok(code(
            &format!(
                "impl ::core::str::FromStr for {name} {{
                    type Err = &'static str;

                    fn from_str(name: &str) -> ::core::result::Result<Self, Self::Err> {{
                        match name {{
                            {arms}
                            _ => ::core::result::Result::Err(\"not the name of a {name}\"),
                        }}
                    }}
                }}"
            ),
            &[],
        ))
    })
}

/// `AsRef<str>`, which gives the name of a variant without fields.
#[proc_macro_derive(AsName)]
pub fn as_name(input: TokenStream) -> TokenStream {
    derive(input, |item| {
        Ok(code(
            &format!(
                "impl ::core::convert::AsRef<str> for {} {{
                    fn as_ref(&self) -> &str {{ match self {{ {} }} }}
                }}",
                item.name,
                name_arms(item)?
            ),
            &[],
        ))
    })
}

/// `Display`, which writes the name of a variant without fields.
#[proc_macro_derive(DisplayName)]
pub fn display_name(input: TokenStream) -> TokenStream {
    derive(input, |item| {
        Ok(code(
            &format!(
                "impl ::core::fmt::Display for {} {{
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {{
                        f.pad(match self {{ {} }})
                    }}
                }}",
                item.name,
                name_arms(item)?
            ),
            &[],
        ))
    })
}

/// `harper_json::Serialize`.
#[proc_macro_derive(Serialize, attributes(json))]
pub fn serialize(input: TokenStream) -> TokenStream {
    derive(input, json::serialize)
}

/// `harper_json::Deserialize`.
#[proc_macro_derive(Deserialize, attributes(json))]
pub fn deserialize(input: TokenStream) -> TokenStream {
    derive(input, json::deserialize)
}

/// `harper_args::Arguments`.
#[proc_macro_derive(Arguments, attributes(arg))]
pub fn arguments(input: TokenStream) -> TokenStream {
    derive(input, args::arguments)
}

/// `harper_args::Value`, for an enum without fields.
#[proc_macro_derive(Value)]
pub fn value(input: TokenStream) -> TokenStream {
    derive(input, args::value)
}

fn name_arms(item: &Item) -> Result<String, Failure> {
    let names = item.names_without_fields()?;
    Ok(names
        .iter()
        .map(|n| format!("Self::{n} => {n:?},"))
        .collect())
}

fn derive(
    input: TokenStream,
    expand: impl Fn(&Item) -> Result<TokenStream, Failure>,
) -> TokenStream {
    match Item::read(input).and_then(|item| expand(&item)) {
        Ok(output) => output,
        Err((message, span)) => code(&format!("::core::compile_error!({message:?});"), &[])
            .into_iter()
            .map(|mut token| {
                token.set_span(span);
                token
            })
            .collect(),
    }
}

/// The tokens of a piece of code, with some of its identifiers replaced. This keeps the tokens that
/// come from the enum as they are, such as a type that the compiler has a message about.
fn code(text: &str, replacements: &[(&str, TokenStream)]) -> TokenStream {
    fn replace(stream: TokenStream, replacements: &[(&str, TokenStream)]) -> TokenStream {
        let mut out = TokenStream::new();
        for token in stream {
            match token {
                TokenTree::Group(group) => {
                    let mut replaced =
                        Group::new(group.delimiter(), replace(group.stream(), replacements));
                    replaced.set_span(group.span());
                    out.extend([TokenTree::Group(replaced)]);
                }
                TokenTree::Ident(ident) => {
                    let name = ident.to_string();
                    match replacements.iter().find(|(hole, _)| *hole == name) {
                        Some((_, stream)) => out.extend(stream.clone()),
                        None => out.extend([TokenTree::Ident(ident)]),
                    }
                }
                other => out.extend([other]),
            }
        }
        out
    }

    let stream: TokenStream = text
        .parse()
        .unwrap_or_else(|_| panic!("harper-derive wrote code that does not parse: {text}"));
    replace(stream, replacements)
}

/// `TextBox` as `text_box`. Capitals next to each other are one word, whose last letter starts the
/// next word when a small letter follows: `UPOSSet` is `upos_set`.
fn snake(name: &str) -> String {
    let chars: Vec<char> = name.trim_start_matches("r#").chars().collect();
    let mut out = String::with_capacity(name.len() + 4);

    for (i, c) in chars.iter().enumerate() {
        let starts_word = c.is_uppercase()
            && i.checked_sub(1).is_some_and(|before| {
                chars[before] != '_'
                    && (!chars[before].is_uppercase()
                        || chars.get(i + 1).is_some_and(|next| next.is_lowercase()))
            });
        if starts_word {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }

    out
}
