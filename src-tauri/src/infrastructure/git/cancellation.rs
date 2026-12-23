/// Cancellation token is defined in Application so ports do not depend on
/// Infrastructure. Re-exported here for existing Infrastructure call sites.
pub use crate::application::cancellation::CancellationToken;
