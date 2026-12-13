# RSFusion
A XUL-like native look and feel reactive UI framework

<img src="https://raw.githubusercontent.com/vdudouyt/rsfusion/master/docs/images/rstorrent.png" width="230">

## Features
* Uses real native widgets for rendering
* Compact, declarative XML-like DSL inspired by XUL
* Angular-like 2-way data binding, following the **MVVC** pattern
* Supports Windows, Linux (through the minimal subset of Qt5) and macOS
* Small binary footprint

## Getting started
Add rsfusion into your project:
```nohighlight
$ cargo add rsfusion
```
Open ```./views/mainwindow.xml``` and write your first UI specification in rsfusion's declarative UI language:
```xml
<MainWindow>
   <HStack>
       <TextField model="name" placeholder="Enter name"/>
       <Button onclick="#greet">Greet</Button>
   </HStack>
</MainWindow>
```
In ```./src/main.rs```, place a controller that wires up the things:
```rust
use rsfusion::core::{Scalar, View};
use rsfusion::msgbox_info;

#[derive(Default, View)]
#[view(path = "mainwindow.xml")]
struct GreeterView {
    name: Scalar<String>,
}

impl GreeterView {
    fn greet(&mut self) {
        msgbox_info!("Hello, {}!", self.name.get());
    }
}

fn main() {
    rsfusion::runner::run(GreeterView::default());
}
```
