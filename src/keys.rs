//! The two key axes of the PHP twin, each chosen at build time because a model's field types
//! can't follow runtime config:
//!
//! - `credits.key_type` (`CREDITS_KEY_TYPE`): the owners' `creditable_id` columns, in all four
//!   tables. The `uuid-keys` / `ulid-keys` feature.
//! - `credits.primary_key_type` (`CREDITS_PRIMARY_KEY_TYPE`): the package's own ids
//!   (`credits.id`, `credit_holds.id`) and the columns pointing at them (`credit_id`,
//!   `origin_hold_id`). The `uuid-ids` / `ulid-ids` feature.
//!
//! The two are independent, as in PHP: uuid users holding credits under bigint ledger ids is an
//! ordinary setup.

use package_toolkit_for_rust_laravel::reference::RefKey;

#[cfg(all(feature = "ulid-keys", feature = "uuid-keys"))]
compile_error!("enable one of the `ulid-keys` and `uuid-keys` features, not both");

#[cfg(all(feature = "ulid-ids", feature = "uuid-ids"))]
compile_error!("enable one of the `ulid-ids` and `uuid-ids` features, not both");

/// An owner's key as the `creditable_id` columns store it: an integer, or a ULID / UUID with
/// the `ulid-keys` / `uuid-keys` feature (`CREDITS_KEY_TYPE`).
#[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
pub type HostKey = i64;
/// An owner's key (the `ulid-keys` feature): the toolkit's `LowerUlid`, bound and stored lower
/// case as PHP's `HasUlids` writes it.
#[cfg(feature = "ulid-keys")]
pub type HostKey = package_toolkit_for_rust_laravel::ulid::LowerUlid;
/// An owner's key (the `uuid-keys` feature).
#[cfg(feature = "uuid-keys")]
pub type HostKey = laravel::str::Uuid;

/// The key of a ledger row or a hold: an auto-incrementing integer, or a ULID / version 7 UUID
/// with the `ulid-ids` / `uuid-ids` feature (`CREDITS_PRIMARY_KEY_TYPE`).
#[cfg(not(any(feature = "ulid-ids", feature = "uuid-ids")))]
pub type CreditId = i64;
/// The key of a ledger row or a hold (the `ulid-ids` feature): the toolkit's `LowerUlid`, stored
/// lower case as PHP's `HasUlids` writes it.
#[cfg(feature = "ulid-ids")]
pub type CreditId = package_toolkit_for_rust_laravel::ulid::LowerUlid;
/// The key of a ledger row or a hold (the `uuid-ids` feature).
#[cfg(feature = "uuid-ids")]
pub type CreditId = laravel::str::Uuid;

/// The owner key type this build stores (`bigint`, `ulid` or `uuid`): what `CREDITS_KEY_TYPE`
/// must say.
#[must_use]
pub const fn host_key_type() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ulid"
    } else if cfg!(feature = "uuid-keys") {
        "uuid"
    } else {
        "bigint"
    }
}

/// The id type this build stores for the package's own rows (`bigint`, `ulid` or `uuid`): what
/// `CREDITS_PRIMARY_KEY_TYPE` must say.
#[must_use]
pub const fn primary_key_type() -> &'static str {
    if cfg!(feature = "ulid-ids") {
        "ulid"
    } else if cfg!(feature = "uuid-ids") {
        "uuid"
    } else {
        "bigint"
    }
}

/// The owner key type in an error message: `integer`, `ULID` or `UUID`.
#[must_use]
pub(crate) const fn described() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ULID"
    } else if cfg!(feature = "uuid-keys") {
        "UUID"
    } else {
        "integer"
    }
}

/// `key` as this build's owner key, only in a canonical spelling: an integer as `5` or `"5"`
/// (never `"05"`, `"+5"` or `" 5"`), a UUID in lowercase hyphenated form (what PHP's
/// `Str::uuid7()` stores), a ULID in its 26 characters all lower case (what PHP's `HasUlids` and
/// this build store) or all upper case, never mixed. Every spelling binds as the stored key.
#[must_use]
pub(crate) fn parse(key: &RefKey) -> Option<HostKey> {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        key.as_int()
    }
    #[cfg(feature = "uuid-keys")]
    {
        let RefKey::String(text) = key else {
            return None;
        };
        let parsed: HostKey = text.parse().ok()?;
        (parsed.to_string() == *text).then_some(parsed)
    }
    #[cfg(feature = "ulid-keys")]
    {
        let RefKey::String(text) = key else {
            return None;
        };
        let parsed: HostKey = text.parse().ok()?;
        (parsed.to_string() == *text || parsed.to_string().to_ascii_uppercase() == *text).then_some(parsed)
    }
}

/// A stored owner key as the reference key a model carries.
#[must_use]
#[allow(clippy::trivially_copy_pass_by_ref)] // a reference keeps one signature for every key type
pub(crate) fn to_ref(id: &HostKey) -> RefKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        RefKey::Int(*id)
    }
    #[cfg(any(feature = "ulid-keys", feature = "uuid-keys"))]
    {
        RefKey::String(id.to_string())
    }
}

/// The owner a factory row gets when none is named: `1`, or a fresh string key.
#[must_use]
pub(crate) fn placeholder_owner() -> HostKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        1
    }
    #[cfg(feature = "ulid-keys")]
    {
        HostKey::generate()
    }
    #[cfg(feature = "uuid-keys")]
    {
        laravel::str::uuid7()
    }
}

/// A key for a row the [`CreditsFake`](crate::CreditsFake) made and never saves: on an integer
/// build the next negative key (`last` counts down), so it never names a saved row; on a string
/// build a fresh ULID / UUID.
pub(crate) fn unsaved_id(last: &mut i64) -> CreditId {
    *last -= 1;
    #[cfg(not(any(feature = "ulid-ids", feature = "uuid-ids")))]
    {
        *last
    }
    #[cfg(feature = "ulid-ids")]
    {
        CreditId::generate()
    }
    #[cfg(feature = "uuid-ids")]
    {
        laravel::str::uuid7()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    #[test]
    fn integer_owner_keys_are_canonical() {
        assert_eq!(parse(&RefKey::Int(7)), Some(7));
        assert_eq!(parse(&RefKey::String("7".into())), Some(7));
        for spelling in ["05", "+5", " 5", "-5", "abc", "9223372036854775808"] {
            assert_eq!(parse(&RefKey::String(spelling.into())), None, "{spelling}");
        }
        assert_eq!(to_ref(&9), RefKey::Int(9));
        assert_eq!(placeholder_owner(), 1);
        assert_eq!((host_key_type(), described()), ("bigint", "integer"));
    }

    #[cfg(feature = "uuid-keys")]
    #[test]
    fn uuid_owner_keys_are_canonical() {
        let spelled = "0193b6a2-6f1e-7c3a-9d2b-4c5e6f708192";
        let parsed = parse(&RefKey::String(spelled.into()));
        assert_eq!(parsed.map(|id| id.to_string()).as_deref(), Some(spelled));
        assert_eq!(parse(&RefKey::String(spelled.to_uppercase())), None);
        assert_eq!(parse(&RefKey::String(spelled.replace('-', ""))), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("uuid", "UUID"));
        assert_eq!(parsed.map(|id| to_ref(&id)), Some(RefKey::String(spelled.into())));
        assert_ne!(placeholder_owner(), placeholder_owner());
    }

    #[cfg(feature = "ulid-keys")]
    #[test]
    fn ulid_owner_keys_are_canonical() {
        let spelled = "01HZY3M5Q8V2N4K6R9T0W1X2Y3";
        let parsed = parse(&RefKey::String(spelled.into()));
        // Stored and printed lower case, as PHP's `HasUlids` writes it: the same key.
        assert_eq!(parsed.map(|id| id.to_string()), Some(spelled.to_lowercase()));
        assert_eq!(parse(&RefKey::String(spelled.to_lowercase())), parsed);
        assert_eq!(parse(&RefKey::String("01HZY3M5Q8V2N4K6R9T0W1x2y3".into())), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("ulid", "ULID"));
        assert_eq!(
            parsed.map(|id| to_ref(&id)),
            Some(RefKey::String(spelled.to_lowercase()))
        );
        assert_ne!(placeholder_owner(), placeholder_owner());
    }

    #[test]
    fn unsaved_ids_never_repeat() {
        let mut last = 0;
        let first = unsaved_id(&mut last);
        let second = unsaved_id(&mut last);
        assert_ne!(first, second);
        if primary_key_type() == "bigint" {
            assert_eq!(first.to_string(), "-1");
            assert_eq!(second.to_string(), "-2");
        }
    }

    #[test]
    fn the_key_types_name_the_build() {
        assert!(matches!(primary_key_type(), "bigint" | "uuid" | "ulid"));
        assert!(matches!(host_key_type(), "bigint" | "uuid" | "ulid"));
    }
}
