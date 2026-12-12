use crate::domain::encoding::TextFormat;
use std::sync::{Arc, atomic::AtomicUsize};
#[derive(Clone)]
pub struct Frame {
    pub selected: usize,
    /// The first row shown.
    pub scroll: usize,
    /// How many rows the menu shows at once. The view writes it each time it draws, so that
    /// the keys, which the view does not see, scroll by what is really on the screen.
    pub rows: Arc<AtomicUsize>,
    pub current: Option<TextFormat>,
    pub suggested: Option<TextFormat>,
    pub formats: Vec<TextFormat>,
}
pub enum Command {
    Close,
    Select(TextFormat),
    /// The pointer moved over a row.
    Hover(usize),
    /// An arrow key.
    Move(bool),
    /// The wheel moved the list by this many rows (negative is up).
    Scroll(isize),
    Accept,
}
#[derive(Clone)]
pub struct Binding {
    read: Arc<dyn Fn() -> Option<Frame> + Send + Sync>,
    execute: Arc<dyn Fn(Command) + Send + Sync>,
}
impl Binding {
    pub fn new(
        read: impl Fn() -> Option<Frame> + Send + Sync + 'static,
        execute: impl Fn(Command) + Send + Sync + 'static,
    ) -> Self {
        Self {
            read: Arc::new(read),
            execute: Arc::new(execute),
        }
    }
    pub fn frame(&self) -> Option<Frame> {
        (self.read)()
    }
    pub fn run(&self, command: Command) {
        (self.execute)(command);
    }
}
