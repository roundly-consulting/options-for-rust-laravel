//! The owners' key type (the PHP twin's `options.key_type`), chosen at build time because a
//! model's field types can't follow runtime config.

use package_toolkit_for_rust_laravel::reference::RefKey;
#[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
use package_toolkit_for_rust_laravel::reference::parse_int_key;

#[cfg(all(feature = "ulid-keys", feature = "uuid-keys"))]
compile_error!("enable one of the `ulid-keys` and `uuid-keys` features, not both");

/// An owner's key as the `owner_id` column stores it: an integer, or a ULID / UUID with the
/// `ulid-keys` / `uuid-keys` feature (`OPTIONS_KEY_TYPE`).
#[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
pub type OwnerKey = i64;
/// An owner's key (the `ulid-keys` feature), bound and stored lower case as PHP's `HasUlids`
/// writes it.
#[cfg(feature = "ulid-keys")]
pub type OwnerKey = laravel::str::Ulid;
/// An owner's key (the `uuid-keys` feature).
#[cfg(feature = "uuid-keys")]
pub type OwnerKey = laravel::str::Uuid;

/// The owner key type this build stores: `bigint`, `ulid` or `uuid`.
#[must_use]
pub const fn key_type() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ulid"
    } else if cfg!(feature = "uuid-keys") {
        "uuid"
    } else {
        "bigint"
    }
}

/// `key` as this build's owner key, when it is one. An integer key must be canonical: `"05"`,
/// `"+5"` and `" 5"` are refused, so one row never answers to several spellings.
#[must_use]
pub(crate) fn parse(key: &RefKey) -> Option<OwnerKey> {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        match key {
            RefKey::Int(id) => Some(*id),
            RefKey::String(id) => parse_int_key(id),
        }
    }
    // One case, upper or lower, never mixed: a row answers to two spellings at most.
    #[cfg(feature = "ulid-keys")]
    {
        match key {
            RefKey::Int(_) => None,
            RefKey::String(id) => package_toolkit_for_rust_laravel::ulid::parse_one_case(id),
        }
    }
    #[cfg(feature = "uuid-keys")]
    {
        match key {
            RefKey::Int(_) => None,
            RefKey::String(id) => id.parse().ok(),
        }
    }
}

/// A stored owner key as the reference key a [`ModelRef`](crate::ModelRef) carries.
#[must_use]
#[allow(clippy::trivially_copy_pass_by_ref)] // `Copy` only in the default (integer) build
pub(crate) fn to_ref(id: &OwnerKey) -> RefKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        RefKey::Int(*id)
    }
    #[cfg(any(feature = "ulid-keys", feature = "uuid-keys"))]
    {
        RefKey::String(id.to_string())
    }
}

/// A key for a factory row that names no owner.
#[cfg(test)]
#[must_use]
pub(crate) fn placeholder() -> OwnerKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        1
    }
    #[cfg(feature = "ulid-keys")]
    {
        laravel::str::ulid()
    }
    #[cfg(feature = "uuid-keys")]
    {
        laravel::str::uuid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    #[test]
    fn integer_keys_must_be_canonical() {
        assert_eq!(parse(&RefKey::Int(7)), Some(7));
        assert_eq!(parse(&RefKey::String("5".into())), Some(5));
        for spelling in ["05", "+5", " 5", "5 ", "-5", "", "abc", "99999999999999999999"] {
            assert_eq!(parse(&RefKey::String(spelling.into())), None, "{spelling:?}");
        }
        assert_eq!(to_ref(&9), RefKey::Int(9));
        assert_eq!(key_type(), "bigint");
        assert_eq!(placeholder(), 1);
    }

    #[cfg(any(feature = "ulid-keys", feature = "uuid-keys"))]
    #[test]
    fn string_keys_round_trip() {
        let key = placeholder();
        let text = key.to_string();
        assert_eq!(parse(&RefKey::String(text.clone())), Some(key));
        assert_eq!(to_ref(&key), RefKey::String(text));
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!(parse(&RefKey::String("5".into())), None);
    }
}
