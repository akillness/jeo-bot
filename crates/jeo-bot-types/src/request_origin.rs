//! Who a prompt comes from.
//!
//! `http_origin` flags only say "do not run coding without the owner's confirmation". They
//! cannot tell the signed-in owner from a stranger in a chat channel, so the no-tool rule
//! for chat uses this explicit origin instead.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The person or program that wrote the prompt of a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestOrigin {
    /// The owner on this machine: CLI, TUI, and the owner's own schedules.
    #[default]
    LocalOwner,
    /// The owner in the authenticated Web UI.
    OwnerWebUi,
    /// A program that holds the daemon's bearer token.
    ApiToken,
    /// An HTTP caller that was not proven to be the owner.
    UnauthenticatedHttp,
    /// A Slack or Discord user, or a signed channel webhook.
    Channel,
}

impl RequestOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalOwner => "local_owner",
            Self::OwnerWebUi => "owner_web_ui",
            Self::ApiToken => "api_token",
            Self::UnauthenticatedHttp => "unauthenticated_http",
            Self::Channel => "channel",
        }
    }

    /// Whether chat from this origin may only use adapters that run without any tools.
    ///
    /// The owner (CLI, TUI, schedules, authenticated Web UI) and holders of the owner's
    /// bearer token keep every adapter. Everybody else could steer a CLI agent into reading
    /// files of this machine, even when the agent runs in its read-only mode.
    pub const fn requires_toolless_chat(self) -> bool {
        matches!(self, Self::UnauthenticatedHttp | Self::Channel)
    }
}

impl fmt::Display for RequestOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_untrusted_origins_need_toolless_chat() {
        for owner in [
            RequestOrigin::LocalOwner,
            RequestOrigin::OwnerWebUi,
            RequestOrigin::ApiToken,
        ] {
            assert!(!owner.requires_toolless_chat(), "{owner}");
        }
        for untrusted in [RequestOrigin::UnauthenticatedHttp, RequestOrigin::Channel] {
            assert!(untrusted.requires_toolless_chat(), "{untrusted}");
        }
        assert_eq!(RequestOrigin::default(), RequestOrigin::LocalOwner);
        assert_eq!(
            serde_json::to_string(&RequestOrigin::OwnerWebUi).unwrap(),
            "\"owner_web_ui\""
        );
    }
}
