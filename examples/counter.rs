use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "counter.xml")]
struct Counter {
    count: Scalar<u32>,
}

impl Counter {
    fn increment(&mut self) {
        let v = *self.count.get();
        self.count.set(v + 1);
    }
}

fn main() {
    let view = Counter::default();
    widgetlab::runner::run_default(view);
}
