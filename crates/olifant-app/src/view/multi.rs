//! Several connections in one window, listed together in the Explorer like the data sources of
//! an IDE. One connection is active (`Screen::Connected`, the one every other view reads); the
//! others are parked and swapped in when something in them is used or an event for them arrives.

use super::tabs::console_of;
use super::*;
use olifant_engine::console::ConsoleEvent;

/// One line of the Explorer: a row of a connected tree, or a saved connection not connected yet.
pub(super) enum PanelRow {
    Node { owner: SessionId, color: u8, row: crate::tree::Row },
    Conn { profile: Profile, error: Option<String>, connecting: bool },
}

impl AppView {
    fn all_connected(&self) -> impl Iterator<Item = &Connected> {
        let active = match &self.screen {
            Screen::Connected(c) => Some(&**c),
            _ => None,
        };
        active.into_iter().chain(self.parked.iter())
    }

    pub(super) fn is_connected(&self, profile_id: &str) -> bool {
        self.all_connected().any(|c| c.profile.id == profile_id)
    }

    pub(super) fn connected_ids(&self) -> Vec<String> {
        self.all_connected().map(|c| c.profile.id.clone()).collect()
    }

    /// Saved connections in file order, each either its tree (when connected) or one line.
    pub(super) fn panel_rows(&self) -> Vec<PanelRow> {
        let mut ids: Vec<String> = self.store.list().iter().map(|p| p.id.clone()).collect();
        for c in self.all_connected() {
            if !ids.contains(&c.profile.id) {
                ids.push(c.profile.id.clone());
            }
        }
        let mut out = vec![];
        for id in ids {
            if let Some(c) = self.all_connected().find(|c| c.profile.id == id) {
                out.extend(c.tree.rows().into_iter().map(|row| PanelRow::Node { owner: c.session, color: c.profile.color, row }));
            } else if let Some(p) = self.store.get(&id) {
                out.push(PanelRow::Conn { profile: p.clone(), error: self.conn_errors.get(&id).cloned(), connecting: self.pending_conns.iter().any(|(_, q, _)| q.id == id) });
            }
        }
        out
    }

    /// Make `a` the active connection without touching the dialogs and selection of the window.
    pub(super) fn swap_to(&mut self, session: SessionId) {
        if self.session_id() == Some(session) {
            return;
        }
        let Some(pos) = self.parked.iter().position(|c| c.session == session) else { return };
        let next = self.parked.remove(pos);
        if let Screen::Connected(prev) = std::mem::replace(&mut self.screen, Screen::Connected(Box::new(next))) {
            self.parked.push(*prev);
        }
    }

    /// The user turned to another connection: it becomes the active one.
    pub(super) fn activate_session(&mut self, session: SessionId, cx: &mut Context<Self>) {
        if self.session_id() == Some(session) || !self.parked.iter().any(|c| c.session == session) {
            return;
        }
        self.swap_to(session);
        self.rename = None;
        self.overlay = None;
        self.ov_filter = None;
        self.quick_hits.clear();
        self.want_focus = true;
        cx.notify();
    }

    /// Put the most recently parked connection back after an attempt to open another failed or was cancelled.
    pub(super) fn restore_parked(&mut self) {
        if let Some(c) = self.parked.pop() {
            self.screen = Screen::Connected(Box::new(c));
            self.want_focus = true;
        } else {
            self.screen = Screen::Home;
        }
    }

    /// Close the connection of one saved profile, active or parked.
    pub(super) fn close_profile_connection(&mut self, profile_id: &str, cx: &mut Context<Self>) {
        if let Screen::Connected(c) = &self.screen
            && c.profile.id == profile_id
        {
            self.disconnect(cx);
            return;
        }
        if let Some(pos) = self.parked.iter().position(|c| c.profile.id == profile_id) {
            let c = self.parked.remove(pos);
            self.handle.disconnect(c.session);
            cx.notify();
        }
    }

    /// The parked connection an event belongs to, if it is not the active one.
    pub(super) fn parked_owner(&self, ev: &Event) -> Option<SessionId> {
        let s = match ev {
            Event::Databases { session, .. }
            | Event::ServerObjects { session, .. }
            | Event::Activity { session, .. }
            | Event::DbExtras { session, .. }
            | Event::Schemas { session, .. }
            | Event::SchemaObjects { session, .. }
            | Event::Ddl { session, .. }
            | Event::TableDetails { session, .. }
            | Event::QuickOpen { session, .. } => Some(*session),
            Event::Console(ce) => self.console_owner(ce),
            _ => None,
        };
        s.filter(|s| self.parked.iter().any(|c| c.session == *s))
    }

    fn console_owner(&self, ev: &ConsoleEvent) -> Option<SessionId> {
        let by = |f: &dyn Fn(&super::link::Link) -> bool| self.parked.iter().find(|c| c.tabs.iter().any(|t| t.link().is_some_and(f))).map(|c| c.session);
        match ev {
            ConsoleEvent::Opened { request, .. } | ConsoleEvent::OpenFailed { request, .. } => by(&|l| l.open_request == Some(*request)),
            ConsoleEvent::History { .. } => None,
            e => console_of(e).and_then(|id| by(&|l| l.console == Some(id))),
        }
    }
}
