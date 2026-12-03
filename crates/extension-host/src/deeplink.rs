//! Links that reach an extension (`loog:deeplink/links`): bounded, ordered, and read by the
//! application after a round. The application has already asked the user; this only
//! carries what was confirmed to the guest and what the guest answers back.
use std::collections::VecDeque;
use std::sync::Arc;

use crate::bindings::loog::deeplink::links::{Event, Outcome, Param, Request};

pub const MAX_PARAMS: usize = 32;
pub const MAX_KEY: usize = 128;
pub const MAX_VALUE: usize = 4 * 1024;
pub const MAX_REQUEST: usize = 16 * 1024;
/// Links waiting for the guest to read them.
pub const MAX_QUEUE: usize = 8;
/// The longest line `complete` may carry as a failure.
const MAX_FAILURE: usize = 300;

/// Turns a route and parameters into the link that reaches this extension; the
/// application supplies it, so the scheme and its encoding are written in one place.
pub type Formatter = Arc<dyn Fn(&str, &[(String, String)]) -> Result<String, String> + Send + Sync>;

/// How a link ended, as the guest said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub id: u64,
    /// `None` for done; otherwise the one line the user is shown.
    pub failure: Option<String>,
}

#[derive(Default)]
pub(super) struct Links {
    events: VecDeque<Event>,
    /// Links the guest has not completed yet.
    open: Vec<u64>,
    completions: Vec<Completion>,
    formatter: Option<Formatter>,
}

/// The size of a request in the budget: every key, value and the route.
fn size(route: &str, params: &[(String, String)]) -> usize {
    route.len()
        + params
            .iter()
            .map(|(key, value)| key.len() + value.len())
            .sum::<usize>()
}

/// Whether the parameters respect the limits of the interface.
pub fn within_limits(route: &str, params: &[(String, String)]) -> Result<(), String> {
    if params.len() > MAX_PARAMS {
        return Err("a link carries at most 32 parameters".into());
    }
    if params
        .iter()
        .any(|(key, value)| key.is_empty() || key.len() > MAX_KEY || value.len() > MAX_VALUE)
    {
        return Err("a link parameter exceeds its limit".into());
    }
    if size(route, params) > MAX_REQUEST {
        return Err("a link is larger than 16 KiB".into());
    }
    Ok(())
}

impl Links {
    pub fn set_formatter(&mut self, formatter: Formatter) {
        self.formatter = Some(formatter);
    }

    /// Queue a link the user confirmed. A guest that does not read its links leaves them
    /// queued, and the ninth is refused so the application can say so.
    pub fn deliver(
        &mut self,
        id: u64,
        route: String,
        params: Vec<(String, String)>,
    ) -> Result<(), String> {
        within_limits(&route, &params)?;
        if self.events.len() >= MAX_QUEUE {
            return Err("too many links are waiting for the extension".into());
        }
        self.open.push(id);
        self.events.push_back(Event::Received(Request {
            id,
            route,
            params: params
                .into_iter()
                .map(|(key, value)| Param { key, value })
                .collect(),
        }));
        Ok(())
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn complete(&mut self, id: u64, outcome: Outcome) -> Result<(), String> {
        let Some(at) = self.open.iter().position(|open| *open == id) else {
            return Err("that link is not waiting for an answer".into());
        };
        let failure = match outcome {
            Outcome::Done => None,
            Outcome::Failed(text) => {
                if text.contains(['\0', '\n', '\r']) {
                    return Err("a failure is one line".into());
                }
                Some(text.chars().take(MAX_FAILURE).collect::<String>())
            }
        };
        self.open.remove(at);
        self.completions.push(Completion { id, failure });
        Ok(())
    }

    pub fn take_completions(&mut self) -> Vec<Completion> {
        std::mem::take(&mut self.completions)
    }

    pub fn format(&self, route: &str, params: Vec<Param>) -> Result<String, String> {
        let params: Vec<(String, String)> = params
            .into_iter()
            .map(|param| (param.key, param.value))
            .collect();
        within_limits(route, &params)?;
        let formatter = self
            .formatter
            .as_ref()
            .ok_or("links cannot be formatted here")?;
        formatter(route, &params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(count: usize) -> Vec<(String, String)> {
        (0..count).map(|n| (format!("k{n}"), "v".into())).collect()
    }

    #[test]
    fn a_confirmed_link_is_read_once_in_order_and_completed_once() {
        let mut links = Links::default();
        links.deliver(1, "connect".into(), pairs(2)).unwrap();
        links.deliver(2, "other".into(), Vec::new()).unwrap();
        assert!(links.has_events());
        let events = links.poll();
        assert_eq!(events.len(), 2);
        let Event::Received(first) = &events[0];
        assert_eq!(
            (first.id, first.route.as_str(), first.params.len()),
            (1, "connect", 2)
        );
        assert!(!links.has_events() && links.poll().is_empty());

        links.complete(1, Outcome::Done).unwrap();
        assert!(links.complete(1, Outcome::Done).is_err(), "answered once");
        assert!(links.complete(9, Outcome::Done).is_err(), "never delivered");
        links
            .complete(2, Outcome::Failed("no server".into()))
            .unwrap();
        assert_eq!(
            links.take_completions(),
            [
                Completion {
                    id: 1,
                    failure: None
                },
                Completion {
                    id: 2,
                    failure: Some("no server".into())
                }
            ]
        );
        assert!(links.take_completions().is_empty());
    }

    #[test]
    fn limits_hold_for_parameters_size_queue_and_failures() {
        let mut links = Links::default();
        assert!(links.deliver(1, "a".into(), pairs(MAX_PARAMS + 1)).is_err());
        assert!(links.deliver(1, "a".into(), pairs(MAX_PARAMS)).is_ok());
        let long_key = vec![("k".repeat(MAX_KEY + 1), "v".into())];
        assert!(links.deliver(2, "a".into(), long_key).is_err());
        let empty_key = vec![(String::new(), "v".into())];
        assert!(links.deliver(2, "a".into(), empty_key).is_err());
        let long_value = vec![("k".into(), "v".repeat(MAX_VALUE + 1))];
        assert!(links.deliver(2, "a".into(), long_value).is_err());
        // 5 values of 4 KiB are 20 KiB: over the request budget though each is allowed.
        let large = (0..5)
            .map(|n| (format!("k{n}"), "v".repeat(MAX_VALUE)))
            .collect();
        assert!(links.deliver(2, "a".into(), large).is_err());

        let mut links = Links::default();
        for id in 0..MAX_QUEUE as u64 {
            links.deliver(id, "a".into(), Vec::new()).unwrap();
        }
        assert!(links.deliver(99, "a".into(), Vec::new()).is_err());
        links.poll();
        assert!(links.deliver(99, "a".into(), Vec::new()).is_ok());

        assert!(
            links
                .complete(99, Outcome::Failed("two\nlines".into()))
                .is_err()
        );
        links
            .complete(99, Outcome::Failed("x".repeat(1000)))
            .unwrap();
        assert_eq!(
            links.take_completions()[0].failure.as_ref().unwrap().len(),
            MAX_FAILURE
        );
    }

    #[test]
    fn format_goes_through_the_application_and_respects_the_limits() {
        let mut links = Links::default();
        let param = || Param {
            key: "host".into(),
            value: "a b".into(),
        };
        assert!(
            links.format("connect", vec![param()]).is_err(),
            "no formatter yet"
        );
        links.set_formatter(Arc::new(|route, params| {
            Ok(format!("{route}?{}", params.len()))
        }));
        assert_eq!(links.format("connect", vec![param()]).unwrap(), "connect?1");
        let too_many = (0..=MAX_PARAMS).map(|_| param()).collect();
        assert!(links.format("connect", too_many).is_err());
    }
}
