// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::{
    API_VERSION, Calendar, CalendarColor, CalendarEvent, CalendarInfo, CalendarLabels, Detail,
    DisplayEvent, DisplaySettings, EventError, InstanceId, Language, Layout, LessonState, Page,
    PageId, PaneStatus, PaneView, Snapshot, TextLine, Timetable, TimetableDay, TimetableLesson,
    TimetablePeriod, TimetableWeek, VersionMismatch,
};
use serde_json::json;

fn settings() -> DisplaySettings {
    DisplaySettings {
        language: Language::De,
        blank_timeout_seconds: 300,
    }
}

fn pane() -> PaneView {
    PaneView {
        instance_id: InstanceId("clock-1".into()),
        title: "Uhr".into(),
        status: PaneStatus {
            updated_at_text: Some("Stand: 14:05".into()),
            stale: true,
            error_text: Some("Zeitüberschreitung".into()),
            refreshable: true,
            refreshing: true,
        },
        layout: Layout::Text {
            lines: vec![
                TextLine {
                    text: "14:05".into(),
                    detail: None,
                },
                TextLine {
                    text: "Mi., 3. Dez.".into(),
                    detail: Some(Detail {
                        title: "Mittwoch".into(),
                        lines: vec!["3. Dezember 2026".into(), "KW 49".into()],
                    }),
                },
            ],
        },
    }
}

fn snapshot() -> Snapshot {
    Snapshot::new(
        settings(),
        vec![
            Page {
                id: PageId("today".into()),
                title: "Heute".into(),
                panes: vec![pane()],
            },
            Page {
                id: PageId("empty".into()),
                title: "Leer".into(),
                panes: vec![],
            },
        ],
    )
}

fn round_trip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
}

#[test]
fn types_round_trip() {
    assert_eq!(round_trip(&snapshot()), snapshot());
    assert_eq!(round_trip(&settings()), settings());
    assert_eq!(round_trip(&Language::En), Language::En);
    assert_eq!(round_trip(&pane()), pane());
    assert_eq!(round_trip(&PaneStatus::default()), PaneStatus::default());
}

#[test]
fn events_round_trip() {
    let events = [
        DisplayEvent::PaneUpdated(pane()),
        DisplayEvent::LayoutChanged(snapshot()),
        DisplayEvent::SettingsChanged(DisplaySettings {
            language: Language::En,
            blank_timeout_seconds: 60,
        }),
    ];
    for event in events {
        let data = event.data();
        assert!(!data.contains('\n'), "SSE data must be one line: {data}");
        let parsed = DisplayEvent::parse(event.name(), &data).unwrap();
        assert_eq!(parsed, event);
    }
}

#[test]
fn event_names() {
    assert_eq!(DisplayEvent::PaneUpdated(pane()).name(), "pane-updated");
    assert_eq!(
        DisplayEvent::LayoutChanged(snapshot()).name(),
        "layout-changed"
    );
    assert_eq!(
        DisplayEvent::SettingsChanged(settings()).name(),
        "settings-changed"
    );
}

// the JSON shape is the contract with clients, so it is spelled out instead of only round-tripped
#[test]
fn wire_format() {
    let snapshot = Snapshot::new(
        settings(),
        vec![Page {
            id: PageId("today".into()),
            title: "Heute".into(),
            panes: vec![PaneView {
                instance_id: InstanceId("clock-1".into()),
                title: "Uhr".into(),
                status: PaneStatus::default(),
                layout: Layout::Text {
                    lines: vec![TextLine {
                        text: "14:05".into(),
                        detail: None,
                    }],
                },
            }],
        }],
    );
    let expected = json!({
        "api_version": 1,
        "settings": { "language": "de", "blank_timeout_seconds": 300 },
        "pages": [{
            "id": "today",
            "title": "Heute",
            "panes": [{
                "instance_id": "clock-1",
                "title": "Uhr",
                "status": {
                    "updated_at_text": null,
                    "stale": false,
                    "error_text": null,
                    "refreshable": false,
                    "refreshing": false,
                },
                "layout": { "kind": "text", "lines": [{ "text": "14:05", "detail": null }] },
            }],
        }],
    });
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), expected);
}

#[test]
fn paths_carry_the_version() {
    let prefix = format!("/api/v{API_VERSION}/display/");
    assert!(infokiosk_protocol::paths::SNAPSHOT.starts_with(&prefix));
    assert!(infokiosk_protocol::paths::EVENTS.starts_with(&prefix));
    assert!(infokiosk_protocol::paths::PANE_REFRESH.starts_with(&prefix));
}

#[test]
fn matching_version_is_accepted() {
    assert_eq!(snapshot().check_version(), Ok(()));
}

#[test]
fn version_mismatch_is_rejected() {
    let mut newer = snapshot();
    newer.api_version = API_VERSION + 1;
    let data = DisplayEvent::LayoutChanged(newer).data();

    let DisplayEvent::LayoutChanged(received) =
        DisplayEvent::parse(DisplayEvent::LAYOUT_CHANGED, &data).unwrap()
    else {
        panic!("wrong event variant");
    };
    let error = received.check_version().unwrap_err();
    assert_eq!(
        error,
        VersionMismatch {
            expected: API_VERSION,
            received: API_VERSION + 1
        }
    );
    assert_eq!(
        error.to_string(),
        "display API version mismatch: expected v1, received v2"
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let mut value = serde_json::to_value(settings()).unwrap();
    value["added_in_a_later_server"] = json!(true);
    let parsed: DisplaySettings = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, settings());
}

#[test]
fn unknown_event_is_an_error() {
    let error = DisplayEvent::parse("pane-exploded", "{}").unwrap_err();
    assert!(matches!(error, EventError::UnknownEvent(name) if name == "pane-exploded"));
}

#[test]
fn invalid_event_data_is_an_error() {
    let error =
        DisplayEvent::parse(DisplayEvent::SETTINGS_CHANGED, r#"{"language":"fr"}"#).unwrap_err();
    assert!(
        matches!(error, EventError::InvalidData { event, .. } if event == "settings-changed"),
        "{error:?}"
    );
}

#[test]
fn unknown_layout_kind_is_an_error() {
    let mut value = serde_json::to_value(pane()).unwrap();
    value["layout"]["kind"] = json!("hologram");
    assert!(serde_json::from_value::<PaneView>(value).is_err());
}

#[test]
fn pane_status_without_refresh_fields_is_not_refreshable() {
    let status: PaneStatus =
        serde_json::from_str(r#"{"updated_at_text": null, "stale": false, "error_text": null}"#)
            .unwrap();
    assert_eq!(status, PaneStatus::default());
}

#[test]
fn pane_refresh_path_has_the_id() {
    assert_eq!(
        infokiosk_protocol::paths::pane_refresh("news"),
        "/api/v1/display/panes/news/refresh"
    );
}

#[test]
fn timetable_wire_format() {
    let layout = Layout::Timetable(Timetable {
        weeks: vec![TimetableWeek {
            days: vec![TimetableDay {
                label: "Mo., 30. November".into(),
                today: true,
                note: None,
            }],
            periods: vec![TimetablePeriod {
                label: "1".into(),
                time: "08:00".into(),
            }],
            lessons: vec![TimetableLesson {
                day: 0,
                period: 0,
                span: 2,
                lane: 1,
                lanes: 2,
                subject: "ma".into(),
                teacher: "Sf".into(),
                room: "212".into(),
                state: LessonState::Cancelled,
                note: true,
                detail: Detail {
                    title: "Mathematik".into(),
                    lines: vec!["Entfällt".into()],
                },
            }],
        }],
        current: 0,
    });
    let expected = json!({
        "kind": "timetable",
        "weeks": [{
            "days": [{ "label": "Mo., 30. November", "today": true, "note": null }],
            "periods": [{ "label": "1", "time": "08:00" }],
            "lessons": [{
                "day": 0, "period": 0, "span": 2, "lane": 1, "lanes": 2,
                "subject": "ma", "teacher": "Sf", "room": "212", "state": "cancelled",
                "note": true,
                "detail": { "title": "Mathematik", "lines": ["Entfällt"] },
            }],
        }],
        "current": 0,
    });
    assert_eq!(serde_json::to_value(&layout).unwrap(), expected);
    assert_eq!(round_trip(&layout), layout);
}

#[test]
fn calendar_wire_format() {
    let layout = Layout::Calendar(Box::new(Calendar {
        calendars: vec![CalendarInfo {
            name: "Familie".into(),
            color: CalendarColor::Teal,
        }],
        from: "2026-11-01".into(),
        to: "2027-03-01".into(),
        today: "2026-12-05".into(),
        labels: CalendarLabels {
            weekdays: vec!["Mo.".into()],
            months: vec!["Januar".into()],
        },
        events: vec![CalendarEvent {
            calendar: 0,
            title: "Chor".into(),
            all_day: false,
            start: "2026-12-09T18:00".into(),
            end: "2026-12-09T19:45".into(),
            detail: Detail {
                title: "Chor".into(),
                lines: vec!["Mi., 9. Dezember, 18:00–19:45".into()],
            },
        }],
    }));
    let expected = json!({
        "kind": "calendar",
        "calendars": [{ "name": "Familie", "color": "teal" }],
        "from": "2026-11-01",
        "to": "2027-03-01",
        "today": "2026-12-05",
        "labels": { "weekdays": ["Mo."], "months": ["Januar"] },
        "events": [{
            "calendar": 0, "title": "Chor", "all_day": false,
            "start": "2026-12-09T18:00", "end": "2026-12-09T19:45",
            "detail": { "title": "Chor", "lines": ["Mi., 9. Dezember, 18:00–19:45"] },
        }],
    });
    assert_eq!(serde_json::to_value(&layout).unwrap(), expected);
    assert_eq!(round_trip(&layout), layout);
}

#[test]
fn pane_calendar_path_has_the_id_and_range() {
    assert_eq!(
        infokiosk_protocol::paths::pane_calendar("cal", "2027-05-01", "2027-06-01"),
        "/api/v1/display/panes/cal/calendar?from=2027-05-01&to=2027-06-01"
    );
}
