//! Raw HTTP and SSE shared by adapters; never a model SDK.
mod sse;
mod transport;
pub use sse::{SseDecoder, SseEvent};
pub use transport::{Auth, HttpConfig, HttpTransport, StreamControl};
