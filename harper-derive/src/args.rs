//! The derives of the traits of `harper-args`, whose documentation has the options.

use proc_macro::{TokenStream, TokenTree};

use crate::item::{Body, Failure, Field, Fields, Item};
use crate::{code, snake};

/// How many values a field holds, and of which type.
enum Shape {
    Flag,
    Required(TokenStream),
    Optional(TokenStream),
    Several(TokenStream),
    /// An `Option<Vec<T>>`, which is `None` when nothing is given.
    SeveralOrNone(TokenStream),
}

impl Shape {
    fn of(field: &Field) -> Self {
        let kind = &field.kind;
        if kind.to_string() == "bool" {
            return Self::Flag;
        }
        match (inside(kind, "Option"), inside(kind, "Vec")) {
            (Some(inner), _) => match inside(&inner, "Vec") {
                Some(inner) => Self::SeveralOrNone(inner),
                None => Self::Optional(inner),
            },
            (None, Some(inner)) => Self::Several(inner),
            (None, None) => Self::Required(kind.clone()),
        }
    }
}

/// The type `T` of an `Option<T>`.
fn inside(kind: &TokenStream, outer: &str) -> Option<TokenStream> {
    let tokens: Vec<TokenTree> = kind.clone().into_iter().collect();
    match tokens.as_slice() {
        [first, _, inner @ .., _] if first.to_string() == outer => {
            Some(inner.iter().cloned().collect())
        }
        _ => None,
    }
}

pub fn arguments(item: &Item) -> Result<TokenStream, Failure> {
    let (describe, take) = match &item.body {
        Body::Struct(fields) => {
            let mut describe = code(
                "command.name = ::std::env!(\"CARGO_PKG_NAME\").into();
                command.version = ::std::env!(\"CARGO_PKG_VERSION\");
                command.help = __HELP;",
                &[("__HELP", item.help.clone())],
            );
            describe.extend(describe_fields(fields)?);
            let take = code(
                "::core::result::Result::Ok(Self __TAKE)",
                &[("__TAKE", take_fields(fields))],
            );
            (describe, take)
        }
        Body::Enum(variants) => {
            let (mut describe, mut arms) = (TokenStream::new(), TokenStream::new());
            for (i, variant) in variants.iter().enumerate() {
                let name = snake(&variant.name.to_string()).replace('_', "-");
                describe.extend(code(
                    &format!(
                        "command.commands.push({{
                            let mut command = ::harper_args::Command {{
                                name: {name:?}.into(),
                                help: __HELP,
                                ..::core::default::Default::default()
                            }};
                            __FIELDS
                            command
                        }});"
                    ),
                    &[
                        ("__HELP", variant.help.clone()),
                        ("__FIELDS", describe_fields(&variant.fields)?),
                    ],
                ));
                arms.extend(code(
                    &format!("{i} => Self::{} __TAKE,", variant.name),
                    &[("__TAKE", take_fields(&variant.fields))],
                ));
            }
            let take = code(
                "::core::result::Result::Ok(match given.command() {
                    __ARMS
                    _ => ::core::unreachable!(\"there are no more commands\"),
                })",
                &[("__ARMS", arms)],
            );
            (describe, take)
        }
    };

    Ok(code(
        &format!(
            "#[automatically_derived]
            impl ::harper_args::Arguments for {} {{
                fn describe(command: &mut ::harper_args::Command) {{ __DESCRIBE }}

                fn take(
                    given: &mut ::harper_args::Given,
                ) -> ::core::result::Result<Self, ::std::string::String> {{ __TAKE }}
            }}",
            item.name
        ),
        &[("__DESCRIBE", describe), ("__TAKE", take)],
    ))
}

fn describe_fields(fields: &Fields) -> Result<TokenStream, Failure> {
    let mut out = TokenStream::new();

    for field in fields.as_slice() {
        field.options.allow(&[
            "short",
            "long",
            "required",
            "default",
            "delimiter",
            "conflicts_with",
            "command",
        ])?;

        if field.options.has("command") {
            out.extend(code(
                "<__KIND as ::harper_args::Arguments>::describe(command);",
                &[("__KIND", field.kind.clone())],
            ));
            continue;
        }

        let name = &field.name;
        let short = match field.options.get("short") {
            Some(letter) => letter.chars().next(),
            None if field.options.has("short") => name.chars().next(),
            None => None,
        };
        let has_default = field.options.has("default");
        let (takes, is_required, kind) = match Shape::of(field) {
            Shape::Flag => ("Nothing", false, None),
            Shape::Required(kind) => ("One", !has_default, Some(kind)),
            Shape::Optional(kind) => ("One", false, Some(kind)),
            Shape::Several(kind) | Shape::SeveralOrNone(kind) => {
                ("Several", field.options.has("required"), Some(kind))
            }
        };
        let choices = match kind {
            Some(kind) => code(
                "<__KIND as ::harper_args::Value>::CHOICES",
                &[("__KIND", kind)],
            ),
            None => code("&[]", &[]),
        };
        let default = match field.options.tokens("default") {
            Some(default) => code(
                "::core::option::Option::Some(::core::convert::Into::into(__DEFAULT))",
                &[("__DEFAULT", default)],
            ),
            None => code("::core::option::Option::None", &[]),
        };

        out.extend(code(
            &format!(
                "command.arguments.push(::harper_args::Argument {{
                    name: {name:?},
                    help: __HELP,
                    short: {},
                    long: {},
                    takes: ::harper_args::Takes::{takes},
                    is_required: {is_required},
                    default: __DEFAULT,
                    delimiter: {},
                    conflicts_with: {},
                    choices: __CHOICES,
                }});",
                option(short),
                field.options.has("long"),
                option(field.options.get("delimiter")),
                option(field.options.get("conflicts_with")),
            ),
            &[
                ("__HELP", field.help.clone()),
                ("__DEFAULT", default),
                ("__CHOICES", choices),
            ],
        ));
    }

    Ok(out)
}

fn option(value: Option<impl std::fmt::Debug>) -> String {
    match value {
        Some(value) => format!("::core::option::Option::Some({value:?})"),
        None => "::core::option::Option::None".to_owned(),
    }
}

/// The braces of a struct or variant, with every field taken out of `given`.
fn take_fields(fields: &Fields) -> TokenStream {
    let mut out = String::new();

    for field in fields.as_slice() {
        let name = &field.name;
        let take = if field.options.has("command") {
            "::harper_args::Arguments::take(given)?".to_owned()
        } else {
            match Shape::of(field) {
                Shape::Flag => format!("given.flag({name:?})"),
                Shape::Required(_) => format!("given.required({name:?})?"),
                Shape::Optional(_) => format!("given.one({name:?})?"),
                Shape::Several(_) => format!("given.several({name:?})?"),
                Shape::SeveralOrNone(_) => format!(
                    "::core::option::Option::Some(given.several({name:?})?)
                        .filter(|values| !values.is_empty())"
                ),
            }
        };
        out += &format!("{name}: {take},");
    }

    code(&format!("{{ {out} }}"), &[])
}

pub fn value(item: &Item) -> Result<TokenStream, Failure> {
    item.names_without_fields()?;

    let mut choices = TokenStream::new();
    let mut arms = String::new();
    for variant in item.variants()? {
        let name = snake(&variant.name.to_string()).replace('_', "-");
        choices.extend(code(
            &format!("({name:?}, __HELP),"),
            &[("__HELP", variant.help.clone())],
        ));
        arms += &format!(
            "{name:?} => ::core::result::Result::Ok(Self::{}),",
            variant.name
        );
    }

    Ok(code(
        &format!(
            "#[automatically_derived]
            impl ::harper_args::Value for {} {{
                const CHOICES: &'static [(&'static str, &'static str)] = &[__CHOICES];

                fn read(
                    value: &::std::ffi::OsStr,
                ) -> ::core::result::Result<Self, ::std::string::String> {{
                    match ::harper_args::text(value)? {{
                        {arms}
                        _ => ::core::result::Result::Err(::std::format!(
                            \"this has to be one of {{}}\",
                            Self::CHOICES
                                .iter()
                                .map(|(name, _)| *name)
                                .collect::<::std::vec::Vec<_>>()
                                .join(\", \")
                        )),
                    }}
                }}
            }}",
            item.name
        ),
        &[("__CHOICES", choices)],
    ))
}
