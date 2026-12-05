//! A native progress dialog driven by a loop.

use std::time::Duration;
use widgetlab::core::{Scalar, View};
use widgetlab::ProgressDialog;

#[derive(Default, View)]
#[view(path = "progress_dialog_demo.xml")]
struct App {
    status: Scalar<String>,
}

impl App {
    fn run(&mut self) {
        let mut progress = ProgressDialog::open("Working", "Working…", 0, 100, true);
        for value in 0..=100 {
            if progress.was_cancelled() {
                self.status.set(format!("Cancelled at {value}%"));
                return;
            }
            progress.set_value(value);
            std::thread::sleep(Duration::from_millis(10));
        }
        let cancelled = progress.close();
        self.status.set(if cancelled {
            "Cancelled".into()
        } else {
            "Finished".into()
        });
    }
}

fn main() {
    let mut app = App::default();
    app.status.set("Start the task".into());
    widgetlab::runner::run_default(app);
}
