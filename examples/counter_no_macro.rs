//! A counter, written against the relation API the view macro will target.
//!
//! The XML equivalent is `views/counter.xml`:
//!
//! ```xml
//! <MainWindow>
//!     <VStack spacing="30">
//!         <Text id="count">Clicked times: {{ count }}</Text>
//!         <Button onclick="#increment">Click me</Button>
//!     </VStack>
//! </MainWindow>
//! ```

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

/// The index the view macro will assign to `Counter::count`. `{{ count }}` and
/// the dirty-field bookkeeping both name the field by this number.
const COUNT: usize = 0;

#[derive(Default)]
struct Counter {
    count: Scalar<u32>,
}

impl Counter {
    fn increment(&mut self) {
        let value = *self.count.get();
        self.count.set(value + 1);
    }
}

fn build(ui: &mut Ui<Counter>) {
    ui.window().with(|ui| {
        ui.vstack().spacing(30).with(|ui| {
            ui.text().id("count").expr(&[COUNT], |counter| {
                format!("Clicked times: {}", counter.count.get())
            });
            ui.button().text("Click me").on_click(Counter::increment);
        });
    });
}

fn main() {
    let view = Declarative::new(Counter::default(), build).field(
        COUNT,
        |counter| &counter.count,
        |counter| &mut counter.count,
    );

    widgetlab::runner::run_default(view);
}
