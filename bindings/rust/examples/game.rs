//! A game loop with no engine or renderer dependency.
use gua_sdk::{
    Action, GameAction, InputKind, Inputs, Node, Operation, Result, Runtime, Screenshot, ValueType,
    WorldObject,
};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn main() -> Result<()> {
    let port = std::env::args()
        .nth(1)
        .map_or(8765, |s| s.parse().expect("port"));
    let mut game = Runtime::new()?;
    game.adapter_version("rust", env!("CARGO_PKG_VERSION"))?;
    let input_enabled = std::env::args().any(|s| s == "--input");
    let network = std::env::args().any(|s| s == "--network");
    // Space is down while at least one owner is holding it. A second
    // connection can only release its own input, including on disconnect.
    let held = Rc::new(RefCell::new(HashSet::new()));
    let mut jumped = false;
    if input_enabled {
        // Virtual state in this game only. Never inject OS input.
        let neutral = held.clone();
        game.enable_inputs(
            Inputs {
                semantic: true,
                keyboard: true,
                ..Default::default()
            },
            move || neutral.borrow_mut().clear(),
        )?;
        let mut jump = GameAction::new("jump", ValueType::Button);
        jump.requires_confirmation = true;
        game.publish_actions("arena", &[jump])?;
    }
    game.enable_clock(true);
    let mut clock = game.clock();
    let (stop, rx) = mpsc::channel();
    if std::env::args().any(|s| s == "--stdin-stop") {
        thread::spawn(move || {
            let _ = std::io::stdin().read_line(&mut String::new());
            let _ = stop.send(());
        });
    }
    let mut playing = false;
    let mut tick = Instant::now();
    while rx.try_recv().is_err() {
        // Pump even while paused. A renderer/audio backend can use these
        // deltas on its own threads without sharing the Gua context.
        clock.drain(|_step| {})?;
        if input_enabled {
            game.tick_leases(tick.elapsed().as_secs_f64() * 1000.)?;
            tick = Instant::now();
            while let Some(input) = game.consume_input()? {
                match (input.kind, input.operation, input.target.as_str()) {
                    (InputKind::Semantic, Operation::Press, "jump") => jumped = true,
                    (InputKind::Keyboard, Operation::Down, "Space") => {
                        held.borrow_mut().insert(input.owner);
                    }
                    (InputKind::Keyboard, Operation::Up | Operation::Release, "Space")
                    | (_, Operation::ReleaseAll, _) => {
                        held.borrow_mut().remove(&input.owner);
                    }
                    _ => {
                        input.fail(-4)?;
                        continue;
                    }
                }
                input.succeed()?;
            }
        }
        let request = game.consume(Action::Click, Some("start"))?;
        if request.is_some() {
            playing = true;
        }
        let (screen, node) = if playing {
            ("game", Node::new("ready", "text", "Ready"))
        } else {
            ("title", Node::button("start", "Start"))
        };
        game.publish(screen, &[node])?;
        let mut hero = WorldObject::new("hero", "player", [1., 0., 2.]);
        hero.visible_to_player = true;
        hero.state.insert("playing", playing.into());
        hero.state.insert("jumped", jumped.into());
        hero.state
            .insert("held", (!held.borrow().is_empty()).into());
        game.publish_world("arena", &[hero])?;
        if let Some(request) = request {
            let id = request.id();
            request.succeed("")?;
            println!("COMPLETED {id}");
        }
        if let Some(capture) = game.consume_screenshot() {
            capture.complete(Screenshot::Headless)?;
        }
        if !game.bridge_running() {
            if network {
                // The example never binds outside localhost or accepts a key on the command line.
                let key = std::env::var("GUA_SAMPLE_NETWORK_KEY").expect("missing network key");
                game.start_network(std::net::Ipv4Addr::LOCALHOST, port, &key, None)?;
            } else {
                game.start_bridge(port)?;
            }
            println!("READY");
        }
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
