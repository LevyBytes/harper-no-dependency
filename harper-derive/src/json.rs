//! The derives of the traits of `harper-json`, whose documentation has the options.
//!
//! The code reads and writes a value field by field. Every field that takes part has a variable
//! `field_0`, `field_1` and so on.

use proc_macro::TokenStream;

use crate::item::{Body, Failure, Field, Fields, Item, Options, Variant, mentions};
use crate::{code, snake};

/// How the name and the content of a variant are put together.
enum Form {
    /// `{"Name": content}`, or only the name when there is no content.
    Named,
    /// An object that is the content with the name in it.
    Tagged(String),
    /// An object of the name and the content.
    TaggedContent(String, String),
    /// Only the content.
    Untagged,
}

impl Form {
    fn of(options: &Options) -> Self {
        match (options.get("tag"), options.get("content")) {
            (Some(tag), Some(content)) => Self::TaggedContent(tag, content),
            (Some(tag), None) => Self::Tagged(tag),
            _ if options.has("untagged") => Self::Untagged,
            _ => Self::Named,
        }
    }
}

pub fn serialize(item: &Item) -> Result<TokenStream, Failure> {
    check_options(item)?;

    let body = match &item.body {
        Body::Struct(fields) => format!(
            "let Self {} = self; {}",
            pattern(fields),
            write_content(fields, item)?
        ),
        Body::Enum(variants) => {
            let mut arms = String::new();
            for variant in variants {
                let name = name_of_variant(variant, item);
                let content = write_content(&variant.fields, item)?;
                let has_content = !matches!(variant.fields, Fields::None);
                let write = match Form::of(&item.options) {
                    Form::Named if has_content => {
                        format!("writer.variant_with({name:?}, |writer| {{ {content} }});")
                    }
                    Form::Named => format!("writer.variant({name:?});"),
                    Form::Tagged(tag) if has_content => {
                        format!("writer.tagged({tag:?}, {name:?}, |writer| {{ {content} }});")
                    }
                    Form::TaggedContent(tag, key) if has_content => format!(
                        "let mut object = writer.object();
                        object.field({tag:?}, {name:?});
                        object.field_with({key:?}, |writer| {{ {content} }});
                        object.end();"
                    ),
                    Form::Tagged(tag) | Form::TaggedContent(tag, _) => {
                        format!("writer.tagged({tag:?}, {name:?}, |writer| writer.object().end());")
                    }
                    Form::Untagged => content,
                };
                arms += &format!(
                    "Self::{} {} => {{ {write} }}",
                    variant.name,
                    pattern(&variant.fields)
                );
            }
            format!("match self {{ {arms} }}")
        }
    };

    Ok(implement(
        item,
        "Serialize",
        "",
        &format!("fn serialize(&self, writer: &mut ::harper_json::Writer) {{ {body} }}"),
    ))
}

pub fn deserialize(item: &Item) -> Result<TokenStream, Failure> {
    check_options(item)?;

    let body = match &item.body {
        Body::Struct(fields) => format!(
            "::core::result::Result::Ok({})",
            read_content("Self", fields, item)?
        ),
        Body::Enum(variants) => {
            let form = Form::of(&item.options);
            let method = match &form {
                Form::Named => "variant(".to_owned(),
                Form::Tagged(tag) => format!("tagged({tag:?},"),
                Form::TaggedContent(tag, key) => format!("tagged_content({tag:?}, {key:?},"),
                Form::Untagged => {
                    return Err((
                        "an enum that is `untagged` can only be written".into(),
                        item.name.span(),
                    ));
                }
            };

            let mut arms = String::new();
            let mut names = Vec::new();
            for variant in variants {
                let name = name_of_variant(variant, item);
                let path = format!("Self::{}", variant.name);
                let read = match (&form, &variant.fields) {
                    // The members that belong to no field are ignored here, as in a struct.
                    (Form::Tagged(_), Fields::None) => format!("{{ reader.skip()?; {path} }}"),
                    (_, fields) => read_content(&path, fields, item)?,
                };
                arms += &format!("{name:?} => {read},");
                names.push(format!("`{name}`"));
            }

            format!(
                "reader.{method} |name, reader| ::core::result::Result::Ok(match name {{
                    {arms}
                    _ => return ::core::result::Result::Err(reader.error(
                        ::std::format!(\"unknown variant `{{name}}`, expected {{}}\", {:?})
                    )),
                }}))",
                names.join(", ")
            )
        }
    };

    Ok(implement(
        item,
        "Deserialize",
        "'de",
        &format!(
            "fn deserialize(reader: &mut ::harper_json::Reader<'de>)
                -> ::harper_json::Result<Self> {{ {body} }}"
        ),
    ))
}

fn check_options(item: &Item) -> Result<(), Failure> {
    let check_fields = |fields: &Fields| {
        fields.as_slice().iter().try_for_each(|field| {
            field
                .options
                .allow(&["rename", "default", "skip", "skip_none"])
        })
    };

    match &item.body {
        Body::Struct(fields) => {
            item.options.allow(&["rename_all", "skip_none"])?;
            check_fields(fields)
        }
        Body::Enum(variants) => {
            item.options
                .allow(&["rename_all", "tag", "content", "untagged"])?;
            variants.iter().try_for_each(|variant| {
                variant.options.allow(&["rename"])?;
                check_fields(&variant.fields)
            })
        }
    }
}

/// The fields that take part, with their numbers.
fn used(fields: &Fields) -> impl Iterator<Item = (usize, &Field)> {
    fields
        .as_slice()
        .iter()
        .enumerate()
        .filter(|(_, field)| !field.options.has("skip"))
}

/// `{ name: field_0, .. }`, which fits every kind of struct and variant.
fn pattern(fields: &Fields) -> String {
    let names: String = used(fields)
        .map(|(i, field)| format!("{}: field_{i},", field.name))
        .collect();
    format!("{{ {names} .. }}")
}

/// Statements that write the fields to `writer` as one value.
fn write_content(fields: &Fields, item: &Item) -> Result<String, Failure> {
    let Fields::Named(_) = fields else {
        return Ok(match only_field(fields, item)? {
            Some(i) => format!("::harper_json::Serialize::serialize(field_{i}, writer);"),
            None => "writer.null();".to_owned(),
        });
    };

    let mut code = "let mut object = writer.object();".to_owned();
    for (i, field) in used(fields) {
        let write = format!("object.field({:?}, field_{i});", name_of_field(field, item));
        let is_option = matches!(
            field.kind.clone().into_iter().next(),
            Some(proc_macro::TokenTree::Ident(first)) if first.to_string() == "Option"
        );
        let skips_none = field.options.has("skip_none") || item.options.has("skip_none");
        if skips_none && is_option {
            code += &format!("if field_{i}.is_some() {{ {write} }}");
        } else {
            code += &write;
        }
    }
    code += "object.end();";
    Ok(code)
}

/// An expression that reads one value from `reader` and gives the struct or variant `path`.
fn read_content(path: &str, fields: &Fields, item: &Item) -> Result<String, Failure> {
    let Fields::Named(all) = fields else {
        return Ok(match only_field(fields, item)? {
            Some(i) => {
                format!("{path} {{ {i}: ::harper_json::Deserialize::deserialize(reader)? }}")
            }
            None => format!("{{ reader.null()?; {path} }}"),
        });
    };

    let (mut variables, mut arms, mut values) = (String::new(), String::new(), String::new());
    for (i, field) in all.iter().enumerate() {
        let name = &field.name;
        if field.options.has("skip") {
            values += &format!("{name}: ::core::default::Default::default(),");
            continue;
        }

        let key = name_of_field(field, item);
        variables += &format!("let mut field_{i} = ::core::option::Option::None;");
        arms += &format!("{key:?} => reader.member(&mut field_{i}, {key:?}),");
        values += &if field.options.has("default") {
            format!("{name}: field_{i}.unwrap_or_default(),")
        } else {
            format!(
                "{name}: match field_{i} {{
                    ::core::option::Option::Some(value) => value,
                    ::core::option::Option::None => reader.missing({key:?})?,
                }},"
            )
        };
    }

    Ok(format!(
        "{{
            {variables}
            reader.object(|key, reader| match &*key {{ {arms} _ => reader.skip(), }})?;
            {path} {{ {values} }}
        }}"
    ))
}

/// The number of the one unnamed field, or nothing when there are no fields.
fn only_field(fields: &Fields, item: &Item) -> Result<Option<usize>, Failure> {
    match fields.as_slice() {
        [] => Ok(None),
        [field] if !field.options.has("skip") => Ok(Some(0)),
        _ => Err((
            "several unnamed fields are not supported".into(),
            item.name.span(),
        )),
    }
}

fn name_of_field(field: &Field, item: &Item) -> String {
    let name = field.name.trim_start_matches("r#");
    match (field.options.get("rename"), &item.body) {
        (Some(name), _) => name,
        (None, Body::Struct(_)) => rename(name, &item.options),
        (None, Body::Enum(_)) => name.to_owned(),
    }
}

fn name_of_variant(variant: &Variant, item: &Item) -> String {
    match variant.options.get("rename") {
        Some(name) => name,
        None => rename(&variant.name.to_string(), &item.options),
    }
}

fn rename(name: &str, options: &Options) -> String {
    match options.get("rename_all").as_deref() {
        Some("camelCase") => {
            let mut out = String::new();
            for word in snake(name).split('_') {
                let mut letters = word.chars();
                match letters.next() {
                    Some(first) if !out.is_empty() => out.extend(first.to_uppercase()),
                    Some(first) => out.push(first),
                    None => {}
                }
                out.push_str(letters.as_str());
            }
            out
        }
        Some("snake_case") => snake(name),
        _ => name.to_owned(),
    }
}

/// The implementation of a trait, whose lifetime outlives those of the type. A type parameter needs
/// the trait only where a field uses it.
fn implement(item: &Item, name: &str, lifetime: &str, body: &str) -> TokenStream {
    let mut declared = TokenStream::new();
    let mut used_parameters = TokenStream::new();
    let mut lifetimes = Vec::new();
    let mut types = Vec::new();
    let comma: TokenStream = code(",", &[]);

    for parameter in &item.parameters {
        declared.extend(parameter.declared.clone());
        declared.extend(comma.clone());
        used_parameters.extend(parameter.used.clone());
        used_parameters.extend(comma.clone());

        let name = parameter.used.to_string();
        if name.starts_with('\'') {
            lifetimes.push(name);
        } else {
            types.push(name);
        }
    }

    let mut bounds = TokenStream::new();
    let mut last = None;
    for token in item.bounds.clone() {
        last = Some(token.to_string());
        bounds.extend([token]);
    }
    if last.is_some_and(|last| last != ",") {
        bounds.extend(comma.clone());
    }

    let of_trait = if lifetime.is_empty() {
        format!("::harper_json::{name}")
    } else {
        format!("::harper_json::{name}<{lifetime}>")
    };
    let all_fields: Vec<&Fields> = match &item.body {
        Body::Struct(fields) => vec![fields],
        Body::Enum(variants) => variants.iter().map(|variant| &variant.fields).collect(),
    };
    for (_, field) in all_fields.into_iter().flat_map(used) {
        if types.iter().any(|name| mentions(&field.kind, name)) {
            bounds.extend(code(
                &format!("__KIND: {of_trait},"),
                &[("__KIND", field.kind.clone())],
            ));
        }
    }

    let own_lifetime = match (lifetime, lifetimes.join(" + ")) {
        ("", _) => String::new(),
        (own, outlived) if outlived.is_empty() => format!("{own},"),
        (own, outlived) => format!("{own}: {outlived},"),
    };
    code(
        &format!(
            "#[automatically_derived]
            impl<{own_lifetime} __DECLARED> {of_trait} for {}<__USED> where __BOUNDS {{ {body} }}",
            item.name
        ),
        &[
            ("__DECLARED", declared),
            ("__USED", used_parameters),
            ("__BOUNDS", bounds),
        ],
    )
}
