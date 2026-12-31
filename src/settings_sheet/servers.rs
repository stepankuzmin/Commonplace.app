//! The MCP servers whose tools the model may use: what became of each, and a field for the address of another one.

use super::Sheet;
use crate::{
    ai::{Stop, client::Problem},
    controls::{self, quiet_as},
    settings::servers,
    theme::{MEDIUM, Theme},
};
use futures::StreamExt;
use gpui::{App, AppContext, Context, Div, Entity, Focusable, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder, px};
use gpui_base::input::{InputEvent, InputState};

pub(super) struct Pane {
    rows: Vec<Row>,
    address: Entity<InputState>,
    adding: Option<Adding>,
    /// Why the last server could not be added.
    pub problem: String,
    _events: Subscription,
}

struct Row {
    address: String,
    name: String,
    state: State,
    _look: Option<Task<()>>,
}

enum State {
    Looking,
    /// How many tools it has.
    Ready(usize),
    SignedOut,
    Failed(String),
}

impl State {
    fn words(&self) -> String {
        match self {
            State::Looking => "Connecting…".into(),
            State::Ready(1) => "1 tool".into(),
            State::Ready(count) => format!("{count} tools"),
            State::SignedOut => "Signed out".into(),
            State::Failed(_) => "Not connected".into(),
        }
    }
}

/// A server that is being added, or signed in to again. The sign-in ends when this is dropped.
struct Adding {
    is_in_browser: bool,
    stop: Stop,
    _work: Task<()>,
}

impl Drop for Adding {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// What the thread that adds a server says.
enum Step {
    Browse(String),
    Done(anyhow::Result<()>),
}

impl Pane {
    fn new(window: &mut Window, cx: &mut Context<Sheet>) -> Pane {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("https://mcp.example.com/mcp"));
        let events = cx.subscribe_in(&address, window, |sheet, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                sheet.add_typed_server(window, cx);
            }
        });
        Pane { rows: vec![], address, adding: None, problem: String::new(), _events: events }
    }

    #[cfg(test)]
    pub fn rows(&self) -> Vec<(String, String)> {
        self.rows.iter().map(|row| (row.name.clone(), row.state.words())).collect()
    }

    pub fn typed(&self, cx: &App) -> String {
        self.address.read(cx).value().trim().to_string()
    }
}

impl Sheet {
    /// Asks every server which tools it has now.
    pub(super) fn look_at_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut pane = self.servers.take().unwrap_or_else(|| Pane::new(window, cx));
        pane.rows = servers::list(&self.store).into_iter().map(|server| self.look_at_server(server, cx)).collect();
        if pane.rows.is_empty() {
            window.focus(&pane.address.focus_handle(cx), cx);
        }
        self.servers = Some(pane);
        cx.notify();
    }

    fn look_at_server(&self, server: servers::Server, cx: &mut Context<Self>) -> Row {
        let (store, address) = (self.store.clone(), server.address.clone());
        let work = cx.background_spawn(async move { servers::connect(&store, &address).map(drop) });
        let address = server.address.clone();
        let look = cx.spawn(async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update(cx, |sheet, cx| {
                let state = match result {
                    Ok(()) => sheet.ready(&address),
                    Err(Problem::SignIn(_)) => State::SignedOut,
                    Err(Problem::SessionOver) => State::Failed("The server ended the connection.".into()),
                    Err(Problem::Failed(words)) => State::Failed(words),
                };
                if let Some(row) = sheet.servers.iter_mut().flat_map(|pane| &mut pane.rows).find(|row| row.address == address) {
                    row.state = state;
                }
                cx.notify();
            });
        });
        Row { address: server.address, name: server.name, state: State::Looking, _look: Some(look) }
    }

    fn ready(&self, address: &str) -> State {
        State::Ready(servers::list(&self.store).iter().find(|server| server.address == address).map_or(0, |server| server.tools.len()))
    }

    fn add_typed_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.servers.as_ref().map(|pane| pane.typed(cx)).unwrap_or_default();
        if !address.is_empty() {
            self.add_server(address, window, cx);
        }
    }

    /// Adds a server, or signs in again to one that is there.
    fn add_server(&mut self, address: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &mut self.servers else { return };
        let (store, stop) = (self.store.clone(), Stop::default());
        let (sender, mut steps) = futures::channel::mpsc::unbounded();
        let (wanted, stopping) = (address.clone(), stop.clone());
        // The person may take minutes in the browser, so this has a thread of its own.
        std::thread::spawn(move || {
            let browse = |page| drop(sender.unbounded_send(Step::Browse(page)));
            let result = servers::add(&store, &wanted, &stopping, browse);
            drop(sender.unbounded_send(Step::Done(result)));
        });
        let work = cx.spawn_in(window, async move |sheet, cx| {
            while let Some(step) = steps.next().await {
                let _ = sheet.update_in(cx, |sheet, window, cx| match step {
                    Step::Browse(page) => {
                        cx.open_url(&page);
                        if let Some(adding) = sheet.servers.as_mut().and_then(|pane| pane.adding.as_mut()) {
                            adding.is_in_browser = true;
                        }
                        cx.notify();
                    }
                    Step::Done(result) => sheet.has_added(&address, result, window, cx),
                });
            }
        });
        pane.problem.clear();
        pane.adding = Some(Adding { is_in_browser: false, stop, _work: work });
        cx.notify();
    }

    fn has_added(&mut self, address: &str, result: anyhow::Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.ready(address);
        let Some(pane) = &mut self.servers else { return };
        pane.adding = None;
        match result {
            Err(error) => pane.problem = error.to_string(),
            Ok(()) => {
                if pane.typed(cx) == address {
                    pane.address.update(cx, |field, cx| field.set_value("", window, cx));
                }
                let name = servers::list(&self.store).into_iter().find(|server| server.address == address).map(|server| server.name).unwrap_or_default();
                let row = Row { address: address.to_string(), name, state, _look: None };
                match pane.rows.iter_mut().find(|row| row.address == address) {
                    Some(old) => *old = row,
                    None => pane.rows.push(row),
                }
            }
        }
        cx.notify();
    }

    fn cancel_server(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = &mut self.servers {
            pane.adding = None;
        }
        cx.notify();
    }

    fn remove_server(&mut self, address: String, cx: &mut Context<Self>) {
        let (store, removed) = (self.store.clone(), address.clone());
        let work = cx.background_spawn(async move { servers::remove(&store, &removed) });
        cx.spawn(async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update(cx, |sheet, cx| {
                let is_there = servers::list(&sheet.store).iter().any(|server| server.address == address);
                if let Some(pane) = &mut sheet.servers {
                    pane.rows.retain(|row| row.address != address || is_there);
                }
                sheet.keep(result, cx);
            });
        })
        .detach();
    }

    fn server_row(&self, index: usize, row: &Row, can_sign_in: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let color = match row.state {
            State::Looking => theme.faint,
            State::Ready(_) => theme.success,
            State::SignedOut | State::Failed(_) => theme.warn,
        };
        let is_ready = matches!(row.state, State::Ready(_));
        let chip = div().flex_none().flex().items_center().gap(px(6.)).text_size(px(11.)).font_weight(MEDIUM).text_color(color).when(is_ready, |chip| chip.child(div().size(px(5.)).rounded_full().bg(color))).child(row.state.words());
        let address = row.address.clone();
        let sign_in = (can_sign_in && matches!(row.state, State::SignedOut)).then(|| {
            quiet_as(("sign-in", index), format!("Sign in to {}", row.name), "Sign in", theme)
                .debug_selector(|| "server-sign-in".into())
                .text_color(theme.accent)
                .on_click(cx.listener(move |sheet, _, window, cx| sheet.add_server(address.clone(), window, cx)))
        });
        let address = row.address.clone();
        let remove = quiet_as(("remove", index), format!("Remove {}", row.name), "Remove", theme).debug_selector(|| "server-remove".into()).on_click(cx.listener(move |sheet, _, _, cx| sheet.remove_server(address.clone(), cx)));
        let problem = if let State::Failed(words) = &row.state { Some(div().text_size(px(12.)).text_color(theme.warn).child(words.clone())) } else { None };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().font_weight(MEDIUM).text_color(theme.heading).child(row.name.clone()))
            .child(div().truncate().text_size(px(12.)).text_color(theme.dim).child(row.address.clone()))
            .children(problem);
        div().flex().items_center().gap(px(10.)).min_h(px(56.)).child(words).child(chip).children(sign_in).child(remove)
    }

    pub(super) fn servers(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(pane) = &self.servers else { return div() };
        let small = |words: &str| div().text_size(px(12.)).text_color(theme.dim).child(words.to_string());
        let rows: Vec<Div> = pane.rows.iter().enumerate().map(|(index, row)| self.server_row(index, row, pane.adding.is_none(), theme, cx)).collect();
        let button = match pane.adding {
            Some(_) => quiet_as("cancel-server", "Cancel", "Cancel", theme).debug_selector(|| "server-cancel".into()).on_click(cx.listener(|sheet, _, _, cx| sheet.cancel_server(cx))),
            None => quiet_as("add-server", "Add the server", "Add", theme).on_click(cx.listener(|sheet, _, window, cx| sheet.add_typed_server(window, cx))),
        };
        let status = match &pane.adding {
            Some(adding) if adding.is_in_browser => small("Sign in and approve Commonplace in your browser."),
            Some(_) => small("Connecting…"),
            None if !pane.problem.is_empty() => small(&pane.problem).text_color(theme.warn),
            None => small("If the server needs an account, your browser opens so that you can sign in."),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(small("The model can use the tools of these servers in every answer, without asking you first. Words from your canvases can reach them."))
            .children((!rows.is_empty()).then(|| div().flex().flex_col().children(rows)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_weight(MEDIUM).text_color(theme.heading).child("Add a server"))
                    .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(controls::field(&pane.address, theme, window, cx))).child(button))
                    .child(status),
            )
    }
}
