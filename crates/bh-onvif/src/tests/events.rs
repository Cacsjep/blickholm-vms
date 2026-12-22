use bh_driver::{EventKind, EventState, Fault};

use super::*;
use crate::events;

const TOPICS: &str = "<e:GetEventPropertiesResponse><w:TopicSet \
    xmlns:w=\"http://docs.oasis-open.org/wsn/t-1\" \
    xmlns:tns1=\"http://www.onvif.org/ver10/topics\" xmlns:maker=\"urn:maker\">\
    <tns1:VideoSource><MotionAlarm w:topic=\"true\"><t:MessageDescription IsProperty=\"true\"/>\
    </MotionAlarm><maker:Odd w:topic=\"true\"/></tns1:VideoSource><tns1:RuleEngine>\
    <CellMotionDetector><Motion w:topic=\"true\"/></CellMotionDetector></tns1:RuleEngine>\
    <tns1:Device><Trigger><DigitalInput w:topic=\"true\"/></Trigger></tns1:Device>\
    </w:TopicSet></e:GetEventPropertiesResponse>";

fn created() -> String {
    soap(
        "<e:CreatePullPointSubscriptionResponse><e:SubscriptionReference>\
         <a:Address xmlns:a=\"http://www.w3.org/2005/08/addressing\">http://198.51.100.9/sub?a=1\
         </a:Address><a:ReferenceParameters xmlns:a=\"http://www.w3.org/2005/08/addressing\">\
         <x:Id xmlns:x=\"urn:maker\" x:k=\"&lt;\">7&amp;8</x:Id></a:ReferenceParameters>\
         </e:SubscriptionReference><n:CurrentTime>2026-12-22T10:00:00Z</n:CurrentTime>\
         <n:TerminationTime>2026-12-22T10:01:00Z</n:TerminationTime>\
         </e:CreatePullPointSubscriptionResponse>",
    )
}

fn message(topic: &str, operation: &str, source: &str, data: &str) -> String {
    format!(
        "<n:NotificationMessage><n:Topic xmlns:z=\"http://www.onvif.org/ver10/topics\">{topic}\
         </n:Topic><n:Message><t:Message UtcTime=\"2026-12-22T10:00:00Z\" \
         PropertyOperation=\"{operation}\"><t:Source>{source}</t:Source><t:Data>{data}</t:Data>\
         </t:Message></n:Message></n:NotificationMessage>"
    )
}

fn pulled(now: &str, until: &str, messages: &str) -> String {
    soap(&format!(
        "<e:PullMessagesResponse><e:CurrentTime>2026-12-22T{now}Z</e:CurrentTime>\
         <e:TerminationTime>2026-12-22T{until}Z</e:TerminationTime>{messages}\
         </e:PullMessagesResponse>"
    ))
}

#[test]
fn only_topics_of_onvif_are_listed() {
    let listed = parsed(
        EVENTS,
        "GetEventProperties",
        TOPICS,
        events::read_properties,
    );
    assert_eq!(
        listed.onvif,
        [
            "VideoSource/MotionAlarm",
            "RuleEngine/CellMotionDetector/Motion",
            "Device/Trigger/DigitalInput"
        ]
    );
    assert_eq!(listed.all[1], "VideoSource/Odd");
}

#[tokio::test]
async fn motion_and_input_arrive_and_a_loss_is_told() {
    let messages = [
        message(
            "z:VideoSource/MotionAlarm",
            "Initialized",
            "<t:SimpleItem Name=\"Source\" Value=\"v0\"/>",
            "<t:SimpleItem Name=\"State\" Value=\"false\"/>",
        ),
        // The same motion a second time, from a topic that does not count.
        message(
            "z:RuleEngine/CellMotionDetector/Motion",
            "Changed",
            "",
            "<t:SimpleItem Name=\"IsMotion\" Value=\"true\"/>",
        ),
        message(
            "z:Device/Trigger/DigitalInput",
            "Changed",
            "<t:SimpleItem Name=\"InputToken\" Value=\"1\"/>",
            "<t:SimpleItem Name=\"LogicalState\" Value=\"true\"/>",
        ),
        "<n:NotificationMessage/>".to_owned(),
    ]
    .concat();
    let mut steps = open_camera();
    steps.extend([
        ("GetEventProperties", soap(TOPICS)),
        (
            "tns1:VideoSource/MotionAlarm|tns1:Device/Trigger/DigitalInput<",
            http(
                "400 Bad Request",
                "",
                &fault_body("n:InvalidFilterFault", "x"),
            ),
        ),
        ("CreatePullPointSubscription", created()),
        ("PullMessages", pulled("10:00:01", "10:01:01", &messages)),
        ("PullMessages", pulled("10:00:21", "10:01:01", "")),
        ("PullMessages", pulled("10:00:41", "10:01:01", "")),
        (
            "Renew",
            soap(
                "<n:RenewResponse><n:TerminationTime>2026-12-22T10:01:41Z</n:TerminationTime>\
                 </n:RenewResponse>",
            ),
        ),
        ("PullMessages", String::new()),
        ("Unsubscribe", soap("<n:UnsubscribeResponse/>")),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let kinds = [EventKind::Motion, EventKind::Tampering, EventKind::Input];
    let mut subscription = camera.subscribe(&kinds).await.unwrap();
    assert_eq!(subscription.missing(), [EventKind::Tampering]);

    let events = subscription.next().await.unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].kind, EventKind::Motion);
    assert_eq!(events[0].state, Some(EventState::End));
    assert!(events[0].present);
    assert_eq!(events[0].topic, "z:VideoSource/MotionAlarm");
    assert_eq!(events[1].kind, EventKind::Input);
    assert_eq!(events[1].state, Some(EventState::Start));
    assert_eq!(events[1].source.as_ref().unwrap().token, "1");

    assert!(subscription.next().await.unwrap().is_empty());
    assert!(subscription.next().await.unwrap().is_empty());
    let failure = subscription.next().await.unwrap_err();
    assert!(matches!(
        failure.fault,
        Fault::EventsLost { since: Some(_) }
    ));
    assert!(failure.detail.contains("driver.net.lost"));
    subscription.end().await.unwrap();

    let asked = fake.asked().await;
    let pull = &asked[6];
    assert!(pull.starts_with("POST /sub?a=1 "));
    assert!(pull.contains("<wsa:To>http://198.51.100.9/sub?a=1</wsa:To>"));
    assert!(pull.contains(
        "<p:Id xmlns:p=\"urn:maker\" xmlns:a0=\"urn:maker\" a0:k=\"&lt;\" \
         wsa:IsReferenceParameter=\"true\">7&amp;8</p:Id>"
    ));
    assert!(pull.contains("PT20S"));
}

#[tokio::test]
async fn a_camera_without_a_place_says_how_many_it_has() {
    let mut steps = open_camera();
    steps.extend([
        ("GetEventProperties", http("500 Error", "", "")),
        (
            "CreatePullPointSubscription",
            fault("500 Error", "ter:MaxSubscriptions"),
        ),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let failure = camera.subscribe(&[]).await.unwrap_err();
    assert_eq!(failure.fault, Fault::EventsFull { limit: Some(4) });
    fake.asked().await;
}

#[tokio::test]
async fn a_shorter_wait_is_taken_over() {
    let refused = envelope(
        "<E:Fault><E:Code><E:Value>E:Sender</E:Value></E:Code><E:Reason><E:Text>x</E:Text>\
         </E:Reason><E:Detail><e:PullMessagesFaultResponse><e:MaxTimeout>PT5S</e:MaxTimeout>\
         <e:MaxMessageLimit>10</e:MaxMessageLimit></e:PullMessagesFaultResponse></E:Detail>\
         </E:Fault>",
    );
    let mut steps = open_camera();
    steps.extend([
        ("GetEventProperties", soap(TOPICS)),
        ("CreatePullPointSubscription", created()),
        ("PT20S", http("400 Bad Request", "", &refused)),
        ("PT5S", pulled("10:00:01", "10:01:01", "")),
    ]);
    let fake = fake(steps).await;
    let camera = fake.connect().await;
    let mut subscription = camera.subscribe(&[]).await.unwrap();
    assert!(subscription.next().await.unwrap().is_empty());
    fake.asked().await;
}
