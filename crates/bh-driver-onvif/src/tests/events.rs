//! Events, also after the camera lost them.

use super::*;

#[tokio::test]
async fn events_go_on_after_the_camera_lost_them() {
    let input = |operation: &str, state: bool| {
        format!(
            "<v:CurrentTime>2026-12-22T10:00:00Z</v:CurrentTime>\
             <v:TerminationTime>2026-12-22T11:00:00Z</v:TerminationTime><n:NotificationMessage>\
             <n:Topic xmlns:o=\"http://www.onvif.org/ver10/topics\">\
             o:Device/Trigger/DigitalInput</n:Topic><n:Message><t:Message \
             UtcTime=\"2026-12-22T10:00:00Z\" PropertyOperation=\"{operation}\"><t:Source>\
             <t:SimpleItem Name=\"InputToken\" Value=\"1\"/></t:Source><t:Data>\
             <t:SimpleItem Name=\"LogicalState\" Value=\"{state}\"/></t:Data></t:Message>\
             </n:Message></n:NotificationMessage>"
        )
    };
    let fake = Fake::new(|port| {
        let mut answers = usual(port, 1);
        let created = format!(
            "<v:SubscriptionReference><a:Address>http://127.0.0.1:{port}/one</a:Address>\
             </v:SubscriptionReference><n:CurrentTime>2026-12-22T10:00:00Z</n:CurrentTime>\
             <n:TerminationTime>2026-12-22T11:00:00Z</n:TerminationTime>"
        );
        answers.push(("CreatePullPointSubscription", "v", created));
        answers.push(("PullMessages", "v", input("Initialized", false)));
        answers.push(("PullMessages", "v", input("Changed", true)));
        // The subscription is gone.
        answers.push(("PullMessages", NO, String::new()));
        answers.push(("PullMessages", "v", input("Initialized", false)));
        answers
    })
    .await;
    let at = at();
    let device = connected(&fake, &at).await.device;
    let sink = Collector::default();
    let watching = device.events().unwrap().watch(call(&at), &[], &sink);
    let enough = async {
        while sink.events.lock().unwrap().len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        ended = watching => panic!("{ended:?}"),
        waited = timeout(LONG, enough) => waited.unwrap(),
    }
    let events = sink.events.lock().unwrap();
    let states: Vec<(EventState, bool)> =
        events.iter().map(|one| (one.state, one.present)).collect();
    let wanted = [
        (EventState::End, true),
        (EventState::Start, false),
        (EventState::End, true),
    ];
    assert_eq!(states[..3], wanted);
    assert!(
        events
            .iter()
            .all(|one| one.part == "input:1" && one.kind == EventKind::Input)
    );
    assert!(fake.count("CreatePullPointSubscription>") >= 2);
}
