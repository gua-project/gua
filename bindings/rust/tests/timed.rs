#![cfg(feature = "testing")]
use gua_sdk::{testing::*, *};
use std::{cell::Cell, time::Duration};

const PLAN: &str = include_str!("../../../protocol/fixtures/timed-testing-v1.json");
fn runtime() -> Result<Runtime> {
    let mut rt = Runtime::new()?;
    rt.enable_inputs(
        Inputs {
            keyboard: true,
            semantic: true,
            text: true,
            ..Default::default()
        },
        || {},
    )?;
    rt.publish("timed", &[])?;
    Ok(rt)
}

#[test]
fn deadlines_leases_and_conversion_are_checked_before_execution() -> Result<()> {
    let base = TimedSegment::parse(PLAN)?;
    let plan = base.document();
    let mut short = plan.clone();
    short["inputs"][0]["leaseMilliseconds"] = 1750.into();
    assert!(TimedSegment::parse(&short.to_string()).is_err());
    let mut unclosed = plan.clone();
    unclosed["inputs"].as_array_mut().unwrap().pop();
    assert!(TimedSegment::parse(&unclosed.to_string()).is_err());
    for invalid in [
        PLAN.replace("\"kind\": 2", r#""kind":2,"k\u0069nd":2"#),
        PLAN.replace("\"phrase\"", "\"\\u3000\""),
        PLAN.replace("\"phrase\"", "\"phrase\",\"value\":\"leak\""),
        PLAN.replace("20, \"kind\"", "21, \"kind\""),
        PLAN.replace("1500", "270"),
        PLAN.replace("\"durationMilliseconds\": 20,", ""),
    ] {
        assert!(TimedSegment::parse(&invalid).is_err());
    }
    let rec = json!({"schemaVersion":2,"steps":[
        {"action":"game_input","relativeMilliseconds":0,"preRevision":1,"postRevision":1,"sensitive":false,
          "operation":"key_down","arguments":{"code":"Space","leaseMs":0}},
        {"action":"game_input","relativeMilliseconds":20,"preRevision":1,"postRevision":1,"sensitive":false,
          "operation":"key_up","arguments":{"code":"Space"}}
    ]});
    let options = json!({"durationMilliseconds":20,"maxLatenessMilliseconds":50,
        "executionTimeoutMilliseconds":200,"cleanupTimeoutMilliseconds":100});
    let timed = TimedSegment::from_recording(&rec.to_string(), &options)?;
    let data = timed.document();
    assert_eq!(data["timingProvenance"], "legacy-unknown");
    assert_eq!(data["inputs"].as_array().unwrap().len(), 2);
    assert_eq!(data["inputs"][0]["leaseMilliseconds"], 5000);
    assert_eq!(data["inputs"][1]["offsetMilliseconds"], 20);
    assert!(
        TimedSegment::from_recording(
            &rec.to_string()
                .replace("\"key_up\"", "\"key_up\",\"waitCondition\":\"visible:a\""),
            &options
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn delayed_completion_does_not_delay_release_or_leak_the_resolved_value() -> Result<()> {
    let mut rt = runtime()?;
    let segment = TimedSegment::parse(PLAN)?;
    let mut order = vec![];
    let mut hold = None;
    let result = segment.run(
        &mut rt,
        Profile::Debug,
        None,
        |k| (k == "phrase").then(|| json!("秘密🙂")),
        |_| false,
        |host| {
            while let Some(req) = host.consume_input()? {
                order.push((req.id(), req.operation));
                match req.operation {
                    Operation::Down => hold = Some(req),
                    Operation::Set => {
                        assert_eq!(req.value, "秘密🙂");
                        assert!(req.sensitive);
                        req.succeed()?;
                    }
                    Operation::Up => {
                        req.succeed()?;
                        hold.take().unwrap().succeed()?;
                    }
                    Operation::ReleaseAll => req.succeed()?,
                    _ => panic!("unexpected dispatch"),
                }
            }
            Ok(())
        },
    )?;
    result.require_success()?;
    assert_eq!(
        order,
        [
            (1, Operation::Down),
            (2, Operation::Set),
            (3, Operation::Up),
            (4, Operation::ReleaseAll)
        ]
    );
    let data = &result.envelope()["result"];
    assert!(!data.to_string().contains("秘密"));
    assert_eq!(data["applicationTimingConfirmed"], false);
    assert_eq!(data["neutralConfirmed"], true);
    let rows = data["inputs"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["requestId"], (i + 1).to_string());
        assert_eq!(row["succeeded"], true);
        assert!(row["hostAppliedMilliseconds"].is_null());
    }
    let release = rows[2]["sentMilliseconds"].as_f64().unwrap();
    assert!(release >= 20. && rows[0]["resultReceivedMilliseconds"].as_f64().unwrap() >= release);
    for (field, value) in [
        ("requestId", json!("1")),
        ("resultReceivedMilliseconds", Json::Null),
        ("hostAppliedMilliseconds", json!(900)),
        ("sentMilliseconds", json!(1)),
    ] {
        let mut broken = result.envelope().clone();
        broken["result"]["inputs"][2][field] = value;
        assert!(TimedResult::parse(&broken.to_string()).is_err());
    }
    Ok(())
}

#[test]
fn preflight_and_midflight_cancellation_have_separate_cleanup_evidence() -> Result<()> {
    let mut rt = runtime()?;
    let segment = TimedSegment::parse(PLAN)?;
    let token = CancelToken::new()?;
    token.cancel();
    let Err(e) = segment.run(
        &mut rt,
        Profile::Debug,
        Some(&token),
        |_| panic!(),
        |_| panic!(),
        |_| panic!(),
    ) else {
        panic!()
    };
    assert_eq!(e.code, status::CANCELLED);
    for (field, value) in [
        ("clock", json!(1)),
        ("requireApplicationTimes", json!(true)),
        ("requireSameTickApplication", json!(true)),
    ] {
        let mut invalid = segment.document().clone();
        invalid[field] = value;
        let segment = TimedSegment::parse(&invalid.to_string())?;
        let Err(e) = segment.run(
            &mut rt,
            Profile::Debug,
            None,
            |_| panic!(),
            |_| panic!(),
            |_| panic!(),
        ) else {
            panic!()
        };
        assert_eq!(e.code, status::UNSUPPORTED);
    }
    let Err(e) = segment.run(
        &mut rt,
        Profile::Debug,
        None,
        |_| Some(json!("x".repeat(41))),
        |_| false,
        |_| panic!(),
    ) else {
        panic!()
    };
    assert_eq!(e.code, status::INVALID);
    assert!(rt.consume_input()?.is_none());
    let token = CancelToken::new()?;
    let mut hold = None;
    let releases = Cell::new(0);
    let result = segment.run(
        &mut rt,
        Profile::Debug,
        Some(&token),
        |_| Some(json!("x")),
        |_| false,
        |host| {
            while let Some(req) = host.consume_input()? {
                match req.operation {
                    Operation::Down => {
                        assert_eq!(req.id(), 1);
                        hold = Some(req);
                        token.cancel();
                    }
                    Operation::Set => req.succeed()?,
                    Operation::ReleaseAll => {
                        releases.set(releases.get() + 1);
                        req.succeed()?;
                        if let Some(late) = hold.take() {
                            late.succeed()?;
                        }
                    }
                    _ => panic!("sent unscheduled request"),
                }
            }
            Ok(())
        },
    )?;
    assert_eq!(
        result.require_success().unwrap_err().code,
        status::CANCELLED
    );
    let r = &result.envelope()["result"];
    assert_eq!(r["failureCode"], "caller-cancelled");
    assert_eq!(r["neutralConfirmed"], true);
    assert_eq!(releases.get(), 2);
    assert!(r["inputs"][2]["sentMilliseconds"].is_null());
    Ok(())
}

#[test]
fn expiry_and_missing_cleanup_cannot_succeed() -> Result<()> {
    for expire in [true, false] {
        let mut rt = runtime()?;
        let plan = PLAN.replace("800", "40");
        let mut dropped = None;
        let result = TimedSegment::parse(&plan)?.run(
            &mut rt,
            Profile::Debug,
            None,
            |_| Some(json!("x")),
            |_| false,
            |host| {
                while let Some(req) = host.consume_input()? {
                    if !expire && req.operation == Operation::ReleaseAll {
                        dropped = Some(req);
                        std::thread::sleep(Duration::from_millis(2));
                        break;
                    }
                    let down = req.operation == Operation::Down;
                    req.succeed()?;
                    if down && expire {
                        assert_eq!(host.tick_leases(6000.)?, 1);
                    }
                }
                Ok(())
            },
        )?;
        assert_eq!(result.require_success().unwrap_err().code, status::FAILED);
        let r = &result.envelope()["result"];
        assert_eq!(r["neutralConfirmed"], false);
        assert_eq!(
            r["failureCode"],
            if expire {
                "lease-expired-before-release"
            } else {
                "cleanup-unconfirmed"
            }
        );
    }
    Ok(())
}
