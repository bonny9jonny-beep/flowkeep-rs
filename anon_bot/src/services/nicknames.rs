use crate::{db::users::PublicProfile, error::AppError};

const MIN_LEN: usize = 3;
const MAX_LEN: usize = 24;
const MAX_BIO_LEN: usize = 160;
const MAX_ALIAS_LEN: usize = 32;

const RESERVED: &[&str] = &[
    "admin",
    "administrator",
    "anon",
    "anonymous",
    "bot",
    "moderator",
    "moderation",
    "staff",
    "support",
    "system",
    "telegram",
];

pub fn validate_nickname(input: &str) -> Result<String, AppError> {
    let value = input.trim();
    validate_label(value, "nickname")?;
    Ok(value.to_owned())
}

pub fn validate_tag(input: &str) -> Result<String, AppError> {
    let mut value = input.trim();
    value = value.strip_prefix('@').unwrap_or(value);
    if let Some(inner) = value
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    {
        value = inner;
    }
    validate_label(value, "tag")?;
    Ok(value.to_owned())
}

pub fn validate_bio(input: &str) -> Result<String, AppError> {
    let value = input.trim();
    if value.chars().count() > MAX_BIO_LEN {
        return Err(AppError::InvalidInput(format!(
            "bio must contain at most {MAX_BIO_LEN} characters"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(
            "bio contains control characters".to_owned(),
        ));
    }
    Ok(value.to_owned())
}

pub fn validate_alias(input: &str) -> Result<String, AppError> {
    let value = input.trim();
    if value.is_empty() || value.chars().count() > MAX_ALIAS_LEN {
        return Err(AppError::InvalidInput(format!(
            "local alias must contain 1..={MAX_ALIAS_LEN} characters"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(
            "local alias contains control characters".to_owned(),
        ));
    }
    Ok(value.to_owned())
}

pub fn display_name(profile: &PublicProfile) -> String {
    format!("{} [@{}]", profile.nickname, profile.tag)
}

fn validate_label(value: &str, field: &str) -> Result<(), AppError> {
    let length = value.chars().count();
    if !(MIN_LEN..=MAX_LEN).contains(&length) {
        return Err(AppError::InvalidInput(format!(
            "{field} must contain {MIN_LEN}..={MAX_LEN} characters"
        )));
    }
    if !value
        .chars()
        .all(|character| character.is_alphanumeric() || character == '_' || character == '-')
    {
        return Err(AppError::InvalidInput(format!(
            "{field} contains unsupported characters"
        )));
    }
    if RESERVED.contains(&value.to_lowercase().as_str()) {
        return Err(AppError::InvalidInput(format!("{field} is reserved")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_accepts_supported_wrappers() {
        assert_eq!(validate_tag("@ghost_09").ok().as_deref(), Some("ghost_09"));
        assert_eq!(validate_tag("[night]").ok().as_deref(), Some("night"));
    }

    #[test]
    fn reserved_and_empty_labels_are_rejected() {
        assert!(validate_nickname("admin").is_err());
        assert!(validate_tag("@").is_err());
        assert!(validate_nickname("two words").is_err());
    }

    #[test]
    fn bio_and_alias_have_length_limits() {
        assert!(validate_bio(&"x".repeat(161)).is_err());
        assert!(validate_alias("").is_err());
        assert!(validate_alias(&"x".repeat(33)).is_err());
    }
}
