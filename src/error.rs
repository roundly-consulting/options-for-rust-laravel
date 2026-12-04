//! The crate's one error type. Messages follow the PHP twin's exceptions, with Rust names.

use laravel::errors::Status;
use laravel::validation::InvalidInput;
use package_toolkit_for_rust_laravel::config::ConfigError;

/// Everything that can go wrong in the crate. The HTTP status applies when a handler returns
/// the error with `?`.
#[derive(Debug, thiserror::Error, Status)]
#[non_exhaustive]
pub enum OptionsError {
    /// No registered option answers to the identifier (PHP: `InvalidOptionClassName`).
    #[error("No option is registered under [{option}].")]
    #[status(404)]
    InvalidOption {
        /// The alias or key that was asked for.
        option: String,
    },

    /// No registered group answers to the identifier (PHP: `InvalidOptionGroup::for`).
    #[error("No option group is registered under [{group}].")]
    #[status(404)]
    InvalidGroup {
        /// The alias or key that was asked for.
        group: String,
    },

    /// A group write named an option the group doesn't hold (`InvalidOptionGroup::unknownKey`).
    #[error("Unknown option key [{key}] for group [{group}].")]
    #[status(422)]
    UnknownGroupKey {
        /// The group's key.
        group: String,
        /// The unknown option key.
        key: String,
    },

    /// An import row or a command value isn't valid (`InvalidOptionPayload`).
    #[error("{message}")]
    #[status(422)]
    InvalidPayload {
        /// What is wrong, in the PHP twin's words.
        message: String,
    },

    /// An owner isn't a registered owner model, has no row, or has a key the `options` table
    /// can't store (PHP: `InvalidOwnerModel`).
    #[error("Invalid option owner [{owner}].")]
    #[status(422)]
    InvalidOwner {
        /// The owner as given.
        owner: String,
    },

    /// The current actor may not read the option (`UnauthorizedOption::read`).
    #[error("Not authorized to read option [{key}].")]
    #[status(403)]
    UnauthorizedRead {
        /// The option's key.
        key: String,
    },

    /// The current actor may not write the option (`UnauthorizedOption::write`).
    #[error("Not authorized to write option [{key}].")]
    #[status(403)]
    UnauthorizedWrite {
        /// The option's key.
        key: String,
    },

    /// The option's `validate` hook refused the value (PHP: a `ValidationException`).
    #[error("{0}")]
    #[status(422)]
    Invalid(InvalidInput),

    /// A value can't be read as, or converted to, the option's type.
    #[error("The value [{value}] cannot be read as [{cast}].")]
    #[status(422)]
    InvalidValue {
        /// The option's cast.
        cast: String,
        /// The value, as given or stored.
        value: String,
    },

    /// A stored value can't be read as the option's type: the row holds something the option no
    /// longer fits (a changed struct, a corrupt or foreign value). A server-side data fault, so
    /// it never carries the value, which may be a decrypted secret.
    #[error("The stored value of option [{key}] cannot be read as [{cast}].")]
    #[status(500)]
    UnreadableValue {
        /// The option's key.
        key: String,
        /// The option's cast.
        cast: String,
    },

    /// The package is misconfigured.
    #[error(transparent)]
    #[status(500)]
    Configuration(#[from] ConfigError),

    /// A framework error: the database, the cache or the encrypter failed.
    #[error("{0}")]
    #[status(500)]
    Framework(laravel::Error),
}

impl From<laravel::Error> for OptionsError {
    fn from(error: laravel::Error) -> Self {
        Self::Framework(error)
    }
}

impl From<InvalidInput> for OptionsError {
    fn from(errors: InvalidInput) -> Self {
        Self::Invalid(errors)
    }
}
