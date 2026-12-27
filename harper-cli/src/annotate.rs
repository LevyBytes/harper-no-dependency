use std::borrow::Cow;

use clap::ValueEnum;
use harper_core::{Document, Span, TokenKind, TokenStringExt};
use strum::IntoEnumIterator;

use crate::report::{Color, Label, Report};

/// Represents an annotation.
pub(super) struct Annotation {
    /// The range the annotation covers in the source. For instance, this might be a single word.
    span: Span<char>,
    /// The message displayed by the annotation.
    annotation_text: String,
    /// The color of the annotation.
    color: Color,
}
impl Annotation {
    /// Converts the annotation into a [`Label`].
    #[must_use]
    fn into_label(self) -> Label {
        Label {
            span: self.span.into(),
            message: self.annotation_text,
            color: self.color,
        }
    }

    /// Gets an iterator of [`Annotation`] for a given document. The annotations will be based on
    /// `annotation_type`.
    fn iter_from_document(
        annotation_type: AnnotationType,
        document: &Document,
    ) -> Box<dyn Iterator<Item = Self> + '_> {
        match annotation_type {
            AnnotationType::Upos => Box::new({
                document.tokens().filter_map(|token| {
                    let span = token.span;
                    if let TokenKind::Word(Some(metadata)) = &token.kind {
                        // Only annotate words (with dict word metadata) for `AnnotationType::Upos`.
                        let pos_tag = metadata.pos_tag;
                        Some(Self {
                            span,
                            annotation_text: pos_tag
                                .map_or("NONE".to_owned(), |upos| upos.to_string()),
                            color: pos_tag.map_or(Color::Red, get_color_for_enum_variant),
                        })
                    } else {
                        // Not a word, or a word with no metadata.
                        None
                    }
                })
            }),
            AnnotationType::Chunks => {
                Box::new(document.iter_chunks().enumerate().map(|(i, chunk)| Self {
                    span: chunk.span().unwrap(),
                    annotation_text: i.to_string(),
                    color: get_color_for_index(i),
                }))
            }
        }
    }
}

/// Represents how the tokens should be annotated.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum AnnotationType {
    /// UPOS (part of speech)
    Upos,
    Chunks,
}
impl AnnotationType {
    /// Build a [`Report`] from the provided [`Document`], `input_identifier`, and `report_title`.
    pub(super) fn build_report<'a>(
        &self,
        doc: &Document,
        input_identifier: &'a str,
        report_title: &'a str,
        color: bool,
    ) -> Report<'a> {
        Report {
            title: report_title,
            title_color: Color::Blue,
            source_name: input_identifier,
            color,
            labels: Annotation::iter_from_document(*self, doc)
                .map(Annotation::into_label)
                .collect(),
        }
    }

    /// The title that should be used for the printed output.
    pub(super) fn get_title(&self) -> &'static str {
        match self {
            AnnotationType::Upos => "UPOS Tags",
            AnnotationType::Chunks => "Chunks",
        }
    }

    /// The title that should be used for the printed output, with added tags.
    ///
    /// The tags are used to provide additional information about the output.
    pub(super) fn get_title_with_tags(&self, tags: &[&str]) -> Cow<'static, str> {
        if tags.is_empty() {
            self.get_title().into()
        } else {
            let tags = tags.join(", ");
            (self.get_title().to_owned() + &format!(" ({tags})")).into()
        }
    }
}

/// Colors in an order that makes those next to each other easy to tell apart.
const COLORS: [u8; 64] = [
    206, 112, 159, 210, 117, 164, 94, 145, 192, 99, 149, 196, 103, 178, 81, 131, 182, 89, 136, 210,
    117, 164, 215, 122, 168, 99, 150, 197, 104, 154, 201, 108, 183, 85, 136, 187, 94, 141, 215,
    122, 169, 76, 126, 173, 104, 155, 202, 108, 159, 206, 113, 188, 94, 141, 192, 99, 145, 220,
    127, 174, 81, 131, 178, 109,
];

/// Gets the `Color` for an enum variant.
///
/// A given enum variant's color is consistent, meaning it will not change throughout multiple
/// calls of this function or multiple runs of the application.
#[must_use]
fn get_color_for_enum_variant<T: IntoEnumIterator + PartialEq>(variant_to_color: T) -> Color {
    get_color_for_index(
        T::iter()
            .position(|variant| variant == variant_to_color)
            .unwrap(),
    )
}

/// Gets the `Color` for a numeric index.
///
/// A given index's color is consistent, meaning it will not change throughout multiple calls of
/// this function or multiple runs of the application.
#[must_use]
fn get_color_for_index(idx_to_color: usize) -> Color {
    Color::Fixed(COLORS[idx_to_color % COLORS.len()])
}
