use std::fmt;

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a request ended without an answer. The text is what the user sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// The request was told to end before it was finished, which says nothing about the game.
    Stopped(&'static str),
    /// More than one answer is possible, and a guess could change the wrong character.
    Ambiguous(&'static str),
    /// No open character was found. CK3 may have replaced the objects that led to it before.
    NoCharacter(&'static str),
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stopped(message) | Self::Ambiguous(message) | Self::NoCharacter(message) => {
                message
            }
            Self::Failed(message) => message,
        })
    }
}

impl Error {
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped(_))
    }
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_owned())
    }
}

/// `None` for a candidate that failed, because another one may pass every check. Only an ordinary
/// failure is skipped: an ambiguous answer or a request that was stopped ends as a whole.
pub(crate) fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Failed(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Problems with DNA and with the gene files that give it a meaning.
pub(crate) fn dna_error(problem: impl fmt::Display) -> String {
    format!("Live DNA: {problem}")
}
