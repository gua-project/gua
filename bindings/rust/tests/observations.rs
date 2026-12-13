use gua_sdk::*;

#[test]
fn value_catalog_and_frame_observations_keep_lifetime_and_profile() -> Result<()> {
    assert!(Value::parse(r#"{"type":"integer","value":1.00000000000000001}"#, None).is_err());
    let mut catalog = Catalog::parse(r#"{"schemaVersion":1,"enums":[]}"#)?;
    catalog.register("game.Phase", &["First", "Last"])?;
    let value = Value::parse(
        r#"{"type":"enum","enumType":"game.Phase","value":"Last"}"#,
        Some(&catalog),
    )?;
    drop(catalog);
    assert_eq!(
        value.catalog()?["enums"][0]["members"],
        json!(["First", "Last"])
    );
    let a = Value::parse(
        r#"{"type":"set","elementType":"string","value":["b","a"]}"#,
        None,
    )?;
    let b = Value::parse(
        r#"{"type":"set","elementType":"string","value":["a","b"]}"#,
        None,
    )?;
    assert!(a.equals(&b)?);
    let rt = Runtime::new()?;
    rt.publish("game", &[Node::button("x", "X")])?;
    let owner = rt.observe_owner(Source::Ui("x"))?;
    let public = owner.property("phase", true, false)?;
    let secret = owner.property("token", false, true)?;
    secret.notify(&Value::parse(
        r#"{"type":"string","value":"hidden-secret"}"#,
        None,
    )?)?;
    let debug = rt.observations(Profile::Debug, false)?;
    assert_eq!(debug["entries"].as_array().unwrap().len(), 2);
    assert!(!debug.to_string().contains("hidden-secret"));
    let mut subscription = rt.subscribe(Profile::Player, true)?;
    assert_eq!(
        subscription.initial["document"]["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    rt.publish_with("game", &[Node::button("x", "X")], &[(&public, &value)])?;
    let delta = subscription.poll()?;
    assert_eq!(delta["document"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(
        rt.observations(Profile::Player, false)?["entries"][0]["value"],
        value.json()?
    );
    assert_eq!(subscription.poll()?["document"]["events"], json!([]));
    let mut old = rt.subscribe(Profile::Debug, false)?;
    rt.set_profile(Profile::Player)?;
    assert_eq!(old.poll().unwrap_err().code, 2);
    rt.publish("game", &[])?;
    let error = public
        .sample(|| panic!("removed owner must not be evaluated"))
        .unwrap_err();
    assert_eq!(error.code, 2);
    assert_eq!(
        rt.observations(Profile::Player, false)?["entries"],
        json!([])
    );
    Ok(())
}

#[test]
fn spatial_binding_consumes_exactly_two_correlated_requests_and_revokes_on_reset() -> Result<()> {
    let f: Json = serde_json::from_str(include_str!(
        "../../../protocol/fixtures/spatial-host-r1.json"
    ))?;
    let doc = |i: usize, kind| Document::parse(kind, &f["valid"][i]["json"].to_string());
    let host = SpatialHost::new("rust", SpatialLimits::default())?;
    let provider = host.register(&doc(0, DocumentType::Registration)?)?;
    let grants = doc(1, DocumentType::Owner)?;
    let batch = doc(2, DocumentType::Batch)?;
    let boundary = doc(3, DocumentType::Boundary)?;
    let rt = Runtime::new()?;
    assert!(rt.spatial_client().is_err());
    rt.bind_spatial(&host, provider, &grants)?;
    ensure_compatible(&rt.version()?, &["spatial_read_r1"])?;
    let client = rt.spatial_client()?;
    assert_eq!(client.describe()?.json()?["documentType"], "advertisement");
    client.enqueue(&batch)?;
    assert!(client.poll(1)?.is_none());
    let mut lease = host.begin(provider, &boundary)?.unwrap();
    for id in 1..=2 {
        let request = lease.take()?.unwrap().json()?;
        assert_eq!(request["requestId"], id);
        let mut result = f["valid"][4]["json"].clone();
        result["requestId"] = json!(id);
        result["queryId"] = json!(format!("q{id}"));
        lease.complete(&Document::parse(
            DocumentType::Execution,
            &result.to_string(),
        )?)?;
    }
    lease.end()?;
    let received = client.poll(1)?.unwrap();
    let result = received.json()?;
    assert_eq!(result["batchId"], 1);
    assert_eq!(result["items"].as_array().unwrap().len(), 2);
    for (i, query) in result["items"].as_array().unwrap().iter().enumerate() {
        assert_eq!(query["requestId"], i + 1);
        assert_eq!(query["state"], "completed");
        assert_eq!(query["result"]["status"], "completed");
        assert_eq!(query["result"]["requestId"], i + 1);
        assert_eq!(query["result"]["sample"]["physicsSampleId"], "sample");
    }
    #[cfg(feature = "execution")]
    {
        use gua_sdk::testing::{Trace, TraceData, status};
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let mut t = Trace::new(&root, &json!({"savePolicy":"always"}))?;
        let step = t.begin("assertion", "physics")?;
        t.spatial_batch(&step, &received, Some(&client.describe()?))?;
        assert_eq!(t.complete("passed")?["saved"], true);
        let data = TraceData::read(&root.join(t.id()))?;
        assert_eq!(data.events.len(), 5);
        assert_eq!(
            data.events[1]["data"]["states"].as_array().unwrap().len(),
            2
        );
        assert_eq!(data.blobs.len(), 1);
        let evidence = data.blobs.values().next().unwrap();
        assert_eq!(evidence["result"], result);
        assert_eq!(evidence["savedRequery"], false);
        let mut player = Trace::new(&root, &json!({"profile":"player"}))?;
        assert_eq!(
            player
                .spatial_batch(&step, &received, None)
                .unwrap_err()
                .code,
            status::REJECTED
        );
    }
    assert_eq!(client.poll(1).err().unwrap().code, 11);
    rt.reset(Reset::default())?;
    assert_eq!(client.describe().err().unwrap().code, 8);
    assert!(rt.spatial_client().is_err());
    Ok(())
}

#[cfg(feature = "testing")]
#[test]
fn remote_subscription_keeps_both_enum_catalogs_and_reports_reset() -> Result<()> {
    use gua_sdk::testing::*;
    use std::{net::TcpListener, time::Duration};
    let rt = Runtime::new()?;
    rt.publish("game", &[Node::button("x", "X")])?;
    let owner = rt.observe_owner(Source::Ui("x"))?;
    let property = owner.property("phase", true, false)?;
    let mut catalog = Catalog::parse(r#"{"schemaVersion":1,"enums":[]}"#)?;
    catalog.register("game.Phase", &["First", "Last"])?;
    let phase = |name| {
        Value::parse(
            &json!({"type":"enum","enumType":"game.Phase","value":name}).to_string(),
            Some(&catalog),
        )
    };
    let first = phase("First")?;
    let last = phase("Last")?;
    property.notify(&first)?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    rt.start_bridge(port)?;
    let wait = Wait::new(Duration::from_secs(3));
    let mut sub = Client::loopback(port)?.subscribe(&wait)?;
    assert_eq!(
        sub.initial["document"]["entries"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        sub.initial["document"]["entries"][0]["value"],
        first.json()?
    );
    assert_eq!(
        sub.initial["catalogs"],
        json!([{"value": first.catalog()?}])
    );
    property.notify(&last)?;
    let delta = sub.poll(&wait)?;
    assert_eq!(delta["document"]["status"], "ok");
    let events = delta["document"]["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["kind"], "changed");
    assert_eq!(events[0]["before"], first.json()?);
    assert_eq!(events[0]["after"], last.json()?);
    assert_eq!(
        delta["catalogs"],
        json!([{"before":first.catalog()?, "after":last.catalog()?}])
    );
    assert_eq!(sub.poll(&wait)?["document"]["events"], json!([]));
    rt.reset(Reset::default())?;
    let stale = sub.poll(&wait)?;
    assert_eq!(stale["document"]["status"], "stale_session");
    assert_eq!(stale["document"]["events"], json!([]));
    sub.close(&wait)?;
    Ok(())
}

#[cfg(feature = "testing")]
#[test]
fn spatial_loopback_batch_and_cancel_use_one_connection() -> Result<()> {
    use gua_sdk::testing::*;
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    let fixture: Json = serde_json::from_str(include_str!(
        "../../../protocol/fixtures/spatial-host-r1.json"
    ))?;
    let doc = |i: usize, kind| Document::parse(kind, &fixture["valid"][i]["json"].to_string());
    let host = SpatialHost::new("remote", SpatialLimits::default())?;
    let provider = host.register(&doc(0, DocumentType::Registration)?)?;
    let rt = Runtime::new()?;
    rt.publish("spatial", &[])?;
    rt.bind_spatial(&host, provider, &doc(1, DocumentType::Owner)?)?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    rt.start_bridge(port)?;
    let client = Client::loopback(port)?;
    let wait = Wait::new(Duration::from_secs(3));
    client.version(&["spatial_read_r1"], &wait)?;
    let boundary = doc(3, DocumentType::Boundary)?;
    let request = fixture["valid"][2]["json"].clone();
    let task = client.background(&wait, move |c, w| {
        let batch = Document::parse(DocumentType::Batch, &request.to_string())?;
        c.spatial_batch(&batch, w)?.json()
    })?;
    let mut sent = 0;
    let start = Instant::now();
    while !task.is_finished() && start.elapsed() < wait.timeout {
        if let Some(mut lease) = host.begin(provider, &boundary)? {
            while let Some(request) = lease.take()? {
                let data = request.json()?;
                let mut reply = fixture["valid"][4]["json"].clone();
                reply["requestId"] = data["requestId"].clone();
                reply["queryId"] = data["queryId"].clone();
                lease.complete(&Document::parse(
                    DocumentType::Execution,
                    &reply.to_string(),
                )?)?;
                sent += 1;
            }
            lease.end()?;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let batch = task.join()?;
    assert_eq!(sent, 2);
    assert_eq!(batch["batchId"], 1);
    let items = batch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    for (i, item) in items.iter().enumerate() {
        assert_eq!(item["requestId"], i + 1);
        assert_eq!(item["result"]["requestId"], i + 1);
        assert_eq!(item["state"], "completed");
        assert_eq!(item["result"]["status"], "completed");
    }
    let mut later = fixture["valid"][2]["json"].clone();
    later["batchId"] = 2.into();
    let later = Document::parse(DocumentType::Batch, &later.to_string())?;
    let mut short = Wait::new(Duration::from_millis(400));
    short.interval = Duration::from_secs(1);
    let Err(error) = client.spatial_batch(&later, &short) else {
        panic!("unserved batch succeeded")
    };
    assert_eq!(error.code, status::TIMEOUT, "{}", error.details);
    assert_eq!(error.details["batchId"], 2);
    assert_eq!(error.details["hostConfirmed"], false);
    assert_eq!(error.details["cleanupStatus"], 0);
    Ok(())
}
