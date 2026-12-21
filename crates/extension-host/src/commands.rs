//! Calls between extensions (`loog:commands/registry`): what the guest asked for, waiting for the
//! application to route it, and what the application delivered, waiting for the guest to poll.

use std::collections::VecDeque;

use crate::bindings::loog::commands::registry::{Completion, Event, Invocation};

/// Calls of one extension in flight.
pub const MAX_IN_FLIGHT: usize = 16;
/// Largest arguments or result, in bytes.
pub const MAX_BYTES: usize = 64 * 1024;
/// Events waiting for the guest.
const MAX_QUEUE: usize = 64;

/// What the guest asked the application to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRequest {
    Call {
        call: u64,
        command: String,
        args: String,
    },
    Cancel {
        call: u64,
    },
    Respond {
        call: u64,
        outcome: Result<String, String>,
    },
}

/// What the application tells the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandDelivery {
    Completed {
        call: u64,
        outcome: Result<String, String>,
    },
    Invoked {
        call: u64,
        command: String,
        args: String,
    },
    Cancelled {
        call: u64,
    },
}

#[derive(Default)]
pub(super) struct Commands {
    next: u64,
    in_flight: Vec<u64>,
    requests: Vec<CommandRequest>,
    events: VecDeque<Event>,
}

impl Commands {
    pub fn execute(&mut self, command: String, args: String) -> Result<u64, String> {
        if args.len() > MAX_BYTES {
            return Err(format!("arguments are at most {MAX_BYTES} bytes"));
        }
        if self.in_flight.len() >= MAX_IN_FLIGHT {
            return Err(format!("at most {MAX_IN_FLIGHT} calls can be in flight"));
        }
        self.next += 1;
        self.in_flight.push(self.next);
        self.requests.push(CommandRequest::Call {
            call: self.next,
            command,
            args,
        });
        Ok(self.next)
    }

    pub fn cancel(&mut self, call: u64) {
        if self.in_flight.contains(&call) {
            self.requests.push(CommandRequest::Cancel { call });
        }
    }

    pub fn respond(&mut self, call: u64, outcome: Result<String, String>) {
        let outcome = outcome.and_then(|text| {
            if text.len() > MAX_BYTES {
                Err(format!("a result is at most {MAX_BYTES} bytes"))
            } else {
                Ok(text)
            }
        });
        self.requests
            .push(CommandRequest::Respond { call, outcome });
    }

    pub fn take_requests(&mut self) -> Vec<CommandRequest> {
        std::mem::take(&mut self.requests)
    }

    pub fn deliver(&mut self, delivery: CommandDelivery) {
        let event = match delivery {
            CommandDelivery::Completed { call, outcome } => {
                // A completion for a call this extension does not hold is stale.
                let Some(at) = self.in_flight.iter().position(|known| *known == call) else {
                    return;
                };
                self.in_flight.remove(at);
                Event::Completed(Completion { call, outcome })
            }
            CommandDelivery::Invoked {
                call,
                command,
                args,
            } => Event::Invoked(Invocation {
                call,
                command,
                args,
            }),
            CommandDelivery::Cancelled { call } => Event::Cancelled(call),
        };
        if self.events.len() >= MAX_QUEUE {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_numbered_bounded_and_complete_once() {
        let mut commands = Commands::default();
        let first = commands.execute("a.b.c".into(), "{}".into()).unwrap();
        for _ in 1..MAX_IN_FLIGHT {
            commands.execute("a.b.c".into(), "{}".into()).unwrap();
        }
        assert!(commands.execute("a.b.c".into(), "{}".into()).is_err());
        assert!(
            commands
                .execute("a.b.c".into(), "x".repeat(MAX_BYTES + 1))
                .is_err()
        );
        assert_eq!(commands.take_requests().len(), MAX_IN_FLIGHT);

        commands.deliver(CommandDelivery::Completed {
            call: first,
            outcome: Ok("1".into()),
        });
        commands.deliver(CommandDelivery::Completed {
            call: first,
            outcome: Ok("again".into()),
        });
        assert_eq!(commands.poll().len(), 1, "a second completion is stale");
        assert!(
            commands.execute("a.b.c".into(), "{}".into()).is_ok(),
            "a slot is free again"
        );
    }

    #[test]
    fn an_oversized_answer_becomes_an_error() {
        let mut commands = Commands::default();
        commands.respond(5, Ok("x".repeat(MAX_BYTES + 1)));
        assert!(matches!(
            &commands.take_requests()[..],
            [CommandRequest::Respond {
                call: 5,
                outcome: Err(_)
            }]
        ));
    }
}
