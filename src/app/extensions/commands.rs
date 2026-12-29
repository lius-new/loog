//! Calls between extensions, and from an extension to the application
//! (`loog:commands/registry`). The application checks the grant, the declaration, the `when`
//! condition and both schemas, and keeps only the routing: who called and who answers.
use super::*;
use crate::features::extensions::schema;
use loog_extension_host::{CommandDelivery, CommandRequest, When};

/// Calls nest at most this deep, so a cycle ends with a refusal.
const MAX_DEPTH: u8 = 4;

/// Application commands extensions may call: ones that take no arguments and only change what
/// is shown (closing a tab asks before losing changes). Each is an action id of the key
/// engine, so the name is the same one key files use.
pub(super) const HOST_COMMANDS: &[&str] = &[
    "workspace.toggle_drawer",
    "workspace.open_explorer",
    "workspace.open_search",
    "workspace.toggle_output",
    "workspace.toggle_problems_panel",
    "workspace.toggle_notifications",
    "workspace.open_settings",
    "workspace.open_keymap",
    "workspace.open_extensions",
    "workspace.activate_pane_left",
    "workspace.activate_pane_right",
    "workspace.activate_pane_up",
    "workspace.activate_pane_down",
    "workspace.activate_next_pane",
    "pane.activate_next_item",
    "pane.activate_prev_item",
    "pane.close_active_item",
    "pane.split_right",
    "pane.split_down",
    "pane.go_back",
    "pane.go_forward",
    "editor.go_to_definition",
    "editor.go_to_declaration",
    "editor.go_to_type_definition",
    "editor.go_to_implementation",
    "editor.find_all_references",
    "editor.hover",
    "editor.format_selections",
    // Moving about the window. `navigate.*` is not here: working a control stays with a
    // key the person pressed.
    "workspace.focus_left",
    "workspace.focus_right",
    "workspace.focus_up",
    "workspace.focus_down",
    "workspace.show_open_tabs",
    "workspace.toggle_drawer",
    "workspace.open_explorer",
    "workspace.open_search",
    "workspace.open_outline",
    "workspace.toggle_source_control",
    "workspace.toggle_git_panel",
    "workspace.toggle_output",
    "workspace.toggle_problems",
    "workspace.toggle_terminal",
    "workspace.open_command_palette",
    "workspace.open_settings",
    "workspace.open_keymap",
    "workspace.open_extensions",
    "symbols.toggle",
    "outline.toggle",
];

/// A call that has been routed and not yet answered.
#[derive(Clone, Debug)]
pub(super) struct Invocation {
    caller: String,
    caller_generation: u64,
    /// The number the caller knows the call by.
    caller_call: u64,
    /// The extension that answers; none for an application command, which finishes at once.
    callee: Option<String>,
    callee_generation: u64,
    depth: u8,
    command: String,
}

fn null_or_empty(text: &str) -> bool {
    matches!(text.trim(), "" | "null")
}

impl ExtensionService {
    fn deliver_command(&self, id: &str, generation: u64, delivery: CommandDelivery) -> Effect {
        Effect::Submit(Job::Command {
            id: id.to_owned(),
            generation,
            delivery,
        })
    }

    fn complete_call(
        &self,
        id: &str,
        generation: u64,
        call: u64,
        outcome: Result<String, String>,
    ) -> Effect {
        self.deliver_command(id, generation, CommandDelivery::Completed { call, outcome })
    }

    /// What an extension asked of other extensions in one round.
    pub(super) fn commands_requested(
        &mut self,
        id: String,
        generation: u64,
        requests: Vec<CommandRequest>,
    ) -> Vec<Effect> {
        if !self
            .packages
            .get(&id)
            .is_some_and(|package| package.lifecycle.accepts(generation))
        {
            return Vec::new();
        }
        let mut effects = Vec::new();
        for request in requests {
            match request {
                CommandRequest::Call {
                    call,
                    command,
                    args,
                } => effects.extend(self.route_call(&id, generation, call, &command, &args)),
                CommandRequest::Respond { call, outcome } => {
                    effects.extend(self.route_answer(&id, call, outcome))
                }
                CommandRequest::Cancel { call } => effects.extend(self.route_cancel(&id, call)),
            }
        }
        effects
    }

    fn route_call(
        &mut self,
        caller: &str,
        generation: u64,
        call: u64,
        command: &str,
        args: &str,
    ) -> Vec<Effect> {
        let refuse =
            |this: &Self, why: String| vec![this.complete_call(caller, generation, call, Err(why))];
        let package = &self.packages[caller];
        if let Err(error) = self.authorize(package, "commands.call") {
            return refuse(self, error.to_string());
        }
        let args_value = if null_or_empty(args) {
            serde_json::Value::Null
        } else {
            match serde_json::from_str(args) {
                Ok(value) => value,
                Err(error) => return refuse(self, format!("the arguments are not JSON: {error}")),
            }
        };
        if let Some(name) = command.strip_prefix("host.") {
            if !HOST_COMMANDS.contains(&name) {
                return refuse(
                    self,
                    format!("{command} is not a public application command"),
                );
            }
            if !args_value.is_null() {
                return refuse(self, format!("{command} takes no arguments"));
            }
            let Ok(action) = crate::features::keys::actions::Action::from_name(name) else {
                return refuse(self, format!("{command} is not available"));
            };
            return vec![
                Effect::HostCommand(action),
                self.complete_call(caller, generation, call, Ok("null".to_owned())),
            ];
        }
        let Some(callee) = self.owner_of(command).map(str::to_owned) else {
            return refuse(self, format!("unknown command {command}"));
        };
        let target = &self.packages[&callee];
        let decl = target
            .manifest
            .contributes
            .commands
            .iter()
            .find(|decl| decl.id == command)
            .expect("the owner declares the command");
        if callee != caller && !decl.public {
            return refuse(self, format!("{command} is not a public command"));
        }
        if target.lifecycle.state() != State::Active || target.disabled {
            return refuse(self, format!("{callee} is not running"));
        }
        let mismatch = match &decl.args {
            None if !args_value.is_null() => Some("takes no arguments".to_owned()),
            Some(schema) => schema::validate(schema, &args_value).err(),
            None => None,
        };
        if let Some(why) = mismatch {
            return refuse(self, format!("{command}: {why}"));
        }
        if let Some(when) = &decl.when {
            let held = When::parse(when).is_ok_and(|when| {
                let keys = self
                    .context_keys
                    .get(&callee)
                    .map(|(_, keys)| keys.as_slice());
                when.eval(&|name| {
                    keys.and_then(|keys| {
                        keys.iter()
                            .find(|(key, _)| key == name)
                            .map(|(_, value)| value.clone())
                    })
                })
            });
            if !held {
                return refuse(self, format!("{command} is not available now"));
            }
        }
        let depth = 1 + self
            .invocations
            .values()
            .filter(|known| known.callee.as_deref() == Some(caller))
            .map(|known| known.depth)
            .max()
            .unwrap_or(0);
        if depth > MAX_DEPTH {
            return refuse(self, format!("calls nest at most {MAX_DEPTH} deep"));
        }
        let callee_generation = target.lifecycle.generation();
        self.next_invocation += 1;
        let number = self.next_invocation;
        self.invocations.insert(
            number,
            Invocation {
                caller: caller.to_owned(),
                caller_generation: generation,
                caller_call: call,
                callee: Some(callee.clone()),
                callee_generation,
                depth,
                command: command.to_owned(),
            },
        );
        vec![self.deliver_command(
            &callee,
            callee_generation,
            CommandDelivery::Invoked {
                call: number,
                command: command.to_owned(),
                args: if args_value.is_null() {
                    "null".to_owned()
                } else {
                    args.to_owned()
                },
            },
        )]
    }

    fn route_answer(
        &mut self,
        answering: &str,
        number: u64,
        outcome: Result<String, String>,
    ) -> Vec<Effect> {
        let Some(known) = self.invocations.get(&number) else {
            return Vec::new();
        };
        if known.callee.as_deref() != Some(answering) {
            return Vec::new();
        }
        let known = self.invocations.remove(&number).expect("present");
        let checked = outcome.and_then(|text| {
            let value: serde_json::Value = if null_or_empty(&text) {
                serde_json::Value::Null
            } else {
                serde_json::from_str(&text)
                    .map_err(|error| format!("the result is not JSON: {error}"))?
            };
            let declared = self.packages.get(answering).and_then(|package| {
                package
                    .manifest
                    .contributes
                    .commands
                    .iter()
                    .find(|decl| decl.id == known.command)
                    .map(|decl| decl.result.clone())
            });
            match declared.flatten() {
                Some(schema) => schema::validate(&schema, &value)
                    .map_err(|why| format!("the result does not fit: {why}"))?,
                None if !value.is_null() => {
                    return Err("the command declares no result".to_owned());
                }
                None => {}
            }
            Ok(if value.is_null() {
                "null".to_owned()
            } else {
                text
            })
        });
        vec![self.complete_call(
            &known.caller,
            known.caller_generation,
            known.caller_call,
            checked,
        )]
    }

    fn route_cancel(&mut self, caller: &str, call: u64) -> Vec<Effect> {
        let Some(number) = self
            .invocations
            .iter()
            .find(|(_, known)| known.caller == caller && known.caller_call == call)
            .map(|(number, _)| *number)
        else {
            return Vec::new();
        };
        let known = self.invocations.remove(&number).expect("present");
        let mut effects = vec![self.complete_call(
            &known.caller,
            known.caller_generation,
            known.caller_call,
            Err("the call was cancelled".to_owned()),
        )];
        if let Some(callee) = &known.callee {
            effects.push(self.deliver_command(
                callee,
                known.callee_generation,
                CommandDelivery::Cancelled { call: number },
            ));
        }
        effects
    }

    /// An extension stopped: calls it was answering fail, and calls it made are withdrawn.
    pub(super) fn end_invocations(&mut self, extension: &str) -> Vec<Effect> {
        let ended: Vec<u64> = self
            .invocations
            .iter()
            .filter(|(_, known)| {
                known.caller == extension || known.callee.as_deref() == Some(extension)
            })
            .map(|(number, _)| *number)
            .collect();
        let mut effects = Vec::new();
        for number in ended {
            let known = self.invocations.remove(&number).expect("present");
            if known.callee.as_deref() == Some(extension) {
                effects.push(self.complete_call(
                    &known.caller,
                    known.caller_generation,
                    known.caller_call,
                    Err(format!("{extension} stopped")),
                ));
            } else if let Some(callee) = &known.callee {
                effects.push(self.deliver_command(
                    callee,
                    known.callee_generation,
                    CommandDelivery::Cancelled { call: number },
                ));
            }
        }
        effects
    }
}
