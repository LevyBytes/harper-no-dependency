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
        $crate::Value::Array($crate::json_internal!(@array [] () $($tt)+))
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
    // Arrays: gather the tokens of one element until a comma, then convert them.
    (@array [$($done:expr,)*] ()) => {
        ::std::vec![$($done,)*]
    };
    (@array [$($done:expr,)*] ($($current:tt)+)) => {
        ::std::vec![$($done,)* $crate::json!($($current)+)]
    };
    (@array [$($done:expr,)*] ($($current:tt)+) , $($rest:tt)*) => {
        $crate::json_internal!(@array [$($done,)* $crate::json!($($current)+),] () $($rest)*)
    };
    (@array [$($done:expr,)*] ($($current:tt)*) $next:tt $($rest:tt)*) => {
        $crate::json_internal!(@array [$($done,)*] ($($current)* $next) $($rest)*)
    };

    // Objects: read a key and a colon, then gather the value's tokens until a comma.
    (@object [$(($key:expr, $value:expr))*]) => {{
        #[allow(unused_mut)]
        let mut members = $crate::Map::new();
        $( members.insert(::std::string::String::from($key), $value); )*
        members
    }};
    (@object [$($done:tt)*] $key:tt : $($rest:tt)+) => {
        $crate::json_internal!(@value [$($done)*] $key () $($rest)+)
    };
    (@value [$($done:tt)*] $key:tt ($($current:tt)+) , $($rest:tt)*) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::json!($($current)+))] $($rest)*)
    };
    (@value [$($done:tt)*] $key:tt ($($current:tt)+)) => {
        $crate::json_internal!(@object [$($done)* ($key, $crate::json!($($current)+))])
    };
    (@value [$($done:tt)*] $key:tt ($($current:tt)*) $next:tt $($rest:tt)*) => {
        $crate::json_internal!(@value [$($done)*] $key ($($current)* $next) $($rest)*)
    };
}
