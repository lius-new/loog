//! How threads of their own get work done on the thread of the window.

use std::sync::{Arc, Mutex};

type Task = Box<dyn FnOnce() + Send>;

#[derive(Clone)]
pub(crate) struct ApplicationHandle {
    tasks: Arc<Mutex<Vec<Task>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl ApplicationHandle {
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        ApplicationHandle { tasks: Arc::default(), wake: Arc::new(wake) }
    }

    pub(crate) fn post(&self, task: impl FnOnce() + Send + 'static) {
        self.tasks.lock().unwrap().push(Box::new(task));
        (self.wake)();
    }

    /// The tasks posted so far, to run on the window's thread.
    pub(crate) fn take(&self) -> Vec<Task> {
        std::mem::take(&mut *self.tasks.lock().unwrap())
    }
}
