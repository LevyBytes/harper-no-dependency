//! The `json!` macro, which builds a [`crate::Value`] from JSON-like syntax.
//!
//! Object keys are a single token: a string literal, or any expression in parentheses. Values
//! are `null`, nested arrays or objects, or any serializable expression.

#[macro_export]
macro_rules! json {
    (null) => {
        $crate::Value::Null
    };
    ([]) => {
        $crate::Value::Array(::std::vec::Vec::new())
    };
    ([ $($tt:tt)+ ]) => {
        $crate::Value::Array($crate::json_internal!(@array [] $($tt)+))
    };
    ({}) => {
        $crate::Value::Object($crate::Map::new())
    };
    ({ $($tt:tt)+ }) => {
        $crate::Value::Object($crate::json_internal!(@object [] $($tt)+))
    };
    ($other:expr) => {
        $crate::to_value(&$other).expect("value converts to JSON")
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! json_internal {
    // Arrays: `null` and nested arrays and objects have arms of their own; anything else is
    // parsed as a whole expression before its comma, so commas inside it, as in
    // `HashMap::<String, u8>::new()`, do not split it.
    (@array [$($done:expr,)*]) => {
        ::std::vec![$($done,)*]
    };
    (@array [$($done:expr,)*] null $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@array [$($done,)* $crate::Value::Null,] $($($rest)*)?)
    };
    (@array [$($done:expr,)*] [$($array:tt)*] $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@array [$($done,)* $crate::json!([$($array)*]),] $($($rest)*)?)
    };
    (@array [$($done:expr,)*] {$($object:tt)*} $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@array [$($done,)* $crate::json!({$($object)*}),] $($($rest)*)?)
    };
    (@array [$($done:expr,)*] $value:expr $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@array [$($done,)* $crate::json!($value),] $($($rest)*)?)
    };

    // Objects: read a key and a colon, then the value the same way as an array element.
    (@object [$(($key:expr, $value:expr))*]) => {{
        #[allow(unused_mut)]
        let mut members = $crate::Map::new();
        $( members.insert(::std::string::String::from($key), $value); )*
        members
    }};
    (@object [$($done:tt)*] $key:tt : null $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::Value::Null)] $($($rest)*)?)
    };
    (@object [$($done:tt)*] $key:tt : [$($array:tt)*] $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::json!([$($array)*]))] $($($rest)*)?)
    };
    (@object [$($done:tt)*] $key:tt : {$($object:tt)*} $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::json!({$($object)*}))] $($($rest)*)?)
    };
    (@object [$($done:tt)*] $key:tt : $value:expr $(, $($rest:tt)*)?) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::json!($value))] $($($rest)*)?)
    };
}
