// Exercise the same Gua connection used by the Rust sample against a fresh
// Gua UI Lab for Unity player. No Unity launch dependency is required.
use gua_sdk::{
    Result,
    testing::{Client, Locator, Wait},
};

pub fn run(client: &Client, wait: &Wait) -> Result<()> {
    let version = client.version(&[], wait)?;
    let adapter = version["adapterVersions"]["unity"]
        .as_str()
        .filter(|v| !v.is_empty())
        .expect("Unity adapter version");
    println!(
        "Unity connected, core {}, adapter {adapter}",
        version["coreVersion"]
    );
    let initial = client.wait_for_ui(wait, |ui| ui["screen"] == "page1")?;
    assert!(initial["sessionEpoch"].as_u64().unwrap() > 0);
    let click = |node: &str, id: u64, screen: &str| -> Result<()> {
        let done = Locator::id(node).click(client, wait)?;
        assert_eq!(done.request_id(), id);
        assert_eq!(done.details()["requestId"], id);
        assert_eq!(done.details()["hostConfirmed"], true);
        assert_eq!(done.details()["sessionEpoch"], initial["sessionEpoch"]);
        let next = client.wait_for_ui(wait, |ui| ui["screen"] == screen)?;
        assert_eq!(next["sessionEpoch"], initial["sessionEpoch"]);
        println!(
            "CONFIRMED {node} id={id}, epoch={}, screen={screen}",
            initial["sessionEpoch"]
        );
        Ok(())
    };
    click("start", 1, "page2")?;
    Locator::id("start").wait_for_hidden(client, wait)?;
    Locator::id("loading")
        .visible(true)
        .wait_for_count(client, 1, wait)?;
    Locator::id("back")
        .enabled(false)
        .wait_for_count(client, 1, wait)?;
    println!("Loading displayed, Back disabled");
    Locator::id("loading").wait_for_hidden(client, wait)?;
    Locator::id("back")
        .enabled(true)
        .wait_for_count(client, 1, wait)?;
    println!("Loading hidden, Back enabled");
    click("back", 2, "page1")?;
    click("end", 3, "exit_confirmation")?;
    Locator::id("exit_question")
        .visible(true)
        .wait_for_count(client, 1, wait)?;
    click("cancel_exit", 4, "page1")?;
    Locator::id("exit_question").wait_for_hidden(client, wait)?;
    Locator::id("start")
        .enabled(true)
        .visible(true)
        .wait_for_count(client, 1, wait)?;
    println!("Verified 4 separate Unity host completions and navigation");
    Ok(())
}
