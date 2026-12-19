//! Headerless, constrained tables alongside a stretching table and a wide
//! fixed-width table, matching the layout shapes native apps commonly use.

use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "table_constrained.xml")]
struct App {
    project_rows: Scalar<Vec<Vec<String>>>,
    project_selection: Scalar<Vec<usize>>,
    session_rows: Scalar<Vec<Vec<String>>>,
    session_selection: Scalar<Vec<usize>>,
    wide_rows: Scalar<Vec<Vec<String>>>,
    status: Scalar<String>,
}

impl App {
    fn project_clicked(&mut self, row: usize) {
        self.status.set(format!("Project row {row} clicked"));
    }

    fn session_clicked(&mut self, row: usize) {
        self.status.set(format!("Session row {row} clicked"));
    }

    fn refresh(&mut self) {
        self.status.set("Refreshed".into());
    }
}

fn main() {
    let mut app = App::default();
    app.status.set("Rows start at the top of each table".into());
    app.project_rows.set(vec![
        vec!["All projects".into(), "20".into()],
        vec!["opencode-native".into(), "12".into()],
        vec!["opencode-rune".into(), "6".into()],
        vec!["rsfusion".into(), "2".into()],
    ]);
    app.project_selection.set(vec![0]);
    app.session_rows.set(
        (0..20)
            .map(|i| vec![format!("Session {i:02}"), format!("{}m", i + 1)])
            .collect(),
    );
    app.wide_rows.set(
        (0..30)
            .map(|i| {
                (1..=4)
                    .map(|column| format!("Row {i:02} col {column}"))
                    .collect()
            })
            .collect(),
    );
    rsfusion::runner::run(app);
}
