use std::collections::BTreeMap;

use harper_derive::{AsName, DisplayName, FromName, Is, Variants};

/// Has every form of a variant, and types with commas and arrows of their own.
#[derive(Debug, Default, Is)]
#[allow(dead_code)]
pub(crate) enum Node {
    /// Has a comment.
    #[default]
    Whitespace,
    UPOSSet(Vec<u8>),
    ExprRef(BTreeMap<String, Vec<(u8, u8)>>),
    Pair(u8, Option<Box<Node>>),
    Call(#[allow(unused)] fn(u8, u8) -> Option<u8>, u8),
    DeclareVariable {
        name: String,
    },
    X,
    ABTest,
    Http2(()),
}

#[test]
fn tells_variants_apart() {
    assert!(Node::default().is_whitespace());
    assert!(Node::UPOSSet(vec![]).is_upos_set());
    assert!(Node::Pair(1, None).is_pair());
    assert!(
        Node::DeclareVariable {
            name: String::new()
        }
        .is_declare_variable()
    );
    assert!(Node::X.is_x());
    assert!(Node::ABTest.is_ab_test());
    assert!(Node::Http2(()).is_http2());

    assert!(!Node::X.is_whitespace());
    assert!(!Node::X.is_declare_variable());
    assert!(!Node::X.is_pair());
}

#[test]
fn borrows_fields() {
    let mut node = Node::UPOSSet(vec![1]);
    node.as_mut_upos_set().unwrap().push(2);
    assert_eq!(node.as_upos_set(), Some(&vec![1, 2]));
    assert_eq!(node.as_expr_ref(), None);
    assert!(node.as_mut_pair().is_none());

    let mut pair = Node::Pair(3, Some(Box::new(Node::X)));
    *pair.as_mut_pair().unwrap().0 = 4;
    let (number, inner) = pair.as_pair().unwrap();
    assert_eq!(*number, 4);
    assert!(inner.as_ref().unwrap().is_x());

    let call = Node::Call(u8::checked_add, 7);
    let (add, number) = call.as_call().unwrap();
    assert_eq!(add(*number, 1), Some(8));
}

#[derive(AsName, Clone, Copy, Debug, DisplayName, Eq, FromName, PartialEq, Variants)]
#[repr(u8)]
enum Tag {
    /// Has a number.
    ADJ = 1 << 3,
    PROPN = { 1 + 2 },
    #[allow(unused)]
    Other,
}

#[test]
fn names_go_both_ways() {
    assert_eq!(Tag::COUNT, 3);
    assert_eq!(Tag::VARIANTS, [Tag::ADJ, Tag::PROPN, Tag::Other]);

    for (tag, name) in Tag::iter().zip(["ADJ", "PROPN", "Other"]) {
        assert_eq!(tag.to_string(), name);
        assert_eq!(tag.as_ref(), name);
        assert_eq!(name.parse(), Ok(tag));
    }
    assert_eq!(format!("[{:>6}]", Tag::ADJ), "[   ADJ]");

    for name in ["", "adj", "ADJ ", "Nothing"] {
        assert_eq!(name.parse::<Tag>(), Err("not the name of a Tag"));
    }
}
