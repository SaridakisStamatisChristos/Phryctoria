//! Errors that the web interface turns into answers.

use crate::{node::NodeError, store::StoreError};

#[derive(Debug)]
pub enum ApiError {
    Bad(String),
    Denied,
    NotFound,
    /// This sender has filed too much.
    TooMany,
    Internal(String),
}
impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        Self::Internal(e.to_string())
    }
}
impl From<NodeError> for ApiError {
    fn from(e: NodeError) -> Self {
        match e {
            NodeError::Store(e) => e.into(),
            e => Self::Bad(e.to_string()),
        }
    }
}
