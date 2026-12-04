//! A worker thread pushes values into the UI through the MPSC relation.
//!
//! This is the relation-level spelling of:
//!
//! ```xml
//! <mpsc name="my_mpsc" onmessage="#handle_message"/>
//! ```
//!
//! The controller owns `my_mpsc: Receiver<u32>`. Sending from the worker wakes
//! the Qt event loop through the port's native event posting; the resulting
//! `Tick` drains the channel on the UI thread and runs `handle_message`.

use std::thread;
use std::time::Duration;
use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::mpsc::{channel, Receiver};

const LAST: usize = 0;

struct App {
    // Named for the XML `<mpsc name="my_mpsc" …/>` field.
    my_mpsc: Receiver<u32>,
    last: Scalar<u32>,
}

impl App {
    fn handle_message(&mut self, value: u32) {
        // Visible when running with a real Qt window; also makes headless runs
        // observable in the terminal.
        eprintln!("mpsc message: {value}");
        self.last.set(value);
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window().title("MPSC").width(360).with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.text()
                .expr(&[LAST], |app| format!("Last message: {}", app.last.get()));
            ui.text()
                .text("A worker thread sends a value every 250 ms.");
        });
    });
}

fn main() {
    let (tx, rx) = channel::<u32>();

    let state = App {
        my_mpsc: rx,
        last: Scalar::new(0),
    };

    let view = Declarative::new(state, build)
        .mpsc(
            |app: &App| &app.my_mpsc,
            |app: &mut App, value| app.handle_message(value),
        )
        .field(LAST, |app| &app.last, |app| &mut app.last);

    let worker = thread::spawn(move || {
        for value in 1..=10 {
            if tx.send(value).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });

    widgetlab::runner::run_default(view);
    let _ = worker.join();
}
