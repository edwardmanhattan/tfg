//! Backend clients, split by responsibility:
//!
//! - [`PollSource`]: one poll round -> the fixes seen this round.
//! - [`replay`]: dev fixture replay ([`FileReplay`]) and the serve clock.
//! - [`auth`]: login, refresh, gate probe, keyring.
//! - [`session`]: the access token's lifetime, kept alive by rotating the
//!   refresh chain before it is refused.
//! - [`master`]: master-data reads, session-users rows, hull specs.
//! - [`feed`]: snapshot REST, publication shapes.
//! - [`live`]: socket actor, bridge, refusal policy.
//! - [`press`]: the creation flow's press — `commit::Write` onto Minos, with
//!   the role map, the staged-id resolution and the node diff it needs.
//!
//! The parent keeps the trait, the legacy mock clients, the shared
//! envelope helper, and the tests. Everything else lives below.

mod auth;
mod error;
mod feed;
mod live;
mod master;
mod press;
mod replay;
mod session;

pub use error::BackendError;

pub use session::{TokenEvent, TokenKeeper};

pub use auth::{
    AppRole, AuthenticatedUser, MinosAuth, TokenPair, keyring_clear, keyring_load, keyring_save,
    last_user_clear, last_user_load, last_user_save,
};
pub use feed::{GameMsg, MinosRest, Snapshot};
pub use live::{LIVE_BACKOFF_BASE_SECS, LIVE_BACKOFF_CAP_SECS, LiveCmd, LiveEvent, LiveWire};
pub use master::{
    AssetGroup, BackendUser, CurrentStepAsking, CurrentStepPlaying, CurrentStepScenario,
    CurrentStepStep, CurrentStepView, DeleteOutcome, EchelonLevel, EmbarkationCandidate,
    EmbarkationResult, EmbarkedUnit, GameClock, GameClockSegment, GameDetail, GameFix, GameHullPos,
    GameOrderEvent, GamePace, GamePlacement, GamePositionFix, GamePositionUpdate,
    GameReadinessView, GameRole, GameRow, GameScenario, GameScenarioStep, GameScenarioSubstep,
    GameStepRun, GameUnit, GameUpdate, HierarchyNode, HullSpec, ImageManifest, InboxMsg, InboxPage,
    JoinResult, Judgement, MinosMaster, MissionStep, MissionSubstep, MsgAddressee, MsgAddressing,
    MsgBlockedPost, MsgDegree, MsgDraft, MsgPost, MsgRecipient, NewGame, OrderOutcome, OverCapacity, Participant, PlacementList, PositionList,
    PositionSet, RegisterContent, RelatedHull, RelatedPerson, RelatedPost, Review,
    ScenarioMission, ScenarioRole,
    ServiceBranchCount, StagedOrder, StagedOrderList, StagedOrderScope, StepReadiness,
    StepReadinessPerson, StepRelated, StepRewind, TableData, TimeWindow, TimelineEvent,
    TimelinePage, UnitCapacity, UnitCommander, UnitImageEntry, UnitSpeedEntry, UnitSpeeds,
    actual_to_rfc3339, assumed_hhmm_to_rfc3339, clock_offset, date_ok, hhmm_ok, hhmm_window_ok,
    local_offset, same_instant,
};
pub use press::MasterTransport;
pub use replay::{FileReplay, now_ts};
// Shared with live.rs and the tests below; not public API.
pub(crate) use feed::FeedEvent;
pub(crate) use feed::{
    parse_message_event, parse_order_event, parse_positions_event_for_game,
};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::geo::track::Fix;

pub trait PollSource {
    fn poll(&mut self) -> Result<Vec<Fix>, BackendError>;
}

/// Mock HTTP source (M10): `GET {base_url}/v0/positions` returning a
/// The Centrifugo socket URL for a Minos REST base, both shells' rule.
///
/// `https://host/api/v1` connects `wss://host/connection/websocket`;
/// `http://host:PORT` connects `ws://host:8000/connection/websocket`
/// (the local Centrifugo port). Pure string work, and the reason it lives
/// here rather than on either shell: the egui console and the GPUI one
/// must derive the SAME socket from the SAME base, or a handoff would
/// silently point one shell at the wrong wire.
pub fn websocket_url(base_url: &str) -> String {
    let (scheme, rest) = match base_url.split_once("://") {
        Some((s, r)) => (s, r),
        None => ("http", base_url),
    };
    let hostport = rest.split('/').next().unwrap_or(rest);
    let host = hostport.split(':').next().unwrap_or(hostport);
    if scheme == "https" {
        format!("wss://{host}/connection/websocket")
    } else {
        format!("ws://{host}:8000/connection/websocket")
    }
}

#[cfg(test)]
mod url_tests {
    use super::websocket_url;

    #[test]
    fn https_bases_get_the_secure_socket() {
        assert_eq!(
            websocket_url("https://api.tfg.development.crossnet.co.id/api/v1"),
            "wss://api.tfg.development.crossnet.co.id/connection/websocket"
        );
    }

    #[test]
    fn a_local_http_base_gets_the_dev_centrifugo_port() {
        assert_eq!(
            websocket_url("http://127.0.0.1:8080/api/v1"),
            "ws://127.0.0.1:8000/connection/websocket"
        );
    }
}

/// JSON array of wire fixes, served by `examples/mock_backend.rs`.
/// Explicit mock/replay compatibility only — this is NOT the Minos
/// integration (Minos is `GET /api/v1/live-feed/positions` with a
/// bearer envelope via [`MinosRest`], plus the Centrifugo socket via
/// [`LiveWire`]). Nothing here may be mistaken for a backend route.
pub struct MockPoll {
    base_url: String,
    client: reqwest::blocking::Client,
}

impl MockPoll {
    pub fn new(base_url: &str) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client,
        })
    }
}

impl PollSource for MockPoll {
    fn poll(&mut self) -> Result<Vec<Fix>, BackendError> {
        let url = format!("{}/v0/positions", self.base_url);
        let fixes: Vec<serde_json::Value> = self.client.get(&url).send()?.json()?;
        replay::parse_frame(fixes).map_err(BackendError::Other)
    }
}

/// Invite record (slice v, grill #30): a code binding a roster user to a
/// seat label. Issued locally by the organizer (source of truth) and
/// mirrored to the mock backend when connected; redemption over the
/// network is a later slice — the mock validates codes today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub code: String,
    pub user: String,
    pub seat: String,
    pub redeemed: bool,
}

/// Identity endpoints against the mock (later real) backend: issue, list,
/// redeem. Same contract style as [`MockPoll`]: base URL + blocking client.
pub struct InviteClient {
    base_url: String,
    client: reqwest::blocking::Client,
}

impl InviteClient {
    pub fn new(base_url: &str) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client,
        })
    }

    /// Mirror a locally issued record: the mock honors the client code
    /// when unused and mints `TFG-XXXX` otherwise.
    pub fn issue(&self, user: &str, seat: &str, code: &str) -> Result<Invite, String> {
        self.client
            .post(&format!("{}/v0/invites", self.base_url))
            .json(&serde_json::json!({"user": user, "seat": seat, "code": code}))
            .send()
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .map_err(|e| e.to_string())
    }

    /// All records the backend holds.
    pub fn list(&self) -> Result<Vec<Invite>, String> {
        self.client
            .get(&format!("{}/v0/invites", self.base_url))
            .send()
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .map_err(|e| e.to_string())
    }

    /// Validate a code (the future login path): marks it redeemed.
    /// Unknown codes fail loud via the backend's 404.
    pub fn redeem(&self, code: &str) -> Result<Invite, String> {
        self.client
            .post(&format!("{}/v0/invites/redeem", self.base_url))
            .json(&serde_json::json!({"code": code}))
            .send()
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .map_err(|e| e.to_string())
    }
}

/// The reporting handle a refusal carries: `X-Request-ID`.
///
/// THE API ASKS TO BE QUOTED THIS when a failure is reported, and a 5xx
/// carries no envelope to put it in. It is read off the response BEFORE the
/// body is consumed, because reading the body takes the response with it.
pub(crate) fn request_id_of(resp: &reqwest::blocking::Response) -> Option<String> {
    resp.headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Unwrap the Minos envelope `{status_code, message, data}`: non-2xx
/// becomes a classified [`BackendError`] (401/403 by variant, the rest
/// with status), success yields `data`. Shared with the submodules.
pub(crate) fn unwrap_envelope(
    resp: reqwest::blocking::Response,
) -> Result<serde_json::Value, BackendError> {
    let status = resp.status();
    let request_id = request_id_of(&resp);
    let body: serde_json::Value = resp.json()?;
    if !status.is_success() {
        return Err(BackendError::http_error(status.as_u16(), &body, request_id));
    }
    Ok(body["data"].clone())
}

/// Decode one envelope payload into its typed wire shape.
///
/// This is the typed half of [`unwrap_envelope`]: a missing `data` becomes
/// `Null` and fails the decode, and a required field the server stopped
/// sending is a visible [`BackendError::Decode`] rather than a zero or an
/// empty string. Endpoints move onto this seam one at a time.
pub(crate) fn decode<T: DeserializeOwned>(
    data: serde_json::Value,
) -> Result<T, BackendError> {
    serde_json::from_value(data).map_err(BackendError::Decode)
}

/// Envelope with its cursor page block (timeline): data plus the
/// metadata the load-more control binds to. Absent metadata reads as
/// a single final page, never an error.
pub(crate) fn unwrap_envelope_page(
    resp: reqwest::blocking::Response,
) -> Result<(serde_json::Value, serde_json::Value), BackendError> {
    let status = resp.status();
    let request_id = request_id_of(&resp);
    let body: serde_json::Value = resp.json()?;
    if !status.is_success() {
        return Err(BackendError::http_error(status.as_u16(), &body, request_id));
    }
    Ok((body["data"].clone(), body["metadata"].clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::track::FixSource;

    /// Manifest parsing is pure JSON work, so it is tested against
    /// the envelope shape without a server: dimensions present,
    /// dimensions absent, and the coverage counter.
    #[test]
    fn image_manifest_reads_pixel_dimensions_and_coverage() {
        let data = serde_json::json!({
            "content_changed_at": "2026-09-24T10:00:00Z",
            "etag": "\"asset-v1\"",
            "entry_count": 2,
            "units_without_image_count": 7,
            "entries": [
                {
                    "asset_kind": "unit_image",
                    "id_unit": 6006,
                    "name": "KRI Ahmad Yani",
                    "hull_number": "381",
                    "file_name": "images/6006.png",
                    "content_type": "image/png",
                    "size_bytes": 4096,
                    "width_px": 512,
                    "height_px": 256,
                    "loa_m": 120.5,
                    "beam_m": 16.2
                },
                {
                    "asset_kind": "unit_image",
                    "id_unit": 6020,
                    "name": "KRI 상담",
                    "file_name": "images/6020.jpg",
                    "content_type": "image/jpeg",
                    "size_bytes": 64
                }
            ]
        });
        let m = MinosMaster::parse_image_manifest(data).expect("the manifest decodes");
        assert_eq!(m.version, "\"asset-v1\"", "ETag is the content identity");
        assert_eq!(m.entry_count, 2);
        assert_eq!(m.units_without_image, 7);
        assert_eq!(m.entries.len(), 2);
        let sized = m.entries.iter().find(|e| e.unit_id == 6006).expect("6006");
        assert_eq!(sized.asset_kind, "unit_image");
        assert_eq!(sized.width_px, Some(512));
        assert_eq!(sized.height_px, Some(256));
        assert_eq!(sized.loa_m, Some(120.5));
        assert_eq!(sized.beam_m, Some(16.2));
        // Absent is preserved as absent — never read as zero, which
        // would make a 0×0 image look measured rather than unknown.
        let bare = m.entries.iter().find(|e| e.unit_id == 6020).expect("6020");
        assert_eq!(bare.width_px, None);
        assert_eq!(bare.height_px, None);
        assert_eq!(bare.loa_m, None);
        assert_eq!(bare.beam_m, None);
        // A hull with no image is absent from entries, not a null row.
        assert!(m.entries.iter().all(|e| e.unit_id != 0));

        // Identity and file facts are required: a dropped entry would
        // silently remove a hull's picture from the manifest.
        assert!(
            MinosMaster::parse_image_manifest(serde_json::json!({
                "etag": "v1",
                "entry_count": 1,
                "units_without_image_count": 0,
                "entries": [{
                    "asset_kind": "unit_image",
                    "name": "No Id",
                    "file_name": "images/x.png",
                    "content_type": "image/png",
                    "size_bytes": 1
                }]
            }))
            .is_err(),
            "an entry without its hull id cannot be placed"
        );
        assert!(
            MinosMaster::parse_image_manifest(serde_json::json!({
                "etag": "v1",
                "entry_count": 1,
                "units_without_image_count": 0,
                "entries": [{
                    "asset_kind": "unit_image",
                    "id_unit": 1,
                    "file_name": "images/x.png",
                    "content_type": "image/png"
                }]
            }))
            .is_err(),
            "an entry without its size is not a manifest row"
        );
        assert!(
            MinosMaster::parse_image_manifest(serde_json::json!({
                "entry_count": 0,
                "units_without_image_count": 0,
                "entries": []
            }))
            .is_err(),
            "an answer without the ETag has no content identity"
        );
    }

    /// The spec parser is the boundary where an unpublished
    /// measurement must stay unpublished.
    #[test]
    fn hull_spec_keeps_measurements_and_preserves_none() {
        let full = serde_json::json!({
            "unit_class": { "id": 5, "name": "Sigma" },
            "current_specification": {
                "version": 2,
                "speed_max_surface_kn": 30.0,
                "speed_cruise_kn": 18.0,
                "range_nm": 3200.0,
                "loa_m": 120.5,
                "beam_m": 16.2,
                "draft_m": 4.1,
                "displacement_standard_t": 3900.0,
                "displacement_full_t": 5200.0,
                "turn_rate_max_deg_s": 2.5
            }
        });
        let s = MinosMaster::parse_hull_spec(full, 13).expect("full spec");
        assert_eq!(s.loa_m, Some(120.5));
        assert_eq!(s.beam_m, Some(16.2));
        assert_eq!(s.draft_m, Some(4.1));
        assert_eq!(s.displacement_standard_t, Some(3900.0));
        assert_eq!(s.displacement_full_t, Some(5200.0));
        assert_eq!(s.turn_rate_max_deg_s, Some(2.5));
        // The sim figures are untouched by the map's.
        assert_eq!(s.speed_kn, Some(30.0));

        // A published spec that omits every physical measurement.
        let bare = serde_json::json!({
            "unit_class": { "id": 5, "name": "Sigma" },
            "current_specification": { "version": 1, "speed_max_surface_kn": 12.0 }
        });
        let s = MinosMaster::parse_hull_spec(bare, 13).expect("bare spec");
        assert_eq!(s.loa_m, None, "an absent loa_m is unknown, not zero");
        assert_eq!(s.beam_m, None);
        assert_eq!(s.draft_m, None);
        assert_eq!(s.displacement_standard_t, None);
        assert_eq!(s.turn_rate_max_deg_s, None);
        assert_eq!(s.speed_kn, Some(12.0), "published speed still parses");

        // No published spec at all is the NoSpec refusal, as before.
        let none = serde_json::json!({ "unit_class": { "id": 5, "name": "Sigma" } });
        assert!(MinosMaster::parse_hull_spec(none, 13).is_err());

        // A published spec must name its version and its class: a
        // zero-filled stand-in would draw a ship nobody published.
        assert!(
            MinosMaster::parse_hull_spec(
                serde_json::json!({
                    "unit_class": { "id": 5 },
                    "current_specification": { "speed_max_surface_kn": 12.0 }
                }),
                13
            )
            .is_err(),
            "a spec without a version is not a published spec"
        );
        assert!(
            MinosMaster::parse_hull_spec(
                serde_json::json!({
                    "current_specification": { "version": 1, "speed_max_surface_kn": 12.0 }
                }),
                13
            )
            .is_err(),
            "a published spec without its class cannot be matched"
        );
    }

    #[test]
    fn mock_poll_fetches_mock_backend() {
        let body = r#"[{"ship_id":"a","lat":53.5,"lon":9.9,"ts":"2026-09-12T00:00:00Z"}]"#;
        let server = tiny_http::Server::http("127.0.0.1:18080").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(1) {
                assert_eq!(rq.url(), "/v0/positions");
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let mut src = MockPoll::new("http://127.0.0.1:18080").expect("client builds");
        let fixes = src.poll().expect("poll succeeds");
        assert_eq!(fixes.len(), 1);
        assert_eq!(fixes[0].ship_id, "a");
        assert_eq!(fixes[0].position.latitude, 53.5);
    }

    #[test]
    fn invite_round_trip_against_stub() {
        // Stub speaks the mock identity contract: client codes honored,
        // list mirrors the store, redeem flips the flag, unknowns 404.
        let server = tiny_http::Server::http("127.0.0.1:18081").expect("bind test port");
        std::thread::spawn(move || {
            let mut store: Vec<Invite> = Vec::new();
            for mut rq in server.incoming_requests().take(4) {
                let post = matches!(rq.method(), tiny_http::Method::Post);
                let url = rq.url().to_string();
                if !post && url == "/v0/invites" {
                    let body = serde_json::to_string(&store).expect("serializes");
                    let _ = rq.respond(tiny_http::Response::from_string(body));
                } else if post && url == "/v0/invites" {
                    let mut text = String::new();
                    rq.as_reader()
                        .read_to_string(&mut text)
                        .expect("body reads");
                    let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                    let rec = Invite {
                        code: v["code"].as_str().unwrap_or("TFG-0000").to_string(),
                        user: v["user"].as_str().unwrap_or("").to_string(),
                        seat: v["seat"].as_str().unwrap_or("").to_string(),
                        redeemed: false,
                    };
                    store.push(rec.clone());
                    let _ = rq.respond(tiny_http::Response::from_string(
                        serde_json::to_string(&rec).expect("serializes"),
                    ));
                } else if post && url == "/v0/invites/redeem" {
                    let mut text = String::new();
                    rq.as_reader()
                        .read_to_string(&mut text)
                        .expect("body reads");
                    let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                    let code = v["code"].as_str().unwrap_or("");
                    match store.iter_mut().find(|r| r.code == code) {
                        Some(rec) => {
                            rec.redeemed = true;
                            let _ = rq.respond(tiny_http::Response::from_string(
                                serde_json::to_string(rec).expect("serializes"),
                            ));
                        }
                        None => {
                            let _ = rq.respond(tiny_http::Response::empty(404));
                        }
                    }
                } else {
                    let _ = rq.respond(tiny_http::Response::empty(404));
                }
            }
        });
        let client = InviteClient::new("http://127.0.0.1:18081").expect("client builds");
        let rec = client
            .issue("ani", "helm kri-a", "TFG-0007")
            .expect("issue succeeds");
        assert_eq!(rec.code, "TFG-0007");
        assert!(!rec.redeemed);
        let all = client.list().expect("list succeeds");
        assert_eq!(all.len(), 1);
        let done = client.redeem("TFG-0007").expect("redeem succeeds");
        assert!(done.redeemed);
        assert!(
            client.redeem("TFG-9999").is_err(),
            "unknown code fails loud"
        );
    }

    #[test]
    fn minos_login_refresh_and_gate_against_stub() {
        // Stub speaks the Minos auth contract: login demands identifier +
        // return_refresh_token, refresh rotates, me gates on the token.
        let server = tiny_http::Server::http("127.0.0.1:18082").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(4) {
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let url = rq.url().to_string();
                let resp = if url == "/api/v1/auth/login" {
                    assert_eq!(v["identifier"].as_str(), Some("operator1"));
                    assert_eq!(v["return_refresh_token"].as_bool(), Some(true));
                    tiny_http::Response::from_string(
                        r#"{"status_code":200,"message":"Successfull","data":{"access_token":"AT1","token_type":"Bearer","expires_in":3600,"refresh_token":"RT1"}}"#,
                    )
                } else if url == "/api/v1/auth/refresh" {
                    assert_eq!(v["refresh_token"].as_str(), Some("RT1"));
                    tiny_http::Response::from_string(
                        r#"{"status_code":200,"message":"Successfull","data":{"access_token":"AT2","token_type":"Bearer","expires_in":3600,"refresh_token":"RT2"}}"#,
                    )
                } else if url == "/api/v1/users/me" {
                    tiny_http::Response::from_string(
                        r#"{"status_code":200,"message":"Successfull","data":{"id":7,"username":"operator1","name":"Rina Hartono","email":"rina@example.id","photo_url":"https://minos.example/sig.png","roles":[{"id":2,"name":"Operator"}]}}"#,
                    )
                } else {
                    tiny_http::Response::from_string("").with_status_code(404)
                };
                let _ = rq.respond(resp);
            }
        });
        let auth = MinosAuth::new("http://127.0.0.1:18082/api/v1").expect("client builds");
        let pair = auth.login("operator1", "s3cret!").expect("login succeeds");
        assert_eq!(pair.access_token, "AT1");
        assert_eq!(pair.expires_in, 3600);
        assert_eq!(pair.refresh_token.as_deref(), Some("RT1"));
        let pair2 = auth.refresh("RT1").expect("refresh rotates");
        assert_eq!(pair2.access_token, "AT2");
        assert_eq!(pair2.refresh_token.as_deref(), Some("RT2"));
        let identity = auth.me("AT2").expect("gate open");
        assert_eq!(
            identity.id, 7,
            "probe carries the caller id for readiness matching"
        );
        assert_eq!(
            identity.app_roles.len(),
            1,
            "probe carries application roles"
        );
        assert!(
            identity.has_app_role(2),
            "capability asks by id, because a role may be renamed"
        );
        assert!(
            !identity.has_app_role(1),
            "a role the account does not hold must not answer true"
        );
        assert_eq!(
            identity.app_role_label(),
            "Operator",
            "the Operator island has to render a word, not a number"
        );
        assert_eq!(identity.label(), "Rina Hartono", "the display name wins");
        assert_eq!(
            identity.photo_url.as_deref(),
            Some("https://minos.example/sig.png"),
            "the presigned photo is carried through untouched"
        );
    }

    /// The `/users/me` fields the Operator island depends on, and the
    /// fallbacks that keep it from rendering an empty island.
    ///
    /// These are the cases the contract actually allows: `photo_url` is
    /// nullable, `name` can be blank on an account created with only a
    /// username, and nullable text arrives as an empty string in some
    /// deployments rather than as a null.
    #[test]
    fn an_account_with_no_photo_or_display_name_still_labels_itself() {
        use crate::backend::auth::parse_user;

        let bare = parse_user(&serde_json::json!({ "id": 1, "username": "operator1" }))
            .expect("an id is the only required field");
        assert_eq!(bare.photo_url, None, "no photo is not an error");
        assert_eq!(bare.email, None);
        assert_eq!(bare.label(), "operator1", "falls back to the username");
        assert_eq!(
            bare.app_role_label(),
            "",
            "an account with no role says nothing rather than guessing"
        );

        let blanked = parse_user(&serde_json::json!({
            "id": 1,
            "username": "operator1",
            "name": "",
            "email": "   ",
            "photo_url": serde_json::Value::Null,
            "roles": [{ "id": 1 }],
        }))
        .expect("an id is the only required field");
        assert_eq!(blanked.label(), "operator1", "a blank name is not a name");
        assert_eq!(blanked.email, None, "whitespace is not an address");
        assert_eq!(
            blanked.photo_url, None,
            "an explicit null is absence, not a broken URL"
        );
        assert_eq!(
            blanked.app_role_label(),
            "",
            "a role row with no name must not print a blank tag"
        );

        // A role with no id cannot answer a capability question, so it is
        // dropped rather than defaulted to something.
        let partial = parse_user(&serde_json::json!({
            "id": 1,
            "roles": [{ "name": "Operator" }, { "id": 2, "name": "Administrator" }],
        }))
        .expect("an id is the only required field");
        assert_eq!(partial.app_roles.len(), 1);
        assert!(partial.has_app_role(2));
    }

    /// An answer with no id is a decode error, never a user with id zero.
    /// Zero would join against real rows.
    #[test]
    fn a_me_answer_without_an_id_is_refused() {
        use crate::backend::auth::parse_user;
        assert!(parse_user(&serde_json::json!({ "username": "operator1" })).is_err());
    }

    #[test]
    fn refusal_detail_surfaces_gate_reasons() {
        // M1: data.errors rides the error — status and top message stay,
        // the gate's own words join them instead of a bare 409.
        let server = tiny_http::Server::http("127.0.0.1:18093").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(1) {
                assert!(rq.url().contains("/transitions"));
                let _ = rq.respond(
                    tiny_http::Response::from_string(
                        r#"{"status_code":409,"message":"Conflict occurred","data":{"errors":{"_request":"2 hull(s) still need a starting position; Commando Rina Wijaya is not ready"}}}"#,
                    )
                    .with_status_code(409),
                );
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18093/api/v1").expect("client builds");
        let err = master.transition_game("AT", 3, "execution").unwrap_err();
        let text = err.to_string();
        assert!(text.contains("409"), "status kept: {text}");
        assert!(
            text.contains("starting position"),
            "gate detail surfaces: {text}"
        );
        assert!(text.contains("not ready"), "every reason joins: {text}");
        assert!(
            err.detail().is_some_and(|d| d.contains("Rina Wijaya")),
            "structured access preserved"
        );
    }

    #[test]
    fn messages_send_list_read_against_stub() {
        // #99: send answers the stored message, the inbox pages it,
        // receipts come back on the row, roles list for sending-as.
        let server = tiny_http::Server::http("127.0.0.1:18095").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(4) {
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let (status, body) = if method == "POST" && url.ends_with("/games/3/messages") {
                    assert_eq!(v["kind"].as_str(), Some("telegram"));
                    assert_eq!(v["classification"].as_str(), Some("TERBUKA"));
                    assert!(v.get("to").is_none(), "no audience sent means broadcast");
                    (
                        201,
                        r#"{"status_code":201,"message":"Created","data":{"id":11,"id_game":3,"kind":"telegram","classification":{"code":"TERBUKA","label":"Terbuka"},"sender":{"assumed_role":{"id":2,"name":"Panglima"}},"recipients":[],"broadcast":true,"content":"Mulai latihan","callsign":"","created_at":"2026-11-01T02:00:00Z","assumed_at":"2026-11-01T02:00:00Z"}}"#,
                    )
                } else if method == "GET" && url.contains("/games/3/messages") {
                    (
                        200,
                        r#"{"status_code":200,"message":"Successfull","data":[{"id":11,"id_game":3,"kind":"telegram","classification":{"code":"TERBUKA","label":"Terbuka"},"sender":{"assumed_role":{"id":2,"name":"Panglima"}},"recipients":[],"broadcast":true,"content":"Mulai latihan","callsign":"","created_at":"2026-11-01T02:00:00Z","assumed_at":"2026-11-01T02:00:00Z"},{"id":12,"id_game":3,"kind":"administrative","classification":{"code":"RAHASIA","label":"Rahasia"},"sender":{"author":{"id":6,"username":"budi","name":"Budi Santoso"}},"recipients":[{"id_user":7,"kind":"to","read_at":null}],"broadcast":false,"content":"Rapat jam 3","callsign":"KRI-381","created_at":"2026-11-01T02:01:00Z","assumed_at":"2026-11-01T02:01:00Z"}]}"#,
                    )
                } else if method == "POST" && url.ends_with("/messages/12/read") {
                    (
                        200,
                        r#"{"status_code":200,"message":"Successfull","data":{"id":12,"id_game":3,"kind":"administrative","classification":{"code":"RAHASIA","label":"Rahasia"},"sender":{"author":{"id":6,"username":"budi","name":"Budi Santoso"}},"recipients":[{"id_user":7,"kind":"to","read_at":"2026-11-01T02:05:00Z"}],"broadcast":false,"content":"Rapat jam 3","callsign":"KRI-381","created_at":"2026-11-01T02:01:00Z","assumed_at":"2026-11-01T02:01:00Z"}}"#,
                    )
                } else if method == "GET" && url.ends_with("/scenario-roles") {
                    (
                        200,
                        r#"{"status_code":200,"message":"Successfull","data":[{"id":2,"id_game":3,"name":"Panglima","created_at":"2026-11-01T01:00:00Z"}]}"#,
                    )
                } else {
                    (
                        404,
                        r#"{"status_code":404,"message":"Not Found","data":null}"#,
                    )
                };
                let resp = if status == 404 {
                    tiny_http::Response::from_string(body).with_status_code(404)
                } else {
                    tiny_http::Response::from_string(body).with_status_code(status)
                };
                let _ = rq.respond(resp);
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18095/api/v1").expect("client builds");
        let draft = MsgDraft {
            kind: "telegram".into(),
            classification: "TERBUKA".into(),
            content: "Mulai latihan".into(),
            degree: 1,
            ..Default::default()
        };
        let sent = master.send_message("AT", 3, &draft).expect("send");
        assert_eq!(sent.sender, "Panglima");
        assert!(sent.broadcast);
        let inbox = master.inbox_list("AT", 3, None, false).expect("inbox");
        assert_eq!(inbox.len(), 2);
        assert_eq!(inbox[1].sender, "Budi Santoso");
        assert!(inbox[1].recipients.iter().all(|r| r.read_at.is_none()));
        let read = master.mark_read("AT", 3, 12).expect("receipt");
        assert!(read.recipients.iter().all(|r| r.read_at.is_some()));
        let roles = master.scenario_roles("AT", 3).expect("roles");
        assert_eq!(
            roles,
            vec![ScenarioRole {
                id: 2,
                name: "Panglima".into()
            }]
        );
    }

    #[test]
    fn token_pair_parses_strictly() {
        // M2: token_type and lifetime are enforced, not defaulted; the
        // courtesy flag parses; a missing token is a decode error.
        let server = tiny_http::Server::http("127.0.0.1:18094").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(4) {
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let body = match v["identifier"].as_str() {
                    Some("full") => {
                        r#"{"status_code":200,"message":"Successfull","data":{"access_token":"AT","token_type":"Bearer","expires_in":3600,"refresh_token":"RT","must_change_password":true}}"#
                    }
                    Some("notoken") => {
                        r#"{"status_code":200,"message":"Successfull","data":{"token_type":"Bearer","expires_in":3600}}"#
                    }
                    Some("badscheme") => {
                        r#"{"status_code":200,"message":"Successfull","data":{"access_token":"AT","token_type":"MAC","expires_in":3600}}"#
                    }
                    _ => {
                        r#"{"status_code":200,"message":"Successfull","data":{"access_token":"AT","token_type":"Bearer"}}"#
                    }
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let auth = MinosAuth::new("http://127.0.0.1:18094/api/v1").expect("client builds");
        let pair = auth.login("full", "s3cret!").expect("full pair parses");
        assert_eq!(pair.token_type, "Bearer");
        assert!(
            pair.must_change_password,
            "courtesy flag routes to change-password"
        );
        assert!(
            auth.login("notoken", "x").is_err(),
            "missing token is a decode error"
        );
        assert!(
            auth.login("badscheme", "x").is_err(),
            "non-Bearer scheme refused"
        );
        assert!(
            auth.login("notime", "x").is_err(),
            "missing lifetime refused, never zero"
        );
    }

    #[test]
    fn minos_logout_revokes_204() {
        // H9: logout presents the refresh token as JSON and answers 204
        // with no body — whatever happened, so it cannot probe tokens.
        let server = tiny_http::Server::http("127.0.0.1:18092").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(1) {
                assert_eq!(rq.url(), "/api/v1/auth/logout");
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                assert_eq!(v["refresh_token"].as_str(), Some("RT1"));
                let _ = rq.respond(tiny_http::Response::empty(204));
            }
        });
        let auth = MinosAuth::new("http://127.0.0.1:18092/api/v1").expect("client builds");
        auth.logout(Some("RT1")).expect("logout succeeds");
    }

    #[test]
    fn minos_login_refusal_and_gate_closed() {
        // 401 envelope on bad credentials; 403 from me() means the gate
        // stands (not Active / must_change_password).
        let server = tiny_http::Server::http("127.0.0.1:18083").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let url = rq.url().to_string();
                let resp = if url == "/api/v1/auth/login" {
                    tiny_http::Response::from_string(
                        r#"{"status_code":401,"message":"Unauthorized","data":null}"#,
                    )
                    .with_status_code(401)
                } else {
                    tiny_http::Response::from_string(
                        r#"{"status_code":403,"message":"Forbidden","data":null}"#,
                    )
                    .with_status_code(403)
                };
                let _ = rq.respond(resp);
            }
        });
        let auth = MinosAuth::new("http://127.0.0.1:18083/api/v1").expect("client builds");
        let err = auth.login("nobody", "wrong").unwrap_err();
        assert!(matches!(err, BackendError::Unauthorized { .. }), "{err}");
        let err = auth.me("STALE").unwrap_err();
        assert!(matches!(err, BackendError::Forbidden { .. }), "{err}");
    }

    #[test]
    fn minos_change_password_204() {
        let server = tiny_http::Server::http("127.0.0.1:18084").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(1) {
                assert_eq!(rq.url(), "/api/v1/users/me/password");
                let mut text = String::new();
                rq.as_reader()
                    .read_to_string(&mut text)
                    .expect("body reads");
                let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                assert!(v["current_password"].is_string());
                assert!(v["new_password"].is_string());
                let _ = rq.respond(tiny_http::Response::empty(204));
            }
        });
        let auth = MinosAuth::new("http://127.0.0.1:18084/api/v1").expect("client builds");
        auth.change_password("AT", "old-pw", "new-pw-12-chars")
            .expect("change succeeds");
    }

    #[test]
    fn hull_spec_parses_detail_and_refuses_unpublished() {
        let server = tiny_http::Server::http("127.0.0.1:18086").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let url = rq.url().to_string();
                let body = if url == "/api/v1/units/13" {
                    r#"{"status_code":200,"message":"Successfull","data":{"id":13,"name":"KRI Ahmad Yani","unit_class":{"id":5,"name":"Sigma"},"current_specification":{"version":3,"is_current":true,"speed_max_surface_kn":28.5,"speed_cruise_kn":18.0,"range_nm":4000.0}}}"#
                } else {
                    r#"{"status_code":200,"message":"Successfull","data":{"id":14,"name":"Bare Hull"}}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18086/api/v1").expect("client builds");
        let spec = master.hull_spec("AT", 13).expect("spec parses");
        assert_eq!(spec.version, 3);
        assert_eq!(spec.class_id, 5);
        assert_eq!(spec.class_name, "Sigma");
        assert_eq!(spec.speed_kn, Some(28.5));
        let err = master.hull_spec("AT", 14).unwrap_err();
        assert!(matches!(err, BackendError::NoSpec { unit_id: 14 }), "{err}");
    }

    #[test]
    fn branch_categories_return_ids_and_empty_is_real() {
        let server = tiny_http::Server::http("127.0.0.1:18087").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let url = rq.url().to_string();
                let body = if url.contains("id_service_branch=1") {
                    r#"{"status_code":200,"message":"Successfull","data":[{"id":2,"name":"Frigate","type_count":2},{"id":0,"name":"Ghost"}]}"#
                } else {
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18087/api/v1").expect("client builds");
        assert_eq!(
            master.category_ids_for_branch("AT", 1).expect("ids"),
            vec![2]
        );
        assert!(
            master
                .category_ids_for_branch("AT", 3)
                .expect("empty")
                .is_empty()
        );
    }

    #[test]
    fn session_users_list_search_add_and_command() {
        let server = tiny_http::Server::http("127.0.0.1:18088").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(8) {
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                if method == "POST" {
                    use std::io::Read as _;
                    let _ = rq.as_reader().read_to_string(&mut text);
                }
                let body = if method == "GET"
                    && url.contains("/users")
                    && url.contains("page_number=1")
                    && url.contains("search=bud")
                    && url.contains("id_user_status=9")
                    && url.contains("id_app_role=7")
                {
                    r#"{"status_code":200,"message":"Successfull","data":[{"id":6,"username":"budi","name":"Budi Santoso","pangkat":"Serda","satuan":"KRI Sigma","jabatan":"Nakhoda","status":{"id":9,"name":"Active","id_name":"Aktif"}}]}"#
                } else if method == "GET" && url.ends_with("/games/3") {
                    r#"{"status_code":200,"message":"Successfull","data":{"id":3,"name":"Operasi Batu Malang","mode":"maneuver","state":"preparation","time_factor":2.0}}"#
                } else if method == "GET" {
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                } else if url.contains("/transitions") {
                    r#"{"status_code":200,"message":"Successfull","data":{"id":3,"name":"Operasi Batu Malang","mode":"maneuver","state":"preparation"}}"#
                } else if method == "POST" && url.ends_with("/games") {
                    r#"{"status_code":201,"message":"Created","data":{"id":3,"name":"Operasi Batu Malang","mode":"maneuver","state":"planning"}}"#
                } else if method == "DELETE" {
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                } else if method == "POST" && url.contains("/units") {
                    r#"{"status_code":200,"message":"Successfull","data":[{"id_unit":13,"unit_name":"KRI Ahmad Yani","hull_number":"KRI-AH-YN","id_commander":6,"commander_name":"Budi Santoso"}]}"#
                } else if method == "POST" {
                    // The roster write requires `call_sign`: a seat
                    // without one is a 400 from the server.
                    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    assert_eq!(v["id_user"].as_i64(), Some(6));
                    assert_eq!(v["id_game_role"].as_i64(), Some(1));
                    assert_eq!(v["call_sign"].as_str(), Some("BUDI"));
                    r#"{"status_code":201,"message":"Created","data":[{"id_user":6,"user_name":"Budi Santoso","id_game_role":1,"role_name":"Commando","is_judge_side":false,"is_ready":false},{"id_user":7,"user_name":"Rina Wijaya","id_game_role":4,"role_name":"Referee","is_judge_side":true,"is_ready":false}]}"#
                } else {
                    r#"{"status_code":200,"message":"Successfull","data":[{"id_unit":13,"unit_name":"KRI Ahmad Yani","hull_number":"KRI-AH-YN","id_commander":6,"commander_name":"Budi Santoso"}]}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18088/api/v1").expect("client builds");
        // The filters reach the wire: the row only parses when every
        // query param above matched.
        let users = master
            .users_list("AT", "bud", Some(9), Some(7))
            .expect("directory");
        assert_eq!(
            users,
            vec![BackendUser {
                id: 6,
                username: "budi".into(),
                name: "Budi Santoso".into(),
                nrp: String::new(),
                pangkat: "Serda".into(),
                satuan: "KRI Sigma".into(),
                jabatan: "Nakhoda".into(),
                status_id: Some(9),
                status_name: "Active".into(),
            }]
        );
        let seated = master.add_participant("AT", 3, 6, 1, "BUDI").expect("seat");
        assert_eq!(seated.len(), 2, "seat answers with the whole roster");
        assert!(!seated[0].ready, "fresh seat is never ready");
        // The judge flag has to parse: the UI's commander exclusions
        // hang off it, and a silent false would let a Referee in.
        assert!(!seated[0].judge, "exercise side reads as non-judge");
        assert!(seated[1].judge, "judge-side row parses as judge");
        assert_eq!(seated[1].role_name, "Referee");
        let units = master.set_unit_commander("AT", 3, 13, 6).expect("command");
        assert_eq!(units[0].commander_id, Some(6), "command answers with units");
        assert_eq!(units[0].hull_number, "KRI-AH-YN");
        // Game lifecycle for the setup flow: create, assign, remove,
        // advance — every write answers with the collection it changed.
        let game = master
            .create_game(
                "AT",
                &crate::backend::master::NewGame {
                    name: "Operasi Batu Malang".into(),
                    mode: "maneuver".into(),
                    ..Default::default()
                },
            )
            .expect("create");
        assert_eq!(game.id, 3);
        assert_eq!(game.state, "planning", "games are born in planning");
        let pieces = master
            .assign_unit("AT", 3, 13, Some(6), false)
            .expect("assign");
        assert_eq!(pieces[0].commander_id, Some(6), "assign answers with units");
        let pieces = master.remove_unit("AT", 3, 13).expect("remove");
        assert!(pieces.is_empty(), "remove answers with the emptied units");
        let moved = master
            .transition_game("AT", 3, "preparation")
            .expect("advance");
        assert_eq!(moved.state, "preparation");
        // H1: the held game's stage derives from the detail read, so a
        // transition another client made is visible on select/refresh.
        let detail = master.game_detail("AT", 3).expect("detail");
        assert_eq!(detail.state, "preparation");
        assert_eq!(detail.mode, "maneuver");
        assert_eq!(detail.name, "Operasi Batu Malang");
        // H2: the anchor rides the detail, so mid-exercise selects learn
        // the clock without moving it.
        assert_eq!(detail.time_factor, 2.0);
        assert!(
            detail.window.actual_start.is_none(),
            "preparation has no anchor yet"
        );
    }

    #[test]
    fn game_roles_read_both_shapes() {
        // The roster writes validate against the GAME's role ids, not the
        // helpers vocabulary — seating with a helper id answers 409 when
        // they differ. The list arrives bare or wrapped; both read.
        let server = tiny_http::Server::http("127.0.0.1:18096").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let url = rq.url().to_string();
                let body = if url.ends_with("/games/3/roles") {
                    r#"{"status_code":200,"message":"Successfull","data":[{"id":11,"name":"Commando","id_name":"Kommando"},{"id":14,"name":"Referee","id_name":"Wasit","is_judge_side":true}]}"#
                } else {
                    r#"{"status_code":200,"message":"Successfull","data":{"game_roles":[{"id":11,"name":"Commando","id_name":"Kommando"}]}}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18096/api/v1").expect("client builds");
        let roles = master.game_roles("AT", 3).expect("bare array reads");
        assert_eq!(roles.len(), 2);
        assert_eq!(roles[0].name, "Commando");
        assert_eq!(roles[1].judge, Some(true));
        let roles = master.game_roles("AT", 9).expect("wrapped object reads");
        assert_eq!(roles.len(), 1, "wrapper holds the rows, not the envelope");
        assert_eq!(roles[0].id, 11);
    }

    #[test]
    fn step_controls_answer_runs_and_readiness_counts() {
        // Play/skip/end/rewind answer the run (no second call needed to
        // draw the panel); the readiness read answers may-start plus who
        // holds it back. Bodies are empty — everything rides the path.
        let server = tiny_http::Server::http("127.0.0.1:18097").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let url = rq.url().to_string();
                let body = if url.ends_with("/readiness") {
                    r#"{"status_code":200,"message":"Successfull","data":{"may_start":false,"reason":"2 of 3 participant(s) related to this step have not declared themselves ready.","related":2,"required":3,"ready":1,"outstanding":2,"excluded":1,"personnel":[{"id_user":6,"call_sign":"BUDI","is_ready":true,"asked":true},{"id_user":7,"call_sign":"MARKUS","is_ready":false,"asked":true}]}}"#
                } else {
                    r#"{"status_code":201,"message":"Created","data":{"id":4,"id_scenario":11,"id_step":31,"epoch":0,"state":"playing","assumed_start":"2026-11-01T07:00:00Z","assumed_end":null,"outstanding_at_start":0,"overrode_readiness":false}}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18097/api/v1").expect("client builds");
        let run = master
            .play_step("AT", 3, 11, 31)
            .expect("play answers the run");
        assert_eq!(run.state, "playing");
        assert_eq!(run.step_id, 31);
        assert!(run.assumed_end.is_none(), "a playing run has no end yet");
        let gate = master
            .step_readiness("AT", 3, 11, 31)
            .expect("readiness reads");
        assert!(!gate.may_start);
        assert_eq!(gate.outstanding, 2);
        assert_eq!(gate.personnel.len(), 2);
        assert!(!gate.personnel[1].ready, "the outstanding name is named");
    }

    #[test]
    fn step_related_reads_resolved_posts_and_people() {
        // The related list answers posts with server-resolved names plus
        // the personnel they oblige; the write replaces the whole list
        // and answers the same shape.
        let server = tiny_http::Server::http("127.0.0.1:18098").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let body = r#"{"status_code":200,"message":"Successfull","data":{"related":[{"kind":"hull","id":13,"name":"KRI Ahmad Yani"},{"kind":"node","id":5,"name":"Unsur A"}],"personnel":[{"id_user":6,"call_sign":"BUDI"},{"id_user":9,"call_sign":""}]}}"#;
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18098/api/v1").expect("client builds");
        let view = master.step_related("AT", 3, 11, 31).expect("related reads");
        assert_eq!(view.posts.len(), 2);
        assert_eq!(view.posts[0].name, "KRI Ahmad Yani");
        assert_eq!(view.personnel.len(), 2);
        assert_eq!(view.personnel[0].call_sign, "BUDI");
        let view = master
            .set_step_related("AT", 3, 11, 31, &[("hull".to_string(), 13)])
            .expect("related writes");
        assert_eq!(
            view.posts.len(),
            2,
            "the answer is the resolved list, not the echo"
        );
    }

    #[test]
    fn execution_gate_writes_against_stub() {
        // C2: placements, readiness, and join speak the game contract —
        // PUT placement answers the setup view, readiness/join answer
        // the game plus the caller's own row.
        let server = tiny_http::Server::http("127.0.0.1:18089").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(4) {
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let body = if method == "PUT" && url.ends_with("/units/13/placement") {
                    assert_eq!(v["latitude"].as_f64(), Some(-6.0888));
                    assert_eq!(v["longitude"].as_f64(), Some(106.9111));
                    r#"{"status_code":200,"message":"Successfull","data":{"placements":[{"id_unit":13,"latitude":-6.0888,"longitude":106.9111}],"placed":1,"unplaced":2,"ready":false}}"#
                } else if method == "GET" && url.ends_with("/placements") {
                    r#"{"status_code":200,"message":"Successfull","data":{"placements":[{"id_unit":13,"latitude":-6.0888,"longitude":106.9111}],"placed":1,"unplaced":0,"ready":true}}"#
                } else if method == "PUT" && url.ends_with("/readiness") {
                    r#"{"status_code":200,"message":"Successfull","data":{"game":{"id":3,"name":"Operasi Batu Malang","mode":"maneuver","state":"preparation"},"participant":{"id_user":6,"user_name":"Budi Santoso","id_game_role":1,"role_name":"Commando","is_judge_side":false,"is_ready":true},"commanded_units":[]}}"#
                } else if method == "POST" && url.ends_with("/games/join") {
                    assert_eq!(v["room_key"].as_str(), Some("RUNG-7X2"));
                    r#"{"status_code":200,"message":"Successfull","data":{"game":{"id":3,"name":"Operasi Batu Malang","mode":"maneuver","state":"preparation"},"participant":{"id_user":6,"user_name":"Budi Santoso","id_game_role":1,"role_name":"Commando","is_judge_side":false,"is_ready":false},"commanded_units":[]}}"#
                } else {
                    r#"{"status_code":404,"message":"Not Found","data":null}"#
                };
                let resp = if body.contains("\"status_code\":404") {
                    tiny_http::Response::from_string(body).with_status_code(404)
                } else {
                    tiny_http::Response::from_string(body)
                };
                let _ = rq.respond(resp);
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18089/api/v1").expect("client builds");
        let view = master
            .set_placement("AT", 3, 13, -6.0888, 106.9111)
            .expect("place");
        assert_eq!(view.placed, 1);
        assert_eq!(view.unplaced, 2);
        assert!(!view.ready, "two hulls still need a position");
        assert_eq!(view.placements[0].unit_id, 13);
        let view = master.placements_list("AT", 3).expect("list");
        assert!(
            view.ready,
            "server arithmetic decides readiness, never the client"
        );
        assert_eq!(view.unplaced, 0);
        let j = master.set_readiness("AT", 3, true).expect("declare");
        assert_eq!(j.game_id, 3);
        assert_eq!(j.game_state, "preparation");
        assert_eq!(j.user_id, 6);
        assert!(j.ready, "answer carries the row the database decided");
        assert!(!j.judge);
        let j = master.join_game("AT", "RUNG-7X2").expect("join");
        assert_eq!(j.game_name, "Operasi Batu Malang");
        assert!(!j.ready, "fresh join has not declared yet");
    }

    #[test]
    fn authoritative_orders_and_plot_against_stub() {
        // C3: orders carry heading + speed only (no position, no time —
        // both are the server's); the answer is the fix the order closed
        // at, and the plot echoes the instant it answered for.
        let server = tiny_http::Server::http("127.0.0.1:18090").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(2) {
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let (status, body) = if method == "POST" && url.ends_with("/units/13/order") {
                    assert_eq!(v["heading_deg"].as_f64(), Some(45.0));
                    assert_eq!(v["speed_kn"].as_f64(), Some(20.0));
                    assert!(v.get("latitude").is_none(), "orders carry no position");
                    (
                        201,
                        r#"{"status_code":201,"message":"Created","data":{"id_unit":13,"assumed_time":"2026-11-01T01:00:00Z","latitude":-6.0888,"longitude":106.9111,"heading_deg":45.0,"speed_kn":12.0,"requested_speed_kn":20.0,"clamped":true,"created_at":"2026-11-01T01:00:00Z","created_by":6}}"#,
                    )
                } else if method == "GET" && url.ends_with("/positions") {
                    (
                        200,
                        r#"{"status_code":200,"message":"Successfull","data":{"assumed_time":"2026-11-01T01:05:00Z","positions":[{"id_unit":13,"latitude":-6.08,"longitude":106.92,"heading_deg":45.0,"speed_kn":12.0,"clamped":false,"assumed_time":"2026-11-01T01:00:00Z"}]}}"#,
                    )
                } else {
                    (
                        404,
                        r#"{"status_code":404,"message":"Not Found","data":null}"#,
                    )
                };
                let resp = if status == 200 || status == 201 {
                    tiny_http::Response::from_string(body).with_status_code(status)
                } else {
                    tiny_http::Response::from_string(body).with_status_code(404)
                };
                let _ = rq.respond(resp);
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18090/api/v1").expect("client builds");
        let outcome = master
            .order_unit("AT", 3, 13, 45.0, 20.0, None)
            .expect("order");
        let OrderOutcome::Applied(fix) = outcome else {
            panic!("a 201 order is applied, not held");
        };
        assert_eq!(fix.unit_id, 13);
        assert!(fix.clamped, "20 kn exceeded the hull's published max");
        assert_eq!(
            fix.requested_speed,
            Some(20.0),
            "ask preserved beside the clamp"
        );
        assert_eq!(fix.speed, 12.0, "applied speed is the clamped one");
        assert_eq!(fix.assumed_time, "2026-11-01T01:00:00Z");
        let plot = master.positions("AT", 3, None, None).expect("plot");
        assert_eq!(
            plot.assumed_time, "2026-11-01T01:05:00Z",
            "instant echoed back"
        );
        assert_eq!(plot.positions.len(), 1);
        assert_eq!(plot.positions[0].heading, 45.0);
    }

    /// A SCENARIO EXERCISE HOLDS AN ORDER until a step that relates the
    /// hull is played, and the server answers 202 with the held order:
    /// a heading and a speed, and NO position and NO instant, because
    /// neither is known until the order is released. Reading that as a
    /// fix would put a hull on the plot that has not moved, and
    /// refusing it would report an ordinary order as a failure — so the
    /// client says which of the two it got.
    #[test]
    fn a_held_order_answers_202_and_is_not_a_fix() {
        let server = tiny_http::Server::http("127.0.0.1:18099").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(1) {
                assert_eq!(rq.method().as_str(), "POST");
                assert_eq!(rq.url(), "/api/v1/games/58/units/81/order");
                let _ = rq.respond(tiny_http::Response::from_string(
                    r#"{"status_code":202,"message":"Successfull","data":{"id_unit":81,"staged":true,"heading_deg":90.0,"speed_kn":8.0,"speed_ms":4.1155,"clamped":false,"staged_at":"2026-11-01T01:00:00Z","released_by":"the next played step that releases this hull"}}"#,
                )
                .with_status_code(202));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18099/api/v1").expect("client builds");
        let outcome = master
            .order_unit("AT", 58, 81, 90.0, 8.0, None)
            .expect("order");
        let OrderOutcome::Staged(held) = outcome else {
            panic!("a 202 order is held, not applied");
        };
        assert_eq!(held.unit_id, 81);
        assert_eq!(held.heading_deg, 90.0);
        assert_eq!(held.speed_kn, 8.0);
        assert_eq!(
            held.requested_speed_kn, None,
            "an honoured order carries no ask"
        );
        assert!(!held.clamped);
        assert_eq!(held.staged_at, "2026-11-01T01:00:00Z");
        assert_eq!(
            held.released_by, "the next played step that releases this hull",
            "the server's sentence is carried through, not paraphrased"
        );
    }

    /// A HELD ORDER IS VALIDATED AS STRICTLY AS AN APPLIED ONE, because
    /// a body the client cannot believe is a body it must not draw. A
    /// 202 that names another hull, or that does not say it was staged,
    /// is refused the way a malformed 201 is refused: the client refuses
    /// to lie to itself rather than to fill a gap.
    #[test]
    fn a_malformed_held_order_is_refused() {
        let server = tiny_http::Server::http("127.0.0.1:18100").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(2) {
                let body = if rq.url() == "/api/v1/games/58/units/81/order" {
                    // Another hull than the path named.
                    r#"{"status_code":202,"message":"Successfull","data":{"id_unit":82,"staged":true,"heading_deg":90.0,"speed_kn":8.0,"clamped":false,"staged_at":"2026-11-01T01:00:00Z","released_by":"the next played step that releases this hull"}}"#
                } else {
                    // A body that does not say it was staged.
                    r#"{"status_code":202,"message":"Successfull","data":{"id_unit":81,"heading_deg":90.0,"speed_kn":8.0,"clamped":false,"staged_at":"2026-11-01T01:00:00Z","released_by":"the next played step that releases this hull"}}"#
                };
                let _ = rq.respond(tiny_http::Response::from_string(body).with_status_code(202));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18100/api/v1").expect("client builds");
        let wrong_hull = master.order_unit("AT", 58, 81, 90.0, 8.0, None);
        assert!(
            wrong_hull.is_err(),
            "a held order for another hull is not this hull's order"
        );
        let not_staged = master.order_unit("AT", 59, 81, 90.0, 8.0, None);
        assert!(
            not_staged.is_err(),
            "a body that does not say it was staged is not a held order"
        );
    }

    /// A STATIC EXERCISE'S POSITION IS SET BY HAND: the route is a PUT
    /// carrying a latitude and a longitude and nothing else — no
    /// heading, no speed, no time, because a hull that was set is
    /// stationary and the instant is the exercise's clock. The answer
    /// is a JUMP, which is why it is not read as a fix.
    #[test]
    fn a_static_position_is_set_by_hand() {
        let server = tiny_http::Server::http("127.0.0.1:18101").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(1) {
                assert_eq!(rq.method().as_str(), "PUT");
                assert_eq!(rq.url(), "/api/v1/games/58/units/13/position");
                let mut text = String::new();
                rq.as_reader()
                    .read_to_string(&mut text)
                    .expect("body reads");
                let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                assert_eq!(v["latitude"].as_f64(), Some(-6.0888));
                assert_eq!(v["longitude"].as_f64(), Some(106.9111));
                assert!(
                    v.get("heading_deg").is_none(),
                    "a set position states no course"
                );
                assert!(
                    v.get("assumed_time").is_none(),
                    "the instant is the clock's"
                );
                let _ = rq.respond(tiny_http::Response::from_string(
                    r#"{"status_code":201,"message":"Successfull","data":{"id_unit":13,"assumed_time":"2026-11-01T01:00:00Z","kind":"jump","latitude":-6.0888,"longitude":106.9111,"heading_deg":0,"speed_kn":0,"speed_ms":0,"clamped":false,"created_at":"2026-11-01T01:00:00Z","created_by":6}}"#,
                )
                .with_status_code(201));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18101/api/v1").expect("client builds");
        let set = master
            .set_unit_position("AT", 58, 13, -6.0888, 106.9111)
            .expect("set");
        assert_eq!(set.unit_id, 13);
        assert_eq!(set.latitude, -6.0888);
        assert_eq!(set.longitude, 106.9111);
        assert_eq!(set.assumed_time, "2026-11-01T01:00:00Z");
    }

    /// WHAT THE EXERCISE IS HOLDING IS LISTABLE, and the list says which
    /// question it answered: `own` for the commander (the orders waiting
    /// for the hulls they command) and `game` for the Game Master
    /// (everything it holds). Inferring the reach from the list's
    /// length would be a guess, so the server states it.
    #[test]
    fn the_held_orders_are_listable() {
        let server = tiny_http::Server::http("127.0.0.1:18102").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(1) {
                assert_eq!(rq.method().as_str(), "GET");
                assert_eq!(rq.url(), "/api/v1/games/58/staged-orders");
                let _ = rq.respond(tiny_http::Response::from_string(
                    r#"{"status_code":200,"message":"Successfull","data":{"id_game":58,"scope":"own","items":[{"id_unit":81,"staged":true,"heading_deg":90.0,"speed_kn":8.0,"speed_ms":4.1155,"requested_speed_kn":12.0,"clamped":true,"staged_at":"2026-11-01T01:00:00Z","released_by":"the next played step that releases this hull"}]}}"#,
                ));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18102/api/v1").expect("client builds");
        let list = master.staged_orders("AT", 58).expect("list");
        assert_eq!(list.game_id, 58);
        assert_eq!(list.scope, StagedOrderScope::Own);
        assert_eq!(list.items.len(), 1);
        let held = &list.items[0];
        assert_eq!(held.unit_id, 81);
        assert_eq!(held.heading_deg, 90.0);
        assert_eq!(held.speed_kn, 8.0);
        assert_eq!(
            held.requested_speed_kn,
            Some(12.0),
            "the ask rides beside the clamp"
        );
        assert!(held.clamped);
    }

    /// THE CALL SIGN IS THE NET'S NAME for somebody in this exercise,
    /// and it is its own route: a role change clears the seat's
    /// readiness and a rename must not. The answer is the whole roster,
    /// as every roster write is.
    #[test]
    fn a_participant_can_be_renamed() {
        let server = tiny_http::Server::http("127.0.0.1:18103").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(1) {
                assert_eq!(rq.method().as_str(), "PATCH");
                assert_eq!(rq.url(), "/api/v1/games/3/participants/6/call-sign");
                let mut text = String::new();
                rq.as_reader()
                    .read_to_string(&mut text)
                    .expect("body reads");
                let v: serde_json::Value = serde_json::from_str(&text).expect("json body");
                assert_eq!(v["call_sign"].as_str(), Some("ALPHA-1"));
                let _ = rq.respond(tiny_http::Response::from_string(
                    r#"{"status_code":200,"message":"Successfull","data":{"participants":[{"id_user":6,"user_name":"Budi Santoso","id_game_role":1,"role_name":"Commando","call_sign":"ALPHA-1","is_judge_side":false,"is_ready":true}]}}"#,
                ));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18103/api/v1").expect("client builds");
        let roster = master
            .set_participant_call_sign("AT", 3, 6, "ALPHA-1")
            .expect("rename");
        assert_eq!(roster.len(), 1);
        assert_eq!(roster[0].user_id, 6);
        assert_eq!(roster[0].call_sign, "ALPHA-1");
    }

    #[test]
    fn scenario_clock_writes_against_stub() {
        // H2: pause appends the zero segment and closes orders while the
        // chosen factor is kept; resume reopens at that rate; factor
        // writes the rate (no upper bound) and answers the whole clock.
        // Every write IS the read — there is no clock GET.
        let server = tiny_http::Server::http("127.0.0.1:18091").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(3) {
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let body = if method == "POST" && url.ends_with("/games/3/pause") {
                    assert!(v.is_null(), "pause is bodiless");
                    r#"{"status_code":200,"message":"Successfull","data":{"state":"execution","actual_start":"2026-11-01T00:00:00Z","assumed_start":"2026-11-01T00:00:00Z","assumed_now":"2026-11-01T02:00:00Z","time_factor":2.0,"accepting_actions":false,"running":false,"segments":[{"factor":2.0,"effective_from":"2026-11-01T00:00:00Z","source":"execution"},{"factor":0.0,"effective_from":"2026-11-01T02:00:00Z","source":"pause"}]}}"#
                } else if method == "POST" && url.ends_with("/games/3/resume") {
                    r#"{"status_code":200,"message":"Successfull","data":{"state":"execution","actual_start":"2026-11-01T00:00:00Z","assumed_start":"2026-11-01T00:00:00Z","assumed_now":"2026-11-01T02:30:00Z","time_factor":2.0,"accepting_actions":true,"running":true,"segments":[{"factor":2.0,"effective_from":"2026-11-01T00:00:00Z","source":"execution"},{"factor":0.0,"effective_from":"2026-11-01T02:00:00Z","source":"pause"},{"factor":2.0,"effective_from":"2026-11-01T02:30:00Z","source":"resume"}]}}"#
                } else if method == "PATCH" && url.ends_with("/games/3/time-factor") {
                    assert_eq!(v["time_factor"].as_f64(), Some(6.0));
                    r#"{"status_code":200,"message":"Successfull","data":{"state":"execution","actual_start":"2026-11-01T00:00:00Z","assumed_start":"2026-11-01T00:00:00Z","assumed_now":"2026-11-01T03:00:00Z","time_factor":6.0,"accepting_actions":true,"running":true,"segments":[{"factor":6.0,"effective_from":"2026-11-01T03:00:00Z","source":"gm"}]}}"#
                } else {
                    r#"{"status_code":404,"message":"Not Found","data":null}"#
                };
                let resp = if body.contains("\"status_code\":404") {
                    tiny_http::Response::from_string(body).with_status_code(404)
                } else {
                    tiny_http::Response::from_string(body)
                };
                let _ = rq.respond(resp);
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18091/api/v1").expect("client builds");
        let held = master.pause_game("AT", 3).expect("pause");
        assert!(!held.running, "last segment is the zero one");
        assert!(
            !held.accepting_actions,
            "pause closes the exercise to orders"
        );
        assert_eq!(held.time_factor, 2.0, "chosen rate kept for resume");
        assert_eq!(
            held.segments.last().map(|s| s.source.as_str()),
            Some("pause")
        );
        let live = master.resume_game("AT", 3).expect("resume");
        assert!(live.running && live.accepting_actions);
        assert_eq!(live.time_factor, 2.0, "resume restarts at the chosen rate");
        let fast = master.set_time_factor("AT", 3, 6.0).expect("factor");
        assert_eq!(fast.time_factor, 6.0);
        assert!(
            fast.assumed_now.is_some(),
            "writes echo the instant they built for"
        );
    }

    #[test]
    fn feed_event_maps_section_five_to_fix() {
        // §5 publication: decimal unit id, labels, recorded vs received
        // time, omitted-never-zero optionals, backfilled flag.
        let ev: FeedEvent = serde_json::from_str(
            r#"{"id_unit":13,"name":"KRI Ahmad Yani","hull_number":"KRI-AH-YN","latitude":-6.0888,"longitude":106.9111,"speed_kn":14.2,"course_deg":87.5,"recorded_at":"2026-09-15T09:56:28Z","received_at":"2026-09-15T09:56:29Z","backfilled":false}"#,
        )
        .expect("§5 parses");
        assert!(ev.accuracy_m.is_none(), "absent stays absent, never zero");
        let f = ev.to_fix();
        assert_eq!(f.ship_id, "13");
        assert_eq!(f.ts, "2026-09-15T09:56:28Z");
        assert_eq!(f.received_at.as_deref(), Some("2026-09-15T09:56:29Z"));
        assert_eq!(f.heading_deg, Some(87.5));
        assert_eq!(f.speed_kn, Some(14.2));
        assert_eq!(f.name.as_deref(), Some("KRI Ahmad Yani"));
        assert!(!f.backfilled);
        assert_eq!(f.source, FixSource::Wire);
    }

    #[test]
    fn snapshot_splits_silent_and_fixes() {
        // Standing picture: one reporting vessel (backfilled flush) and
        // one silent vessel (labels, no position key at all).
        let server = tiny_http::Server::http("127.0.0.1:18085").expect("bind test port");
        std::thread::spawn(move || {
            for rq in server.incoming_requests().take(1) {
                assert_eq!(rq.url(), "/api/v1/live-feed/positions");
                let _ = rq.respond(tiny_http::Response::from_string(
                    r#"{"status_code":200,"message":"Successfull","data":[
                        {"id_unit":13,"name":"KRI Ahmad Yani","hull_number":"KRI-AH-YN","position":{"latitude":-6.08,"longitude":106.91,"recorded_at":"2026-09-10T00:00:00Z","received_at":"2026-09-15T09:56:29Z","age_seconds":492301.0,"backfilled":true}},
                        {"id_unit":14,"name":"KRI Ahmad Yani II","hull_number":null}
                    ]}"#,
                ));
            }
        });
        let rest = MinosRest::new("http://127.0.0.1:18085/api/v1").expect("client builds");
        let snap = rest.snapshot("AT").expect("snapshot succeeds");
        assert_eq!(snap.announced.len(), 2);
        assert_eq!(snap.fixes.len(), 1);
        let f = &snap.fixes[0];
        assert_eq!(f.ship_id, "13");
        assert!(f.backfilled);
        assert_eq!(f.received_at.as_deref(), Some("2026-09-15T09:56:29Z"));
        // M4: the server-stated age rides the snapshot fix.
        assert_eq!(f.age_secs, Some(492301.0));
        assert_eq!(f.data_age_secs(1_700_000_000), Some(492301));
    }

    #[test]
    fn replay_loop_stays_fresh_past_wrap() {
        use crate::geo::track::Registry;
        let mut src = FileReplay::from_file("tests/fixtures/tracks.json").expect("fixture loads");
        let mut reg = Registry::default();
        let n = src.frame_count();
        for _ in 0..n {
            let frame = src.poll().unwrap();
            reg.poll(frame);
        }
        let before = reg
            .ships()
            .iter()
            .find(|s| s.ship_id == "nordwind")
            .expect("nordwind tracked")
            .latest
            .ts
            .clone();
        // Wrap: frame 0 re-served. Without receipt stamping the registry
        // would drop it as out-of-order and freeze the inspector.
        std::thread::sleep(std::time::Duration::from_millis(5));
        let frame = src.poll().unwrap();
        reg.poll(frame);
        let after = reg
            .ships()
            .iter()
            .find(|s| s.ship_id == "nordwind")
            .expect("nordwind tracked")
            .latest
            .ts
            .clone();
        assert!(after > before, "wrapped frame accepted: {after} > {before}");
    }

    #[test]
    fn replay_serves_frames_in_order_and_loops() {
        let mut src = FileReplay::from_file("tests/fixtures/tracks.json").expect("fixture loads");
        assert!(src.frame_count() >= 2);
        let first = src.poll().unwrap();
        let ids: Vec<&str> = first.iter().map(|f| f.ship_id.as_str()).collect();
        assert!(ids.contains(&"nordwind") && ids.contains(&"ostsee"));
        let n = src.frame_count();
        for _ in 0..n - 1 {
            src.poll().unwrap();
        }
        let again = src.poll().unwrap();
        assert_eq!(again.len(), first.len());
        assert_eq!(again[0].ship_id, first[0].ship_id);
    }
}
