//! Keeps views up to date that show more than the events of the engine tell.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

/// The engine measures once a second.
const INTERVAL: Duration = Duration::from_secs(1);

/// Calls `tick` at once and then every second, as long as somebody can see `widget`.
pub fn every_second<W>(widget: &W, tick: impl Fn(&W) + Clone + 'static)
where
    W: IsA<gtk::Widget> + glib::clone::Downgrade,
    <W as glib::clone::Downgrade>::Weak: glib::clone::Upgrade<Strong = W>,
{
    let round = Rc::new(Cell::new(0u32));
    widget.connect_map(glib::clone!(
        #[strong]
        round,
        move |widget| {
            let this_round = round.get().wrapping_add(1);
            round.set(this_round);
            tick(widget);
            glib::timeout_add_local(
                INTERVAL,
                glib::clone!(
                    #[weak]
                    widget,
                    #[strong]
                    round,
                    #[strong]
                    tick,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        if round.get() != this_round {
                            return glib::ControlFlow::Break;
                        }
                        if is_seen(widget.upcast_ref()) {
                            tick(&widget);
                        }
                        glib::ControlFlow::Continue
                    }
                ),
            );
        }
    ));
    widget.connect_unmap(move |_| round.set(round.get().wrapping_add(1)));
}

fn is_seen(widget: &gtk::Widget) -> bool {
    widget.root().and_downcast::<gtk::Window>().is_none_or(|window| !window.is_suspended())
}
