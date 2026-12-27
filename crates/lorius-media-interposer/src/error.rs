/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::{fmt, io};

use crate::FlowId;

#[derive(Debug)]
pub enum Error {
    InvalidFlowId(String),
    InvalidDefinition(String),
    FlowNotFound(FlowId),
    /// No writer owns the flow, or its writer closed it.
    FlowInactive(FlowId),
    WriterExists(FlowId),
    ReadersFull(FlowId),
    /// The shared memory is not the structure this library writes, or does not match the flow
    /// definition.
    InvalidLayout(String),
    Unsupported(&'static str),
    GrainAlreadyOpen,
    IndexNotIncreasing(u64),
    GrainNotReady(u64),
    GrainUnavailable(u64),
    Timeout,
    Detached,
    Io {
        context: String,
        source: io::Error,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn io(context: impl fmt::Display) -> impl FnOnce(io::Error) -> Error {
        move |source| Error::Io {
            context: context.to_string(),
            source,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidFlowId(id) => write!(f, "invalid flow id \"{id}\""),
            Error::InvalidDefinition(msg) => write!(f, "invalid flow definition: {msg}"),
            Error::FlowNotFound(id) => write!(f, "flow {id} not found"),
            Error::FlowInactive(id) => write!(f, "flow {id} has no writer"),
            Error::WriterExists(id) => write!(f, "flow {id} already has a writer"),
            Error::ReadersFull(id) => write!(f, "flow {id} has no free reader entry"),
            Error::InvalidLayout(msg) => write!(f, "invalid shared memory: {msg}"),
            Error::Unsupported(what) => write!(f, "{what} is not supported"),
            Error::GrainAlreadyOpen => f.write_str("another grain is open for writing"),
            Error::IndexNotIncreasing(index) => {
                write!(f, "grain index {index} does not follow the previous one")
            }
            Error::GrainNotReady(index) => write!(f, "grain {index} is not committed yet"),
            Error::GrainUnavailable(index) => write!(f, "grain {index} is no longer available"),
            Error::Timeout => f.write_str("timed out"),
            Error::Detached => f.write_str("reader was detached for holding a grain too long"),
            Error::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
