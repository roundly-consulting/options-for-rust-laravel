//! The package's use cases. The manager calls them; call them directly when you need one
//! without the container. Each runs the PHP twin's checks (authorization, validation) itself.

mod check_option;
mod export_options;
mod flush_options_cache;
mod forget_option;
mod import_options;
mod list_options;
mod read_option;
mod write_option;
mod write_option_if_absent;
mod write_options;

pub use check_option::CheckOption;
pub use export_options::ExportOptions;
pub use flush_options_cache::FlushOptionsCache;
pub use forget_option::ForgetOption;
pub use import_options::ImportOptions;
pub use list_options::ListOptions;
pub use read_option::ReadOption;
pub use write_option::WriteOption;
pub use write_option_if_absent::WriteOptionIfAbsent;
pub use write_options::WriteOptions;
