//! Run against a fresh instance of the game example.
use gua_sdk::{
    Result, Scalar, WorldSelector,
    testing::{Deadline, Locator, Wait},
};
use std::time::Duration;

fn main() -> Result<()> {
    let port = std::env::args()
        .nth(1)
        .map_or(8765, |s| s.parse().expect("port"));
    let wait = Wait::new(Duration::from_secs(3));
    let client = Deadline::new(&wait)?
        .connect_loopback(port, &["semantic_actions_v2", "world_object_tree_v1"])?;
    let initial = client.tree(&wait)?;
    assert_eq!(initial["screen"], "title");
    let action = Locator::role("button")
        .named("Start")
        .click(&client, &wait)?;
    assert!(action.request_id() > 0);
    assert_eq!(action.details()["requestId"], action.request_id());
    assert_eq!(action.details()["hostConfirmed"], true);
    assert_eq!(action.details()["sessionEpoch"], initial["sessionEpoch"]);
    let ready = Locator::id("ready").visible(true).resolve(&client, &wait)?;
    assert_eq!(ready["id"], "ready");
    let world = client.query_world(
        &WorldSelector {
            state: Some(("playing", Scalar::Bool(true))),
            ..Default::default()
        },
        &wait,
    )?;
    assert_eq!(world["matches"].as_array().map(Vec::len), Some(1));
    assert_eq!(world["matches"][0]["id"], "hero");
    println!("CONFIRMED {}", action.request_id());
    Ok(())
}
