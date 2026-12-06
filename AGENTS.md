WidgetLab - the reactive native look & feel UI framework for Rust

## Architecture
* MVVC-like XML-based frontend structure, with angular.js-like data-binding (e.g. <button ng-repeat="..."/>)
* Communication with target port is performed through a narrow message-based interface (trait Backend): "Updates" propagate the changes from the core to backend, "Events" do vice versa
* UI is strictly single-threaded - but can be awaken from another thread through MPSC-like interface:
    <mpsc onmessage="#handleMessage" name="my_mpsc"/> --> controller struct receives a field named "my_mpsc"
When my_mpsc is awaken from another thread, handleMessage is getting fired just like a normal event callback - by using the port's native machinery to do that.
* For drawing the widgets, the port's native widgets are used. But, layouts are handled completely on our end - so the port knows nothing about them at all, instead it just receives low-level geometric updates. (It's still under question what to do with the widgets that contain another widgets on native level, though - like QSplitter)
* Qt5 port is using a minimal possible subset of qt - we don't have the plans of making comprehensive qt bindings at all
* Macro crate: all macros are getting translated into widgetlab::decl API calls, not into unsafe low-level APIs
* If there's a dialog, it should be in a separate view file - called with run_dialog from Rust code when needed
* In Qt5 port, no CSS should be used
* Win32 port: top-level windows use `WS_EX_COMPOSITED`; custom controls paint into a memory DC and geometry changes are batched with `DeferWindowPos`. Every example embeds `widgetlab.manifest`, which activates Common Controls 6.0 and PerMonitorV2 DPI awareness; keep it that way or the native widgets fall back to the classic look.

## Common caveats to check
* Min dimensions propagation: the user enters enormously large string => if changed widgets minimal dimensions don't fit the window anymore, it should be resized
* High-DPI screens: some target UI infrastructures, such as qt5, already have high-DPI support - so there's nothing to do from our end. Others, like winapi, require DPI-aware computations on port's side.
* When writing examples, avoid specifying main window/dialogs width and height - as this prevents us from checking if widgets natural sizes are getting respected

## Workflow
* When committing, don't forget to include Co-Authored-By with actual model name. Eg: Co-authored-by: DeepSeek V4.1 Flash 1017 <noreply@deepseek.com>
* Avoid large bulk commits - just as git workflow suggests
