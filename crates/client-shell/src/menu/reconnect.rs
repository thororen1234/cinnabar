//! Retains a remote destination after its transient join intent is consumed.

use super::MenuRuntime;
use client_state::JoinIntent;
use launcher::menu::disconnect::{DisconnectBody, describe};

pub(super) const FULL_GAME_RETRIES: u8 = 2;

#[derive(Debug)]
struct ServerRoute {
    address: String,
    featured: bool,
    remaining: u8,
}

#[derive(Debug)]
pub(super) struct RetryTarget {
    intent: JoinIntent,
    account_id: Option<String>,
    featured: bool,
    route: Option<ServerRoute>,
}

pub(super) fn full_game(error: &str) -> bool {
    const FULL: &str = "disconnectionScreen.serverFull";
    match describe(error).body {
        DisconnectBody::Key(key) => key == FULL,
        DisconnectBody::Server(message) => {
            let Ok(spans) = ui::parse_bedrock_text(&message, message.len()) else {
                return false;
            };
            let text = spans.plain_text();
            let text = text.trim();
            matches!(text, FULL | "This game is full")
                || text
                    .strip_prefix("Kicked whilst connecting to ")
                    .and_then(|rest| rest.strip_suffix(": This game is full"))
                    .is_some_and(|id| !id.is_empty() && !id.contains([':', '\n', '\r']))
        }
    }
}

impl MenuRuntime {
    /// Returns the selected destination retained across the current join.
    pub(super) fn presence_address(&self) -> Option<&str> {
        self.play
            .retry_target
            .as_ref()
            .map(|target| target.intent.address.as_str())
    }

    /// Retains the selected card's featured status without mapping server identities.
    pub(super) fn presence_is_featured(&self) -> bool {
        self.play
            .retry_target
            .as_ref()
            .is_some_and(|target| target.featured)
    }

    pub(super) fn request_server_connect(&mut self, address: String, featured: bool) {
        self.queue_server_route(ServerRoute {
            address,
            featured,
            remaining: FULL_GAME_RETRIES,
        });
    }

    fn queue_server_route(&mut self, route: ServerRoute) {
        self.request_connect(route.address.clone());
        if self
            .play
            .intents
            .join
            .as_ref()
            .is_some_and(|intent| intent.address == route.address)
            && let Some(target) = self.play.retry_target.as_mut()
        {
            target.featured = route.featured;
            target.route = Some(route);
        }
    }

    pub(super) fn clear_server_route(&mut self) {
        if let Some(target) = &mut self.play.retry_target {
            target.route = None;
        }
    }

    pub(super) fn retry_full_game(&mut self, error: &str) -> bool {
        if !self.play.session.connecting
            || self.play.intents.join.is_some()
            || self.play.intents.disconnect
            || self.external.is_some()
            || !self.retry_account_matches()
            || !full_game(error)
        {
            return false;
        }
        let Some(target) = self.play.retry_target.as_mut() else {
            return false;
        };
        let Some(mut route) = target.route.take_if(|route| route.remaining > 0) else {
            return false;
        };
        route.remaining -= 1;
        self.queue_server_route(route);
        self.play.intents.join.is_some()
    }

    /// Prevents retrying the old server when a transfer cannot be followed safely.
    pub fn clear_retry_target(&mut self) {
        self.play.retry_target = None;
    }

    /// Remembers the actual selected destination, including automatic transfer replacements.
    pub fn remember_retry_target(&mut self, intent: &JoinIntent) {
        let previous = self.play.retry_target.take().filter(|target| {
            target.intent.address == intent.address && !intent.requires_server_trust
                || target.account_id == self.catalog.feeds.account_active_id
                    && target.intent.auth_cache == intent.auth_cache
        });
        self.play.retry_target = (!intent.local_world).then(|| RetryTarget {
            intent: intent.clone(),
            account_id: self.catalog.feeds.account_active_id.clone(),
            featured: previous
                .as_ref()
                .is_some_and(|target| target.intent.address == intent.address && target.featured),
            route: previous.and_then(|target| target.route),
        });
    }

    /// Retry is available only for a failed remote session under the same account.
    pub(super) fn can_reconnect(&self) -> bool {
        self.launcher
            && self.play.disconnect_message.is_some()
            && !self.is_connecting()
            && self.retry_account_matches()
    }

    fn retry_account_matches(&self) -> bool {
        !self.play.local_world_joined
            && !self.account_change_pending()
            && self.play.retry_target.as_ref().is_some_and(|target| {
                target.account_id == self.catalog.feeds.account_active_id
                    && target.intent.auth_cache == self.launcher_auth_cache()
            })
    }

    /// Queues another normal join without replacing its remembered launcher origin.
    pub(super) fn reconnect(&mut self) {
        if !self.can_reconnect()
            || !self
                .focus_actions()
                .contains(&launcher::menu::MenuAction::Reconnect)
        {
            return;
        }
        let target = self.play.retry_target.as_ref().unwrap();
        if let Some(route) = &target.route
            && self
                .play
                .disconnect_message
                .as_deref()
                .is_some_and(full_game)
        {
            self.request_server_connect(route.address.clone(), route.featured);
        } else {
            self.request_connect_with_trust(
                target.intent.address.clone(),
                target.intent.requires_server_trust,
            );
        }
        self.nav.focused = 0;
        self.nav.hovered = None;
    }

    /// Acknowledges the failure and returns to its origin without retaining a retry action.
    pub(super) fn dismiss_disconnect(&mut self) {
        self.play.disconnect_message = None;
        self.play.retry_target = None;
        self.show_session_origin(self.nav.screen);
    }
}
