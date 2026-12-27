/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fmt;

use crate::NodeId;

#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The node is not in the section, or was removed. Nodes of two sections are connected
    /// through a [`bridge`](crate::bridge()).
    NotInSection(NodeId),
    /// More nodes are connected to this one than it takes.
    TooManyInputs(NodeId),
    Cycle,
    /// The section has no such end: an output, or an input.
    NoSuchEnd(&'static str),
    InvalidConfig(&'static str),
    /// The graph of the section is gone.
    Closed,
    Timeout,
    System {
        context: String,
        message: String,
    },
    #[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
    Flow(lorius_media_interposer::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotInSection(_) => {
                f.write_str("the node is not in this section; a bridge connects two sections")
            }
            Error::TooManyInputs(_) => f.write_str("more is connected to a node than it takes"),
            Error::Cycle => f.write_str("the connections go in a circle"),
            Error::NoSuchEnd(end) => write!(f, "the section has no {end}"),
            Error::InvalidConfig(what) => f.write_str(what),
            Error::Closed => f.write_str("the graph is gone"),
            Error::Timeout => f.write_str("timed out"),
            Error::System { context, message } => write!(f, "{context} failed: {message}"),
            #[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
            Error::Flow(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
impl From<lorius_media_interposer::Error> for Error {
    fn from(e: lorius_media_interposer::Error) -> Self {
        Error::Flow(e)
    }
}
