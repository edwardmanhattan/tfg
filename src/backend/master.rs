//! Master-data reads from Minos (backend split, step 3).
//!
//! - [`MinosMaster`]: helpers, taxonomy, units, hierarchy, games, users.
//! - [`TableData`]: one mirrored table: target, columns, rows.
//! - [`HullSpec`]: one hull's sim-driving figures, plus [`sync_spec`].
//!
//! Row structs (`BackendUser`, `GameRow`, `GameDetail`, `GamePlacement`,
//! `PlacementList`, `JoinResult`, `GameFix`, `GameHullPos`,
//! `PositionList`, `GameClock`, `GameClockSegment`, `InboxMsg`,
//! `MsgRecipient`, `MsgDraft`, `ScenarioRole`, `Participant`,
//! `GameUnit`) feed
//! the session-users panel. Reads stay bearer-authed and
//! envelope-unwrapped; orchestration lives in [`crate::store::sync_from`].

use super::{BackendError, unwrap_envelope, unwrap_envelope_page};

/// Minos master-data reads (master-data ticket): helpers, taxonomy,
/// units, hierarchy. Bearer-authed, envelope-unwrapped, paged where the
/// contract pages. Rows come out as store cells; orchestration lives in
/// [`crate::store::sync_from`].
pub struct MinosMaster {
    base_url: String,
    client: reqwest::blocking::Client,
}

/// One mirrored table: target, columns, and rows.
/// One hull from the register, with its taxonomy NAMES rather than ids.
///
/// See [`MinosMaster::units_named`] for why this exists beside `units`.
#[derive(Debug, Clone)]
pub struct UnitNamed {
    /// The unit id, which is the key the wire reports fixes under: the
    /// live feed and the register share it as a decimal string, so the
    /// roster can join a hull to its track without a name lookup.
    pub id: i64,
    pub name: String,
    pub hull_number: String,
    pub class_name: String,
    pub category_name: String,
    /// The hull's TYPE, as the register's class summary names it.
    ///
    /// The summary carries it (`unit_class.unit_type.name`) and the parser
    /// used to throw it away, so the console could only know a hull's type
    /// from its own local taxonomy — a table that is empty on a machine
    /// whose store never synced. The type is what an observer reads first,
    /// so it comes off the wire now.
    pub type_name: String,
}

pub struct TableData {
    pub table: &'static str,
    pub columns: &'static str,
    pub placeholders: &'static str,
    pub rows: Vec<Vec<crate::store::StoredValue>>,
}

use crate::store::{StoredValue, opt_int, opt_real, opt_text};

impl MinosMaster {
    pub fn new(base_url: &str) -> Result<Self, BackendError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client,
        })
    }

    fn get(&self, token: &str, path: &str) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .get(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .send()?,
        )
    }

    fn str_of(v: &serde_json::Value, key: &str) -> Option<String> {
        v[key].as_str().map(|s| s.to_string())
    }

    fn int_of(v: &serde_json::Value, key: &str) -> Option<i64> {
        v[key].as_i64()
    }

    fn bool_of(v: &serde_json::Value, key: &str) -> bool {
        v[key].as_bool().unwrap_or(false)
    }

    fn helper_row(table: &str, h: &serde_json::Value) -> Vec<StoredValue> {
        vec![
            StoredValue::Text(table.to_string()),
            StoredValue::Int(h["id"].as_i64().unwrap_or(0)),
            StoredValue::Text(h["name"].as_str().unwrap_or("").to_string()),
            StoredValue::Text(h["id_name"].as_str().unwrap_or("").to_string()),
            StoredValue::Text(h["description_en"].as_str().unwrap_or("").to_string()),
            StoredValue::Int(b2i(Self::bool_of(h, "is_system"))),
            StoredValue::Int(b2i(Self::bool_of(h, "is_judge_side"))),
        ]
    }

    /// Every lookup table in one payload, keyed by table name.
    pub fn helpers(&self, token: &str) -> Result<TableData, BackendError> {
        let data = self.get(token, "/helpers")?;
        let helpers = data["helpers"].as_object().cloned().unwrap_or_default();
        let mut rows = Vec::new();
        let mut tables: Vec<String> = helpers.keys().cloned().collect();
        tables.sort();
        for t in tables {
            if let Some(list) = helpers[&t].as_array() {
                for h in list {
                    rows.push(Self::helper_row(&t, h));
                }
            }
        }
        Ok(TableData {
            table: "helpers",
            columns: "table_name, id, name, id_name, description_en, is_system, is_judge_side",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6, ?7",
            rows,
        })
    }

    /// Echelon vocabulary, lowest first, as typed levels: the words a
    /// task organisation is built from. Prefer this over `hierarchy()`
    /// when the order matters — the lookup-table shape has no room for
    /// `echelon_rank`, and the alphabet is not the hierarchy.
    pub fn echelon_levels(&self, token: &str) -> Result<Vec<EchelonLevel>, BackendError> {
        let data = self.get(token, "/hierarchy")?;
        Self::parse_echelon_levels(data)
    }

    /// The echelon vocabulary, ordered by rank. A level without an id or
    /// a rank is refused: an id is how a node names its level, and a
    /// defaulted rank would reorder the vocabulary silently.
    fn parse_echelon_levels(data: serde_json::Value) -> Result<Vec<EchelonLevel>, BackendError> {
        let rows: Vec<EchelonLevelWire> = crate::backend::decode(data)?;
        let mut levels: Vec<EchelonLevel> =
            rows.into_iter().map(EchelonLevelWire::into_level).collect();
        levels.sort_by_key(|level| level.echelon_rank);
        Ok(levels)
    }

    /// Echelon vocabulary, lowest first. Order lives in echelon_rank.
    pub fn hierarchy(&self, token: &str) -> Result<TableData, BackendError> {
        let data = self.get(token, "/hierarchy")?;
        let list = data.as_array().cloned().unwrap_or_default();
        let rows = list
            .iter()
            .map(|h| {
                vec![
                    StoredValue::Int(h["id"].as_i64().unwrap_or(0)),
                    StoredValue::Text(h["name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(h["id_name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(h["description_en"].as_str().unwrap_or("").to_string()),
                    StoredValue::Int(h["echelon_rank"].as_i64().unwrap_or(0)),
                    StoredValue::Int(b2i(Self::bool_of(h, "is_system"))),
                    StoredValue::Text(h["note"].as_str().unwrap_or("").to_string()),
                ]
            })
            .collect();
        Ok(TableData {
            table: "hierarchy_echelons",
            columns: "id, name, id_name, description_en, echelon_rank, is_system, note",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6, ?7",
            rows,
        })
    }

    /// Categories with their type counts (no paging by design).
    pub fn categories(&self, token: &str) -> Result<TableData, BackendError> {
        let data = self.get(token, "/unit-categories")?;
        let list = data.as_array().cloned().unwrap_or_default();
        let rows = list
            .iter()
            .map(|c| {
                vec![
                    StoredValue::Int(c["id"].as_i64().unwrap_or(0)),
                    StoredValue::Text(c["name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(c["id_name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(c["description_en"].as_str().unwrap_or("").to_string()),
                    StoredValue::Int(b2i(Self::bool_of(c, "is_system"))),
                    StoredValue::Int(c["type_count"].as_i64().unwrap_or(0)),
                    opt_int(Self::int_of(c, "id_asset_group")),
                ]
            })
            .collect();
        Ok(TableData {
            table: "unit_categories",
            columns: "id, name, id_name, description_en, is_system, type_count, id_asset_group",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6, ?7",
            rows,
        })
    }

    /// Full taxonomy types (paged defensively; small in practice).
    pub fn types(&self, token: &str) -> Result<TableData, BackendError> {
        let mut rows = Vec::new();
        for page in 1..=50 {
            let data = self.get(
                token,
                &format!("/unit-types?page_size=200&page_number={page}"),
            )?;
            let list = data.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                break;
            }
            for t in &list {
                rows.push(vec![
                    StoredValue::Int(t["id"].as_i64().unwrap_or(0)),
                    StoredValue::Text(t["name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(t["id_name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(t["description_en"].as_str().unwrap_or("").to_string()),
                    StoredValue::Int(b2i(Self::bool_of(t, "is_system"))),
                    opt_int(Self::int_of(&t["category"], "id")),
                    StoredValue::Int(t["class_count"].as_i64().unwrap_or(0)),
                ]);
            }
            if list.len() < 200 {
                break;
            }
        }
        Ok(TableData {
            table: "unit_types",
            columns: "id, name, id_name, description_en, is_system, category_id, class_count",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6, ?7",
            rows,
        })
    }

    /// Classes with taxonomy link, turn rate, and hull count. Class
    /// pictures are intentionally not mirrored: Minos owns images per
    /// hull, and a class image can never stand in for a unit visual.
    pub fn classes(&self, token: &str) -> Result<TableData, BackendError> {
        let mut rows = Vec::new();
        for page in 1..=50 {
            let data = self.get(
                token,
                &format!("/unit-classes?page_size=200&page_number={page}"),
            )?;
            let list = data.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                break;
            }
            for c in &list {
                rows.push(vec![
                    StoredValue::Int(c["id"].as_i64().unwrap_or(0)),
                    StoredValue::Text(c["name"].as_str().unwrap_or("").to_string()),
                    StoredValue::Text(c["id_name"].as_str().unwrap_or("").to_string()),
                    opt_int(Self::int_of(&c["unit_type"], "id")),
                    opt_real(c["default_turn_rate_max_deg_s"].as_f64()),
                    StoredValue::Int(c["hull_count"].as_i64().unwrap_or(0)),
                ]);
            }
            if list.len() < 200 {
                break;
            }
        }
        Ok(TableData {
            table: "unit_classes",
            columns: "id, name, id_name, type_id, turn_rate, hull_count",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6",
            rows,
        })
    }

    /// Hull register, paged. Nested taxonomy objects flatten to ids;
    /// per-version specifications stay server-side in v1 (one request
    /// per hull would turn every sync into a request storm).
    pub fn units(&self, token: &str) -> Result<TableData, BackendError> {
        let mut rows = Vec::new();
        for page in 1..=50 {
            let data = self.get(token, &format!("/units?page_size=200&page_number={page}"))?;
            let list = data.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                break;
            }
            for u in &list {
                rows.push(vec![
                    StoredValue::Int(u["id"].as_i64().unwrap_or(0)),
                    StoredValue::Text(u["name"].as_str().unwrap_or("").to_string()),
                    opt_text(Self::str_of(u, "hull_number")),
                    opt_int(Self::int_of(&u["unit_class"], "id")),
                    opt_int(Self::int_of(&u["unit_status"], "id")),
                    opt_int(Self::int_of(&u["service_branch"], "id")),
                    opt_int(Self::int_of(&u["movement_domain"], "id")),
                    StoredValue::Null,
                ]);
            }
            if list.len() < 200 {
                break;
            }
        }
        // asset_group_id is backfilled after sync (it lives on the
        // category, not the hull); the column is written NULL here.
        Ok(TableData {
            table: "units",
            columns: "id, name, hull_number, class_id, status_id, branch_id, domain_id, asset_group_id",
            placeholders: "?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8",
            rows,
        })
    }

    /// Hull register WITH the taxonomy names, for a surface that shows a
    /// class name rather than an id.
    ///
    /// [`Self::units`] flattens the taxonomy to ids by design: the console
    /// resolves them from the catalog after a sync, so a name would be
    /// carried twice. A shell that has no store yet wants the name directly,
    /// and asking for the id would mean fetching the catalog as well — so
    /// this reads the nested names off the same endpoint.
    ///
    /// One page: the register is 25 hulls today and the callers that need
    /// every hull use [`Self::units`], which pages.
    pub fn units_named(&self, token: &str) -> Result<Vec<UnitNamed>, BackendError> {
        let data = self.get(token, "/units?page_size=200&page_number=1")?;
        let list = data.as_array().cloned().unwrap_or_default();
        Ok(list
            .iter()
            .map(|u| UnitNamed {
                id: Self::int_of(u, "id").unwrap_or(0),
                name: u["name"].as_str().unwrap_or("").to_string(),
                hull_number: Self::str_of(u, "hull_number").unwrap_or_else(|| "—".to_string()),
                class_name: Self::str_of(&u["unit_class"], "name")
                    .unwrap_or_else(|| "—".to_string()),
                category_name: Self::str_of(&u["unit_class"]["category"], "name")
                    .unwrap_or_else(|| "—".to_string()),
                // Empty and not a dash: "the register did not name a type"
                // and "the type is a dash" are different answers, and only
                // the first one may reach the panel as a dash.
                type_name: Self::str_of(&u["unit_class"]["unit_type"], "name").unwrap_or_default(),
            })
            .collect())
    }

    /// Declared branch → category ownership (setup-overhaul picker):
    /// ids only — the rows themselves come from categories(). Empty is
    /// a real answer (a branch owning nothing renders a zero, not an
    /// error); non-numeric ids are refused upstream with 422.
    pub fn category_ids_for_branch(
        &self,
        token: &str,
        branch_id: i64,
    ) -> Result<Vec<i64>, BackendError> {
        let data = self.get(
            token,
            &format!("/unit-categories?id_service_branch={branch_id}"),
        )?;
        Ok(data
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|c| c["id"].as_i64())
            .filter(|id| *id > 0)
            .collect())
    }

    fn post(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .post(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .json(&body)
                .send()?,
        )
    }

    /// A created thing is specifically HTTP 201. Other successful
    /// statuses are not interchangeable with the answer and become an
    /// Unknown result at the command surface. An ORDER is not one of
    /// these: the server answers 201 or 202 for it, and the status says
    /// which — see [`Self::post_created_or_accepted`].
    fn post_created(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, BackendError> {
        let response = self
            .client
            .post(&format!("{}{}", self.base_url, path))
            .bearer_auth(token)
            .json(&body)
            .send()?;
        let status = response.status();
        let request_id = crate::backend::request_id_of(&response);
        if !status.is_success() {
            let body: serde_json::Value = response.json().unwrap_or(serde_json::Value::Null);
            return Err(BackendError::http_error(status.as_u16(), &body, request_id));
        }
        if status != reqwest::StatusCode::CREATED {
            return Err(BackendError::Other(format!(
                "Minos order response was HTTP {}, expected 201",
                status.as_u16()
            )));
        }
        let body: serde_json::Value = response.json()?;
        Ok(body["data"].clone())
    }

    /// A POST whose answer comes in one of TWO shapes, told apart by
    /// the status: 201 for an order the server applied, 202 for one it
    /// is holding. The status IS the discriminator — Minos sends it
    /// deliberately, so that a client cannot mistake a held order for
    /// a leg — and the two bodies are not interchangeable: the first
    /// carries a position and an instant, the second carries neither.
    ///
    /// The envelope is unwrapped here and the status carried out
    /// BESIDE it, because the status is the part of the answer that
    /// says which body this is.
    fn post_created_or_accepted(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<(reqwest::StatusCode, serde_json::Value), BackendError> {
        let response = self
            .client
            .post(&format!("{}{}", self.base_url, path))
            .bearer_auth(token)
            .json(&body)
            .send()?;
        let status = response.status();
        let request_id = crate::backend::request_id_of(&response);
        if !status.is_success() {
            let body: serde_json::Value = response.json().unwrap_or(serde_json::Value::Null);
            return Err(BackendError::http_error(status.as_u16(), &body, request_id));
        }
        let body: serde_json::Value = response.json()?;
        Ok((status, body["data"].clone()))
    }

    fn patch(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .patch(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .json(&body)
                .send()?,
        )
    }

    fn delete(&self, token: &str, path: &str) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .delete(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .send()?,
        )
    }

    /// PUT with a JSON body (placements, re-parenting, appointments):
    /// every route that keeps its argument in the body rather than in the
    /// path. Bodiless PUTs exist too — [`Self::put_empty`].
    fn put(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .put(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .json(&body)
                .send()?,
        )
    }

    /// Bodiless PUT (readiness declare): no `.json()`, so no
    /// `Content-Type` and no empty object for the validator to trip on.
    fn put_empty(&self, token: &str, path: &str) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .put(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .send()?,
        )
    }

    /// Bodiless POST (pause, resume): the path is the whole request.
    fn post_empty(&self, token: &str, path: &str) -> Result<serde_json::Value, BackendError> {
        unwrap_envelope(
            self.client
                .post(&format!("{}{}", self.base_url, path))
                .bearer_auth(token)
                .send()?,
        )
    }

    /// One page walk for small paged endpoints (games, users): 100 rows
    /// a page, stops at the first short page. Permission failures (403)
    /// surface as errors — the UI degrades to the game roster instead.
    /// A `data` block that is not an array is a decode failure, never an
    /// empty list: "nothing here" and "this answer is not a list" are
    /// different facts and a caller can only act on the first.
    fn paged(&self, token: &str, path: &str) -> Result<Vec<serde_json::Value>, BackendError> {
        let mut out = Vec::new();
        let sep = if path.contains('?') { '&' } else { '?' };
        for page in 1..=10 {
            let data = self.get(
                token,
                &format!("{path}{sep}page_size=100&page_number={page}"),
            )?;
            let list: Vec<serde_json::Value> = crate::backend::decode(data)?;
            let short = list.len() < 100;
            out.extend(list);
            if short {
                break;
            }
        }
        Ok(out)
    }

    fn enc(s: &str) -> String {
        let mut o = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                o.push(b as char);
            } else {
                o.push_str(&format!("%{b:02X}"));
            }
        }
        o
    }

    /// Games for the session-users picker (summary shape, newest first).
    /// The caller's own identity: id and display name.
    ///
    /// The one read that says WHOSE seat to look for. `/users/me` is the
    /// server's own answer to "who am I", so the client never has to decode
    /// its own token to find out.
    pub fn me(&self, token: &str) -> Result<(i64, String), BackendError> {
        let data = self.get(token, "/users/me")?;
        Self::parse_me(data)
    }

    /// Who the server says the caller is. The id is the seat identity,
    /// so it is required; the display name may be absent.
    fn parse_me(data: serde_json::Value) -> Result<(i64, String), BackendError> {
        let wire: MeWire = crate::backend::decode(data)?;
        Ok((wire.id, wire.name))
    }

    pub fn games_list(&self, token: &str) -> Result<Vec<GameRow>, BackendError> {
        self.games_list_in(token, None)
    }

    /// The game list, FILTERED BY STATE where the caller asked for one.
    ///
    /// The landing's tabs send `state` (the handoff §3.1) and the counts come
    /// from THIS read unfiltered and cached, because a filtered page cannot
    /// count the tabs it filtered out. One route, two questions — which is
    /// why the filter is a parameter rather than a second method that would
    /// have to remember the same row shape.
    ///
    /// `state` is the wire word (`planning`, `preparation`, `execution`,
    /// `closure`) and `None` is the whole list. An unrecognised word is the
    /// server's to refuse, not this client's to correct.
    pub fn games_list_in(
        &self,
        token: &str,
        state: Option<&str>,
    ) -> Result<Vec<GameRow>, BackendError> {
        let path = match state {
            Some(state) if !state.trim().is_empty() => {
                format!("/games?state={}", Self::enc(state.trim()))
            }
            _ => "/games".to_string(),
        };
        self.paged(token, &path)?
            .into_iter()
            .map(Self::parse_game_row)
            .collect()
    }

    /// One row of the game list.
    ///
    /// `created_at` is the landing's `WHEN` column (erratum 11: the sheet's
    /// `ORIGIN` column has no API backing and is dropped; `WHEN` is this
    /// field). It rides as the server's own stamp — the console renders the
    /// instant rather than re-deriving a date from it.
    fn parse_game_row(data: serde_json::Value) -> Result<GameRow, BackendError> {
        let wire: GameRowWire = crate::backend::decode(data)?;
        Ok(wire.into_row())
    }

    /// Backend user directory (session-users ticket): live-read, paged,
    /// optional search plus the latest contract's `id_user_status` /
    /// `id_app_role` filters (sent only when set). Needs `read` on
    /// `/system/users` — a 403 here is the roster-fallback signal, not
    /// a bug.
    pub fn users_list(
        &self,
        token: &str,
        search: &str,
        status_id: Option<i64>,
        app_role_id: Option<i64>,
    ) -> Result<Vec<BackendUser>, BackendError> {
        let mut qs: Vec<String> = Vec::new();
        if !search.trim().is_empty() {
            qs.push(format!("search={}", Self::enc(search.trim())));
        }
        if let Some(s) = status_id {
            qs.push(format!("id_user_status={s}"));
        }
        if let Some(r) = app_role_id {
            qs.push(format!("id_app_role={r}"));
        }
        let path = if qs.is_empty() {
            "/users".to_string()
        } else {
            format!("/users?{}", qs.join("&"))
        };
        self.paged(token, &path)?
            .into_iter()
            .map(Self::parse_user_row)
            .collect()
    }

    /// One directory row. The account id is the identity seating binds
    /// to, so a row without one is refused rather than quietly dropped;
    /// the personnel prose and the optional status lookup may be absent.
    fn parse_user_row(data: serde_json::Value) -> Result<BackendUser, BackendError> {
        let wire: BackendUserWire = crate::backend::decode(data)?;
        Ok(wire.into_user())
    }

    /// One roster row, parsed for the read and for every write that
    /// answers with the whole roster (latest contract: seat / role
    /// change / remove all return it — no read-after-write).
    ///
    /// The server answers either the wrapped object (`participants`) or a
    /// bare array. Both are decoded into the same rows, but an answer that
    /// is neither shape is now a decode failure: an empty roster is the one
    /// answer an operator cannot act on, and the client must not invent it.
    fn parse_roster(data: serde_json::Value) -> Result<Vec<Participant>, BackendError> {
        let wire: RosterWire = crate::backend::decode(data)?;
        Ok(wire
            .into_rows()
            .into_iter()
            .map(ParticipantWire::into_participant)
            .collect())
    }

    /// One game piece row, parsed for the read and for the commander
    /// write (whose response is the refreshed units array).
    ///
    /// The row says THREE things about embarkation and they are different
    /// facts, so each keeps its own name:
    ///
    /// - `id_host` / `host_name` — where the piece IS in this exercise;
    /// - `register_host_id` / `register_host_name` — where the FLEET
    ///   REGISTER says it belongs, whether or not it is there;
    /// - `register_contents` — what the register says THIS hull carries,
    ///   with `in_game` telling which of those are already pieces here.
    fn parse_units(data: serde_json::Value) -> Result<Vec<GameUnit>, BackendError> {
        crate::backend::decode(data)
    }

    /// One game's roster (staff-facing): exercise side first by server order.
    pub fn game_participants(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<Vec<Participant>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/participants"))?;
        Self::parse_roster(data)
    }

    /// Seat somebody in a game (planning|preparation only, one role per
    /// person). A 409 names the world refusing (already seated, closed
    /// roster) — loud by contract. The response is the whole roster.
    pub fn add_participant(
        &self,
        token: &str,
        game_id: i64,
        user_id: i64,
        role_id: i64,
        call_sign: &str,
    ) -> Result<Vec<Participant>, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/participants"),
            serde_json::json!({ "id_user": user_id, "id_game_role": role_id, "call_sign": call_sign }),
        )?;
        Self::parse_roster(data)
    }

    /// Move somebody to another game role (planning|preparation). The
    /// change **clears that seat's readiness**; response is the whole
    /// roster. Same 409 as seating when already held.
    pub fn set_participant_role(
        &self,
        token: &str,
        game_id: i64,
        user_id: i64,
        role_id: i64,
    ) -> Result<Vec<Participant>, BackendError> {
        let data = self.patch(
            token,
            &format!("/games/{game_id}/participants/{user_id}"),
            serde_json::json!({ "id_game_role": role_id }),
        )?;
        Self::parse_roster(data)
    }

    /// Take somebody off the roster (hard delete, idempotent — an absent
    /// id is not an error). Response is the whole roster.
    pub fn remove_participant(
        &self,
        token: &str,
        game_id: i64,
        user_id: i64,
    ) -> Result<Vec<Participant>, BackendError> {
        let data = self.delete(token, &format!("/games/{game_id}/participants/{user_id}"))?;
        Self::parse_roster(data)
    }

    /// A game's seating roles: the ids the roster writes validate
    /// against. The helpers mirror carries the global vocabulary; the
    /// GAME carries the ids, and the two are only equal by coincidence —
    /// seating with a helper id answers 409 when they differ.
    pub fn game_roles(&self, token: &str, game_id: i64) -> Result<Vec<GameRole>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/roles"))?;
        Self::parse_game_roles(data)
    }

    /// The game-role TEMPLATES: the vocabulary a draft seats from before a game
    /// exists (`GET /game-roles`).
    ///
    /// A BLANK DRAFT HAS NO GAME, so there is no `/games/{id}/roles` to read —
    /// yet the picker still has to offer the deployment's own role names, not
    /// three hardcoded ones. This is that read. The ids here do NOT belong to
    /// any game and are never sent: the press resolves each seat by NAME
    /// against the game it creates (`§12.3`), which is what
    /// `MasterTransport`'s role map is for.
    pub fn game_role_templates(&self, token: &str) -> Result<Vec<GameRole>, BackendError> {
        let data = self.get(token, "/game-roles")?;
        Self::parse_game_roles(data)
    }

    /// Game roles arrive two ways — a bare array, or an object holding
    /// `game_roles` (or `data`) — so both shapes read rather than one
    /// assumed. A row without an id is an error, not a seat nobody can use.
    fn parse_game_roles(data: serde_json::Value) -> Result<Vec<GameRole>, BackendError> {
        let wire: GameRoleBookWire = crate::backend::decode(data)?;
        wire.into_roles()
    }

    /// A game's order of battle with current commanders.
    pub fn game_units_list(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<Vec<GameUnit>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/units"))?;
        Self::parse_units(data)
    }

    /// Hand a game piece to a commander (planning|preparation). The new
    /// commander must be a participant and never judge-side — refused
    /// loudly otherwise. The response is the refreshed units array.
    pub fn set_unit_commander(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        commander_id: i64,
    ) -> Result<Vec<GameUnit>, BackendError> {
        let data = self.patch(
            token,
            &format!("/games/{game_id}/units/{unit_id}"),
            serde_json::json!({ "id_commander": commander_id }),
        )?;
        Self::parse_units(data)
    }

    /// Create a game session (the concept's "Create Game"): born in
    /// `planning`, nothing else exists yet — participants, units and
    /// hierarchy attach afterwards, while planning lasts. Only `name`
    /// and `mode` are required; blank optionals are omitted, never sent
    /// empty. Mode is fixed at creation — no operation changes it after,
    /// so the picker lives on the create form and nowhere else.
    ///
    /// The planned window rides along because the server accepts it here and
    /// because a game created without one cannot reach `execution`: the gate
    /// names the missing window, and the only writers of the window are this
    /// route and the PATCH. An exercise whose window the operator stated at
    /// the door does not have to be repaired in a second panel afterwards.
    pub fn create_game(&self, token: &str, req: &NewGame) -> Result<GameRow, BackendError> {
        let data = self.post(token, "/games", new_game_body(req))?;
        let wire: GameRowWire = crate::backend::decode(data)?;
        Ok(wire.into_row())
    }

    /// Put a hull into a game as a commanded piece
    /// (planning|preparation). `id_commander` is required — a piece IS a
    /// hull commanded by a participant of this game, never judge-side —
    /// so players seat before fleet assigns. 409 when the hull is
    /// already in this game. Response is the refreshed units array.
    ///
    /// `with_contents` is THE OPERATOR'S CHOICE, and it is the register's copy
    /// of what the hull carries: the server puts every one of them in the
    /// exercise, aboard her and uncommanded, in the same transaction. It is
    /// OFF by default on the route because it changes the force's size — each
    /// arriving hull is one the execution gate wants a commander for — and the
    /// console passes the picker's toggle rather than deciding for the
    /// operator.
    pub fn assign_unit(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        commander_id: Option<i64>,
        with_contents: bool,
    ) -> Result<Vec<GameUnit>, BackendError> {
        // THE COMMANDER IS OPTIONAL. `POST /games/{id}/units` takes the hull
        // alone (verified against the dev server: 201, and the row comes back
        // without `id_commander`), which is what lets a plan be saved before
        // its commanders are named. The start gate is where the force has to
        // be complete, not the save.
        let mut body = serde_json::json!({ "id_unit": unit_id });
        if let Some(commander) = commander_id {
            body["id_commander"] = serde_json::Value::from(commander);
        }
        if with_contents {
            body["with_contents"] = serde_json::Value::Bool(true);
        }
        let data = self.post(token, &format!("/games/{game_id}/units"), body)?;
        Self::parse_units(data)
    }

    /// Take a hull out of a game (hard delete, idempotent — an absent
    /// hull is not an error). Response is the refreshed units array.
    pub fn remove_unit(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
    ) -> Result<Vec<GameUnit>, BackendError> {
        let data = self.delete(token, &format!("/games/{game_id}/units/{unit_id}"))?;
        Self::parse_units(data)
    }

    /// WHETHER ONE ROLE holds the transition grant, by the server's own matrix.
    ///
    /// Minos authorises a transition through the GAME-DOMAIN policy
    /// `game_role:<id>, *, /games/transitions, transition` — role ids are per
    /// game, and the policy is seeded onto the role named `Game Master` and
    /// cloned into every game with it. So "who runs this exercise" is a
    /// question the matrix answers, and a client that guesses by name is one
    /// rename away from seating nobody who can drive.
    pub fn role_may_transition(
        &self,
        token: &str,
        role_id: i64,
    ) -> Option<bool> {
        let data = self
            .get(token, &format!("/game-roles/{role_id}/permissions"))
            .ok()?;
        let permissions = data["permissions"].as_array()?;
        Some(permissions.iter().any(|p| {
            p["object"].as_str() == Some("/games/transitions")
                && p["action"].as_str() == Some("transition")
        }))
    }

    /// THE ROLE THAT RUNS AN EXERCISE, out of the roles a seat may hold.
    ///
    /// The first role whose matrix carries the transition grant. `None` when
    /// none does — a deployment whose `Game Master` role was stripped of it,
    /// which is a fact the console should say rather than paper over with a
    /// name it remembers.
    pub fn runs_the_exercise_role(
        &self,
        token: &str,
        roles: &[GameRole],
    ) -> Option<GameRole> {
        roles
            .iter()
            .find(|role| self.role_may_transition(token, role.id) == Some(true))
            .cloned()
    }

    /// WHETHER THIS ACCOUNT MAY MOVE THIS GAME — the server's own question,
    /// asked BEFORE the transition is sent.
    ///
    /// Minos authorises `POST /games/{id}/transitions` by being *this game's*
    /// Game Master, which is an instance comparison in the service rather than
    /// a Casbin object: the grant lives on the participant's game role, and a
    /// seat without it is refused with `403`. A press that discovers this at
    /// the last rung has already written seven positions and shows the
    /// operator "403 · TRANSITION" with no request id — which says nothing
    /// about who should have been seated.
    ///
    /// `None` is "not knowable": no seat here, or a read that failed. The
    /// server decides then, which is the honest fallback — a client that
    /// refused on a failed read would be inventing a rule it could not see.
    pub fn may_transition(
        &self,
        token: &str,
        game_id: i64,
    ) -> Option<bool> {
        let (me, _name) = self.me(token).ok()?;
        let parts = self.game_participants(token, game_id).ok()?;
        let role_id = parts.iter().find(|p| p.user_id == me)?.role_id;
        let data = self
            .get(token, &format!("/game-roles/{role_id}/permissions"))
            .ok()?;
        let permissions = data["permissions"].as_array()?;
        Some(permissions.iter().any(|p| {
            p["object"].as_str() == Some("/games/transitions")
                && p["action"].as_str() == Some("transition")
        }))
    }

    /// Move a game one step forward (planning→preparation→execution→
    /// closure). Game-Master authority, forward-only; the gate refusal
    /// names every missing ingredient at once — loud by contract.
    pub fn transition_game(
        &self,
        token: &str,
        game_id: i64,
        to: &str,
    ) -> Result<GameRow, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/transitions"),
            serde_json::json!({ "to": to }),
        )?;
        let wire: GameRowWire = crate::backend::decode(data)?;
        Ok(wire.into_row())
    }

    /// One game's authoritative state (H1): `GET /games/{id}` unwraps
    /// to the detail projection — id, name, mode, state. The held game's
    /// local stage derives from this, never from a local flag alone;
    /// Minos is forward-only, so this read is the only way to learn a
    /// transition another client made.
    pub fn game_detail(&self, token: &str, game_id: i64) -> Result<GameDetail, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}"))?;
        Self::parse_game_detail(data)
    }

    /// One game detail read, shared by the hold projection and the
    /// update answer (the mutation re-reads and returns the same
    /// shape the detail endpoint serves).
    fn parse_game_detail(data: serde_json::Value) -> Result<GameDetail, BackendError> {
        let wire: GameDetailWire = crate::backend::decode(data)?;
        Ok(wire.into_detail())
    }

    /// Partial game edit (admin ticket): the six text fields the
    /// create form owns plus pace and the planned window — absent leaves
    /// alone, empty area/map_tag clears (nullable columns).
    /// Admin-granted, planning-only; the answer is the re-read detail,
    /// applied like any bundle detail.
    pub fn update_game(
        &self,
        token: &str,
        game_id: i64,
        upd: &GameUpdate,
    ) -> Result<GameDetail, BackendError> {
        let mut body = serde_json::Map::new();
        let mut text = |key: &str, v: &Option<String>| {
            if let Some(s) = v {
                body.insert(key.to_string(), serde_json::Value::String(s.clone()));
            }
        };
        text("name", &upd.name);
        text("description", &upd.description);
        text("purpose", &upd.purpose);
        text("target", &upd.target);
        text("area", &upd.area);
        text("map_tag", &upd.map_tag);
        // Each clock key on its own, because the server merges them one at a
        // time: a PATCH that moves only `actual_end` is checked against the
        // start already ON THE GAME. Writing the pair together would be the
        // same request, and writing only the filled one is what lets an
        // operator fix one end without restating the other.
        text("actual_start", &upd.window.actual_start);
        text("actual_end", &upd.window.actual_end);
        text("assumed_start", &upd.window.assumed_start);
        text("assumed_end", &upd.window.assumed_end);
        if let Some(p) = upd.pace {
            body.insert(
                "pace".to_string(),
                serde_json::Value::String(p.wire().to_string()),
            );
        }
        let data = self.patch(
            token,
            &format!("/games/{game_id}"),
            serde_json::Value::Object(body),
        )?;
        Self::parse_game_detail(data)
    }

    /// Discard a game (admin ticket): planning-only, soft server-side
    /// with game-scoped roles revoked. The caller drops the hold —
    /// a deleted game reads exactly like a vanished one.
    pub fn delete_game(&self, token: &str, game_id: i64) -> Result<(), BackendError> {
        self.delete(token, &format!("/games/{game_id}"))?;
        Ok(())
    }

    /// The setup view of an exercise's map (C2): where the force has
    /// been put, plus the gate's own placement arithmetic. `unplaced`
    /// and `ready` come from the server — a client recomputing them
    /// from the two lists would be one off-by-one away from promising
    /// an advance the server will refuse.
    pub fn placements_list(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<PlacementList, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/placements"))?;
        Self::parse_placements(data)
    }

    /// Put a hull at its starting coordinates (C2: planning|preparation
    /// only — after play begins the first fix leg is frozen and this
    /// refuses). Answers with the whole setup view, so the map screen
    /// learns immediately how much of the force is still to come.
    pub fn set_placement(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        latitude: f64,
        longitude: f64,
    ) -> Result<PlacementList, BackendError> {
        let data = self.put(
            token,
            &format!("/games/{game_id}/units/{unit_id}/placement"),
            serde_json::json!({ "latitude": latitude, "longitude": longitude }),
        )?;
        Self::parse_placements(data)
    }

    /// Take a hull off the map (idempotent — unplaced stays unplaced).
    /// The piece stays in the exercise. Answers with the setup view.
    pub fn clear_placement(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
    ) -> Result<PlacementList, BackendError> {
        let data = self.delete(
            token,
            &format!("/games/{game_id}/units/{unit_id}/placement"),
        )?;
        Self::parse_placements(data)
    }

    /// Add a node to a game's task organisation (planning|preparation
    /// only — the organisation is the plan, and the plan closes when play
    /// begins). `echelon_id` names the LEVEL, an id read from
    /// [`Self::echelon_levels`] rather than a spelled name, because the
    /// vocabulary is master data an operator may rename. `parent_id`
    /// absent means a root: a game may hold several trees, so no parent is
    /// a complete statement rather than a missing one. A blank icon or
    /// note is omitted, as the create form omits its blank optionals.
    ///
    /// THE ANSWER IS THE WHOLE FOREST, not the node just made: the server
    /// re-reads the tree and sends it, so the created node is the one
    /// carrying the echelon, name and parent this call named, and its id
    /// comes out of that forest rather than from the write.
    pub fn hierarchy_create_node(
        &self,
        token: &str,
        game_id: i64,
        echelon_id: i64,
        name: &str,
        parent_id: Option<i64>,
        icon: &str,
        note: &str,
    ) -> Result<Vec<HierarchyNode>, BackendError> {
        let mut body = serde_json::json!({
            "id_unit_hierarchy": echelon_id,
            "name": name,
        });
        if let Some(p) = parent_id {
            body["parent_id"] = serde_json::Value::from(p);
        }
        if !icon.trim().is_empty() {
            body["icon"] = serde_json::Value::String(icon.to_string());
        }
        if !note.trim().is_empty() {
            body["note"] = serde_json::Value::String(note.to_string());
        }
        let data = self.post(token, &format!("/games/{game_id}/hierarchy"), body)?;
        Self::parse_hierarchy_forest(data)
    }

    /// Rename a node (planning|preparation only). Every field the update
    /// request can carry is optional and an absent key leaves the node
    /// alone, so this sends only a name when one is given; a request that
    /// names nothing changes nothing, which is a legitimate no-op rather
    /// than an error.
    pub fn hierarchy_update_node(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
        name: Option<&str>,
    ) -> Result<(), BackendError> {
        let mut body = serde_json::Map::new();
        if let Some(n) = name {
            body.insert("name".to_string(), serde_json::Value::String(n.to_string()));
        }
        self.patch(
            token,
            &format!("/games/{game_id}/hierarchy/{node_id}"),
            serde_json::Value::Object(body),
        )?;
        Ok(())
    }

    /// Remove a node from a game's task organisation (planning|preparation
    /// only). The server refuses while the node still has children, and
    /// hulls placed at it stay in the exercise — merely out of the tree —
    /// so re-organising the force never withdraws it. Both loud, neither
    /// cascaded.
    pub fn hierarchy_delete_node(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
    ) -> Result<(), BackendError> {
        self.delete(token, &format!("/games/{game_id}/hierarchy/{node_id}"))?;
        Ok(())
    }

    /// Re-parent a node (planning|preparation only). Its own route rather
    /// than a field on the rename, because a nil parent there would make
    /// "make this a root" and "leave the parent alone" the same request —
    /// becoming a root is [`Self::hierarchy_detach_node`]. The server
    /// refuses a parent ranking below the node and a move into the node's
    /// own descendants, both loudly.
    pub fn hierarchy_move_node(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
        parent_id: i64,
    ) -> Result<(), BackendError> {
        self.put(
            token,
            &format!("/games/{game_id}/hierarchy/{node_id}/parent"),
            serde_json::json!({ "parent_id": parent_id }),
        )?;
        Ok(())
    }

    /// Lift a node to the top level (planning|preparation only) — a game
    /// may hold several trees, so becoming a root is an ordinary act and
    /// not a way of clearing a mistake. The DELETE to the move's PUT, and
    /// the pair is what keeps a nil parent from standing for both.
    pub fn hierarchy_detach_node(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
    ) -> Result<(), BackendError> {
        self.delete(
            token,
            &format!("/games/{game_id}/hierarchy/{node_id}/parent"),
        )?;
        Ok(())
    }

    /// Appoint the participant who commands a node (planning|preparation
    /// only, like every other tree write: the organisation is the plan and
    /// the plan is fixed when play begins). The person must be a
    /// participant of this game and never judge-side, and must command
    /// nothing else — a hull OR a node, never both — refused loudly
    /// otherwise.
    pub fn hierarchy_set_commander(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
        user_id: i64,
    ) -> Result<(), BackendError> {
        self.put(
            token,
            &format!("/games/{game_id}/hierarchy/{node_id}/commander"),
            serde_json::json!({ "id_commander": user_id }),
        )?;
        Ok(())
    }

    /// Leave a node uncommanded (planning|preparation only). Idempotent
    /// while nobody commands it, and refused loudly (409) while units or
    /// task groups still sit under it — that would leave a force nobody
    /// can order, and the operator's way out is to appoint somebody else,
    /// which is one request rather than two.
    pub fn hierarchy_clear_commander(
        &self,
        token: &str,
        game_id: i64,
        node_id: i64,
    ) -> Result<(), BackendError> {
        self.delete(
            token,
            &format!("/games/{game_id}/hierarchy/{node_id}/commander"),
        )?;
        Ok(())
    }

    /// Put a hull at a node of the task organisation
    /// (planning|preparation only). Placement is not assignment: the hull
    /// is already a piece of this exercise, and this says only where it
    /// sits in the plan, so a piece may be in the game and unplaced —
    /// neither act implies the other.
    pub fn game_unit_place(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        node_id: i64,
    ) -> Result<(), BackendError> {
        self.put(
            token,
            &format!("/games/{game_id}/units/{unit_id}/hierarchy"),
            serde_json::json!({ "id_hierarchy_node": node_id }),
        )?;
        Ok(())
    }

    /// Take a hull out of the tree without taking it out of the game
    /// (planning|preparation only). Idempotent — an already unplaced hull
    /// stays unplaced, which is the caller's intent either way.
    pub fn game_unit_unplace(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
    ) -> Result<(), BackendError> {
        self.delete(
            token,
            &format!("/games/{game_id}/units/{unit_id}/hierarchy"),
        )?;
        Ok(())
    }

    /// Enter a game room with its key (C2). The key is the only input —
    /// the client does not know the game id yet. Answers with the game
    /// plus the caller's own participant row, which also confirms the
    /// caller's user id for readiness matching. Unknown key is 404, a
    /// valid key without a seat is 403 (ask the Game Master), both loud.
    pub fn join_game(&self, token: &str, room_key: &str) -> Result<JoinResult, BackendError> {
        let data = self.post(
            token,
            "/games/join",
            serde_json::json!({ "room_key": room_key }),
        )?;
        Self::parse_join(data)
    }

    /// Declare (PUT) or withdraw (DELETE) the CALLER's own readiness
    /// (C2). Nobody can declare for somebody else — there is no user id
    /// in the request. Judge-side callers are refused loudly (409):
    /// the gate exempts them, so accepting would lie. Answers with the
    /// game plus the caller's row.
    pub fn set_readiness(
        &self,
        token: &str,
        game_id: i64,
        ready: bool,
    ) -> Result<JoinResult, BackendError> {
        let data = if ready {
            self.put_empty(token, &format!("/games/{game_id}/readiness"))?
        } else {
            self.delete(token, &format!("/games/{game_id}/readiness"))?
        };
        Self::parse_join(data)
    }

    /// Give a heading and speed to a hull the caller commands (C3).
    /// Heading 0 is due north, not missing; speed 0 is stop, not
    /// absence. The server owns the fix chain, assumed time, clamping,
    /// and history — the answer is the fix the order closed at, so the
    /// client learns where the hull had reached when the order landed.
    /// Refused loudly outside execution, while paused, or for a hull
    /// the caller does not command: never queued, never synthesised.
    /// Order a unit to steer. `medium` names the medium the order is
    /// judged in; the server clamps the speed to the hull's maximum
    /// for that medium (or the hull's own movement domain when the
    /// order names none). An Amphibious hull has no default medium and
    /// is refused until the order names one — the caller must send it.
    ///
    /// THE ANSWER IS ONE OF TWO, AND THE STATUS SAYS WHICH. A `maneuver`
    /// exercise applies the order at once and answers 201 with the fix
    /// it closed at. A `scenario` exercise HOLDS the order until a step
    /// that relates the hull is played, and answers 202 with the held
    /// order — no position and no instant, because neither is known
    /// until the order is released. A client that read the 202 body as
    /// a fix would draw a hull that has not moved; a client that
    /// refused the 202 would report an ordinary order as a failure.
    /// So the two are different answers, and the client says which it
    /// got.
    pub fn order_unit(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        heading_deg: f64,
        speed_kn: f64,
        medium: Option<&str>,
    ) -> Result<OrderOutcome, BackendError> {
        let mut body = serde_json::json!({ "heading_deg": heading_deg, "speed_kn": speed_kn });
        if let Some(m) = medium {
            body["medium"] = serde_json::Value::String(m.to_string());
        }
        let (status, data) = self.post_created_or_accepted(
            token,
            &format!("/games/{game_id}/units/{unit_id}/order"),
            body,
        )?;
        if status == reqwest::StatusCode::CREATED {
            return Ok(OrderOutcome::Applied(Self::parse_order_fix(
                &data, unit_id,
            )?));
        }
        if status == reqwest::StatusCode::ACCEPTED {
            return Ok(OrderOutcome::Staged(Self::parse_staged_order(
                &data,
                Some(unit_id),
            )?));
        }
        Err(BackendError::Other(format!(
            "Minos order response was HTTP {}, expected 201 or 202",
            status.as_u16()
        )))
    }

    /// The fix an applied order closed at. The validation is the
    /// server's own arithmetic, checked here so that a body the client
    /// cannot believe is refused rather than drawn: a heading outside
    /// the compass, a speed below nought, a coordinate off the globe,
    /// or a `clamped` flag that disagrees with the requested speed the
    /// body carries beside it.
    fn parse_order_fix(data: &serde_json::Value, unit_id: i64) -> Result<GameFix, BackendError> {
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos order response: missing or invalid {field}"
            ))
        };
        let response_unit = data["id_unit"]
            .as_i64()
            .ok_or_else(|| malformed("id_unit"))?;
        if response_unit != unit_id {
            return Err(BackendError::Other(format!(
                "malformed Minos order response: id_unit {response_unit} does not match path {unit_id}"
            )));
        }
        let assumed_time = data["assumed_time"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| malformed("assumed_time"))?
            .to_string();
        let latitude = data["latitude"]
            .as_f64()
            .ok_or_else(|| malformed("latitude"))?;
        let longitude = data["longitude"]
            .as_f64()
            .ok_or_else(|| malformed("longitude"))?;
        let applied_heading = data["heading_deg"]
            .as_f64()
            .ok_or_else(|| malformed("heading_deg"))?;
        let applied_speed = data["speed_kn"]
            .as_f64()
            .ok_or_else(|| malformed("speed_kn"))?;
        let clamped = data["clamped"]
            .as_bool()
            .ok_or_else(|| malformed("clamped"))?;
        let requested_speed = match data.get("requested_speed_kn") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(
                value
                    .as_f64()
                    .ok_or_else(|| malformed("requested_speed_kn"))?,
            ),
        };
        if !applied_heading.is_finite()
            || !(0.0..360.0).contains(&applied_heading)
            || !applied_speed.is_finite()
            || applied_speed < 0.0
            || !latitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !longitude.is_finite()
            || !(-180.0..=180.0).contains(&longitude)
            || requested_speed.is_some_and(|requested| !requested.is_finite() || requested < 0.0)
            || clamped != requested_speed.is_some()
            || (clamped && requested_speed.is_some_and(|requested| requested <= applied_speed))
        {
            return Err(BackendError::Other(
                "malformed Minos order response: invalid authoritative GameFix values".into(),
            ));
        }
        Ok(GameFix {
            unit_id: response_unit,
            assumed_time,
            latitude,
            longitude,
            heading: applied_heading,
            speed: applied_speed,
            requested_speed,
            clamped,
            created_at: data["created_at"].as_str().map(str::to_string),
            created_by: data["created_by"].as_i64(),
        })
    }

    /// One HELD order, as the server publishes it: what the hull will
    /// do when the order is released, and nothing about where it is.
    ///
    /// The validation is the fix record's own, because a held order is
    /// the same claim with the instant and the position left out — a
    /// heading, a speed, and the pair of fields that say the order was
    /// reduced. `released_by` is the server's sentence naming the
    /// event that will apply it; it is carried through verbatim rather
    /// than parsed, because it states the rule instead of describing
    /// one hull's situation.
    fn parse_staged_order(
        v: &serde_json::Value,
        expected_unit: Option<i64>,
    ) -> Result<StagedOrder, BackendError> {
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos staged-order response: missing or invalid {field}"
            ))
        };
        let unit_id = v["id_unit"].as_i64().ok_or_else(|| malformed("id_unit"))?;
        if let Some(expected) = expected_unit {
            if unit_id != expected {
                return Err(BackendError::Other(format!(
                    "malformed Minos staged-order response: id_unit {unit_id} does not match path {expected}"
                )));
            }
        }
        // The body says it was staged, so a payload that outlives the
        // response that carried it still knows what it is holding.
        if v["staged"].as_bool() != Some(true) {
            return Err(malformed("staged"));
        }
        let heading_deg = v["heading_deg"]
            .as_f64()
            .ok_or_else(|| malformed("heading_deg"))?;
        let speed_kn = v["speed_kn"]
            .as_f64()
            .ok_or_else(|| malformed("speed_kn"))?;
        let clamped = v["clamped"].as_bool().ok_or_else(|| malformed("clamped"))?;
        let requested_speed_kn = match v.get("requested_speed_kn") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(
                value
                    .as_f64()
                    .ok_or_else(|| malformed("requested_speed_kn"))?,
            ),
        };
        let staged_at = v["staged_at"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| malformed("staged_at"))?
            .to_string();
        let released_by = v["released_by"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| malformed("released_by"))?
            .to_string();
        if !heading_deg.is_finite()
            || !(0.0..360.0).contains(&heading_deg)
            || !speed_kn.is_finite()
            || speed_kn < 0.0
            || requested_speed_kn.is_some_and(|requested| !requested.is_finite() || requested < 0.0)
            || clamped != requested_speed_kn.is_some()
            || (clamped && requested_speed_kn.is_some_and(|requested| requested <= speed_kn))
        {
            return Err(BackendError::Other(
                "malformed Minos staged-order response: invalid authoritative values".into(),
            ));
        }
        Ok(StagedOrder {
            unit_id,
            heading_deg,
            speed_kn,
            requested_speed_kn,
            clamped,
            staged_at,
            released_by,
        })
    }

    /// What the exercise is HOLDING, and for whom.
    ///
    /// `GET /games/{id}/staged-orders` — one route with two answers,
    /// and the scope says which was given: `game` for the caller who
    /// runs the exercise (everything it is holding) and `own` for
    /// anybody else (the orders waiting for the hulls THIS CALLER
    /// commands). A commander reads the second to learn that their
    /// order was received and is not being acted on yet, which is the
    /// one thing the 202 answer cannot say on its own once the panel
    /// has been closed.
    pub fn staged_orders(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<StagedOrderList, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/staged-orders"))?;
        Self::parse_staged_orders(&data, game_id)
    }

    /// The held-orders list, parsed. The scope is read as the server's
    /// own word; an unrecognised one is `Unknown` rather than a
    /// refusal, because the list itself is still true and only its
    /// REACH is in doubt.
    fn parse_staged_orders(
        v: &serde_json::Value,
        game_id: i64,
    ) -> Result<StagedOrderList, BackendError> {
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos staged-orders response: missing or invalid {field}"
            ))
        };
        let scope = v["scope"].as_str().ok_or_else(|| malformed("scope"))?;
        let rows = v["items"].as_array().ok_or_else(|| malformed("items"))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(Self::parse_staged_order(row, None)?);
        }
        Ok(StagedOrderList {
            game_id: v["id_game"].as_i64().unwrap_or(game_id),
            scope: StagedOrderScope::from_wire(scope),
            items,
        })
    }

    /// Put a hull where the caller says it is, in a STATIC exercise.
    ///
    /// `PUT /games/{id}/units/{unit_id}/position` takes a latitude and
    /// a longitude and nothing else: no heading, no speed, no time. A
    /// hull that was set is stationary until somebody sets it again, so
    /// there is no course to state, and the instant is the exercise's
    /// clock rather than the caller's — a client that stamped its own
    /// could put a hull anywhere in the timeline.
    ///
    /// The server refuses this (409) unless the exercise's mode sets
    /// its positions. It is the mirror of the order route, and the two
    /// exercises refuse each other's verbs.
    ///
    /// THE ANSWER IS A JUMP RECORD, AND IT IS NOT A `GameFix`.
    /// `GameFix` has no `kind`, so a fix parsed from a jump would
    /// present a stationary hull as a leg — a course due north at
    /// nought knots, which is exactly the reading the server's `kind`
    /// exists to prevent. So the answer is its own type, carrying the
    /// three facts a set position has: which hull, at which instant,
    /// where.
    pub fn set_unit_position(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        latitude: f64,
        longitude: f64,
    ) -> Result<PositionSet, BackendError> {
        let data = self.put(
            token,
            &format!("/games/{game_id}/units/{unit_id}/position"),
            serde_json::json!({ "latitude": latitude, "longitude": longitude }),
        )?;
        Self::parse_position_set(&data, unit_id)
    }

    /// The jump record a set position answers with. The `kind` is
    /// checked because the route only ever writes a jump: a leg here
    /// would mean the hull had been ORDERED somewhere, which is a
    /// different exercise's verb.
    fn parse_position_set(
        v: &serde_json::Value,
        unit_id: i64,
    ) -> Result<PositionSet, BackendError> {
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos position response: missing or invalid {field}"
            ))
        };
        let response_unit = v["id_unit"].as_i64().ok_or_else(|| malformed("id_unit"))?;
        if response_unit != unit_id {
            return Err(BackendError::Other(format!(
                "malformed Minos position response: id_unit {response_unit} does not match path {unit_id}"
            )));
        }
        if v["kind"].as_str() != Some("jump") {
            return Err(malformed("kind"));
        }
        let assumed_time = v["assumed_time"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| malformed("assumed_time"))?
            .to_string();
        let latitude = v["latitude"]
            .as_f64()
            .ok_or_else(|| malformed("latitude"))?;
        let longitude = v["longitude"]
            .as_f64()
            .ok_or_else(|| malformed("longitude"))?;
        if !latitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !longitude.is_finite()
            || !(-180.0..=180.0).contains(&longitude)
        {
            return Err(malformed("latitude/longitude"));
        }
        Ok(PositionSet {
            unit_id: response_unit,
            assumed_time,
            latitude,
            longitude,
        })
    }

    /// Publish ONE FRAME of a drag, and record nothing.
    ///
    /// `POST /games/{id}/units/{unit_id}/position/preview` takes the same
    /// body as the commit and answers with the frame it published. It is
    /// the route a client calls REPEATEDLY while somebody drags: the frame
    /// reaches the other participants' boards and stops there, and a commit
    /// per pointer movement would put a row in the chain for every frame.
    ///
    /// The answer is the server's own echo of the frame, so the caller can
    /// see what the other participants were shown — including the instant
    /// the server stamped it with, which is the one thing a client cannot
    /// compute for itself.
    pub fn preview_unit_position(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        latitude: f64,
        longitude: f64,
    ) -> Result<PositionPreview, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/units/{unit_id}/position/preview"),
            serde_json::json!({ "latitude": latitude, "longitude": longitude }),
        )?;
        Self::parse_position_preview(&data, unit_id)
    }

    /// One frame of a drag, as the server echoed it.
    ///
    /// NOT the commit's `PositionSet`: that one is a recorded jump, and this
    /// one is a pointer's position that the server knows nothing about
    /// until the next frame replaces it. The assumed time is kept because a
    /// client drawing the board interpolates between snapshots on the
    /// assumed clock, and a frame carrying no instant could not be placed
    /// in that sequence.
    fn parse_position_preview(
        v: &serde_json::Value,
        unit_id: i64,
    ) -> Result<PositionPreview, BackendError> {
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos drag-preview response: missing or invalid {field}"
            ))
        };
        let response_unit = v["id_unit"].as_i64().ok_or_else(|| malformed("id_unit"))?;
        if response_unit != unit_id {
            return Err(BackendError::Other(format!(
                "malformed Minos drag-preview response: id_unit {response_unit} does not match path {unit_id}"
            )));
        }
        let latitude = v["latitude"]
            .as_f64()
            .ok_or_else(|| malformed("latitude"))?;
        let longitude = v["longitude"]
            .as_f64()
            .ok_or_else(|| malformed("longitude"))?;
        if !latitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !longitude.is_finite()
            || !(-180.0..=180.0).contains(&longitude)
        {
            return Err(malformed("latitude/longitude"));
        }
        Ok(PositionPreview {
            unit_id: response_unit,
            assumed_time: v["assumed_time"].as_str().unwrap_or_default().to_string(),
            latitude,
            longitude,
        })
    }

    /// Rename a participant's call sign: what the net calls somebody
    /// in THIS exercise.
    ///
    /// `PATCH /games/{id}/participants/{user_id}/call-sign`. It is not
    /// a field on the role change, and the separation is the server's
    /// rather than tidy — a role change CLEARS the seat's readiness,
    /// and a rename must not, because a call sign is what somebody is
    /// called and a readiness is a declaration about the role held.
    ///
    /// The answer is the whole roster, as every roster write is, so
    /// the caller redraws from the server's own seats rather than
    /// from its own guess about the one that changed.
    pub fn set_participant_call_sign(
        &self,
        token: &str,
        game_id: i64,
        user_id: i64,
        call_sign: &str,
    ) -> Result<Vec<Participant>, BackendError> {
        let data = self.patch(
            token,
            &format!("/games/{game_id}/participants/{user_id}/call-sign"),
            serde_json::json!({ "call_sign": call_sign }),
        )?;
        Self::parse_roster(data)
    }

    /// Where the fleet is at one assumed instant (C3): the plot read.
    /// Omit `at` for now (the client does not know scenario now); omit
    /// `from_unit` for a plain position read. Only hulls with a leg at
    /// the instant appear.
    pub fn positions(
        &self,
        token: &str,
        game_id: i64,
        at: Option<&str>,
        from_unit: Option<i64>,
    ) -> Result<PositionList, BackendError> {
        let mut qs = Vec::new();
        if let Some(at) = at {
            qs.push(format!("at={}", Self::enc(at)));
        }
        if let Some(f) = from_unit {
            qs.push(format!("from_unit={f}"));
        }
        let path = if qs.is_empty() {
            format!("/games/{game_id}/positions")
        } else {
            format!("/games/{game_id}/positions?{}", qs.join("&"))
        };
        let data = self.get(token, &path)?;
        let malformed = |field: &str| {
            BackendError::Other(format!(
                "malformed Minos positions response: missing or invalid {field}"
            ))
        };
        let assumed_time = data["assumed_time"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| malformed("assumed_time"))?
            .to_string();
        let rows = data["positions"]
            .as_array()
            .ok_or_else(|| malformed("positions"))?;
        let positions = rows
            .iter()
            .map(|p| {
                Ok(GameHullPos {
                    unit_id: p["id_unit"].as_i64().ok_or_else(|| malformed("id_unit"))?,
                    latitude: p["latitude"]
                        .as_f64()
                        .ok_or_else(|| malformed("latitude"))?,
                    longitude: p["longitude"]
                        .as_f64()
                        .ok_or_else(|| malformed("longitude"))?,
                    heading: p["heading_deg"]
                        .as_f64()
                        .ok_or_else(|| malformed("heading_deg"))?,
                    speed: p["speed_kn"]
                        .as_f64()
                        .ok_or_else(|| malformed("speed_kn"))?,
                    clamped: p["clamped"].as_bool().ok_or_else(|| malformed("clamped"))?,
                    assumed_time: p["assumed_time"]
                        .as_str()
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| malformed("assumed_time"))?
                        .to_string(),
                })
            })
            .collect::<Result<Vec<_>, BackendError>>()?;
        if positions.iter().any(|position| {
            !position.latitude.is_finite()
                || !(-90.0..=90.0).contains(&position.latitude)
                || !position.longitude.is_finite()
                || !(-180.0..=180.0).contains(&position.longitude)
                || !position.heading.is_finite()
                || !(0.0..360.0).contains(&position.heading)
                || !position.speed.is_finite()
                || position.speed < 0.0
        }) {
            return Err(malformed("position values"));
        }
        Ok(PositionList {
            assumed_time,
            positions,
        })
    }

    /// Stop the scenario clock and close the exercise to orders (H2).
    /// Pause appends a zero-rate segment and clears accepting — the
    /// chosen factor is kept for resume, so read that off the answer,
    /// never from memory. There is no clock GET: this write IS the
    /// read, and its answer is the GameClock to display.
    pub fn pause_game(&self, token: &str, game_id: i64) -> Result<GameClock, BackendError> {
        let data = self.post_empty(token, &format!("/games/{game_id}/pause"))?;
        Self::parse_clock(data)
    }

    /// Restart the scenario clock at the chosen rate and reopen the
    /// exercise to orders (H2). Answers the GameClock.
    pub fn resume_game(&self, token: &str, game_id: i64) -> Result<GameClock, BackendError> {
        let data = self.post_empty(token, &format!("/games/{game_id}/resume"))?;
        Self::parse_clock(data)
    }

    /// Change how fast the scenario clock runs (H2, must be > 0 — zero
    /// is not a rate, it is a pause through its own endpoint, leaving
    /// different evidence). Applies at once while running; while held
    /// only the chosen rate is stored. Answers the GameClock.
    pub fn set_time_factor(
        &self,
        token: &str,
        game_id: i64,
        factor: f64,
    ) -> Result<GameClock, BackendError> {
        let data = self.patch(
            token,
            &format!("/games/{game_id}/time-factor"),
            serde_json::json!({ "time_factor": factor }),
        )?;
        Self::parse_clock(data)
    }

    /// The clock answer shared by pause, resume, and factor writes.
    /// `running` comes from the last segment by contract — while held
    /// it disagrees with `time_factor`, and that disagreement IS the
    /// paused state, not a parse problem.
    fn parse_clock(data: serde_json::Value) -> Result<GameClock, BackendError> {
        crate::backend::decode(data)
    }

    /// Send a message into a game (#99): telegram or administrative,
    /// marked TERBUKA/TERBATAS/RAHASIA, broadcast when neither to nor
    /// cc names anyone. The answer is the stored message as the caller
    /// may see it (the real author rides only where entitled).
    ///
    /// **The body is the server's contract, field for field** (probed
    /// 2026-10-21 against the dev API): `kind`, `classification`,
    /// `content` and `id_degree` are all REQUIRED, and everything else
    /// is optional. Two of the optional ones are not decoration:
    ///
    /// - `id_hierarchy_node` — REQUIRED beside `id_assumed_role` when a
    ///   judge sends a telegram ("the role says who is speaking, and
    ///   the node says where from"), and FORBIDDEN without it.
    /// - `id_type` — NOT SENT. The column is an integer foreign key to a
    ///   `message_types` table that has no rows and no route, so every
    ///   value the server accepts on the wire is refused by the key.
    pub fn send_message(
        &self,
        token: &str,
        game_id: i64,
        draft: &MsgDraft,
    ) -> Result<InboxMsg, BackendError> {
        let mut body = serde_json::json!({
            "kind": draft.kind,
            "classification": draft.classification,
            "content": draft.content,
            "id_degree": draft.degree,
        });
        if !draft.to.is_empty() {
            body["to"] = serde_json::Value::Array(
                draft
                    .to
                    .iter()
                    .map(|u| serde_json::Value::from(*u))
                    .collect(),
            );
        }
        if !draft.cc.is_empty() {
            body["cc"] = serde_json::Value::Array(
                draft
                    .cc
                    .iter()
                    .map(|u| serde_json::Value::from(*u))
                    .collect(),
            );
        }
        if let Some(r) = draft.assumed_role {
            body["id_assumed_role"] = serde_json::Value::from(r);
        }
        if let Some(n) = draft.hierarchy_node {
            body["id_hierarchy_node"] = serde_json::Value::from(n);
        }
        if let Some(r) = draft.reply_to {
            body["id_reply_to"] = serde_json::Value::from(r);
        }
        for (k, v) in [
            ("callsign", &draft.callsign),
            ("sending_note", &draft.sending_note),
            ("group_name", &draft.group_name),
            ("per", &draft.per),
            ("registration_number", &draft.registration_number),
        ] {
            if !v.trim().is_empty() {
                body[k] = serde_json::Value::String(v.clone());
            }
        }
        let data = self.post(token, &format!("/games/{game_id}/messages"), body)?;
        Self::parse_inbox(data)
    }

    /// One inbox page (#99): the messages the caller may see, newest
    /// first by server order. Capped at 100 — a busier exercise pages
    /// (later slice), it does not silently truncate.
    pub fn inbox_list(
        &self,
        token: &str,
        game_id: i64,
        kind: Option<&str>,
        only_mine: bool,
    ) -> Result<Vec<InboxMsg>, BackendError> {
        Ok(self
            .inbox_page(token, game_id, kind, only_mine, 1, 100)?
            .messages)
    }

    /// One inbox page (messages ticket): kind + mine narrows ride
    /// along, offset paging binds the UI's prev/next. The leftover
    /// single-100 call above stays for callers with no pager.
    ///
    /// **The server's paging parameters are `page_size` and
    /// `page_number`** (probed 2026-10-21: `limit`/`offset` and
    /// `page`/`size` are silently ignored), the page is 1-BASED, the
    /// default size is 25 and the maximum is 200. The meta block names
    /// are `total_records`, `total_pages`, `page_size`, `current_page`,
    /// `has_next_page`, `has_previous_page`.
    pub fn inbox_page(
        &self,
        token: &str,
        game_id: i64,
        kind: Option<&str>,
        only_mine: bool,
        page: u64,
        size: u64,
    ) -> Result<InboxPage, BackendError> {
        let mut path = format!("/games/{game_id}/messages?page_size={size}&page_number={page}");
        if let Some(k) = kind {
            path += &format!("&kind={}", Self::enc(k));
        }
        if only_mine {
            path += "&only_mine=true";
        }
        let resp = self
            .client
            .get(&format!("{}{}", self.base_url, path))
            .bearer_auth(token)
            .send()?;
        let (data, meta) = unwrap_envelope_page(resp)?;
        let messages = crate::backend::decode::<Vec<InboxMsgWire>>(data)?
            .into_iter()
            .map(InboxMsgWire::into_message)
            .collect();
        let meta: Option<InboxMetaWire> = crate::backend::decode(meta)?;
        let meta = meta.unwrap_or_default();
        Ok(InboxPage {
            messages,
            total_records: meta.total_records.unwrap_or(0),
            total_pages: meta.total_pages.unwrap_or(1),
            current_page: meta.current_page.unwrap_or(page),
            has_next: meta.has_next_page.unwrap_or(false),
            has_prev: meta.has_previous_page.unwrap_or(false),
        })
    }

    /// One message as read back (messages ticket): the same
    /// projection the page renders, for the detail pane.
    pub fn get_message(
        &self,
        token: &str,
        game_id: i64,
        message_id: i64,
    ) -> Result<InboxMsg, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/messages/{message_id}"))?;
        Self::parse_inbox(data)
    }

    /// Delete one message (messages ticket): a sender's withdrawal
    /// clears it for everybody, a recipient's hides their own view —
    /// a broadcast a caller merely saw refuses loudly with the
    /// reason. No edit route exists, so none is modeled.
    ///
    /// **The two branches answer differently** (probed 2026-10-21): the
    /// author's withdrawal answers 200 with the message and a
    /// `sender_deleted_at`, the RECIPIENT's hide answers **404** even
    /// though the tombstone is written, and anybody else answers 403
    /// with "This message was not addressed to you…". So the 404 here is
    /// not a failure to hide — it is the server's way of saying the
    /// message is gone from this caller's view. [`delete_message_view`]
    /// reports that branch instead of an error.
    pub fn delete_message(
        &self,
        token: &str,
        game_id: i64,
        message_id: i64,
    ) -> Result<InboxMsg, BackendError> {
        let data = self.delete(token, &format!("/games/{game_id}/messages/{message_id}"))?;
        Self::parse_inbox(data)
    }

    /// Delete one message and report WHICH branch the server took.
    ///
    /// The three outcomes are different answers to different questions:
    /// the author withdrew it (gone for everybody), a recipient hid it
    /// (gone for this caller alone), and somebody who was neither
    /// refuses with the reason. Collapsing them into one error would
    /// tell the operator "could not delete" after the delete WORKED.
    pub fn delete_message_view(
        &self,
        token: &str,
        game_id: i64,
        message_id: i64,
    ) -> Result<DeleteOutcome, BackendError> {
        match self.delete_message(token, game_id, message_id) {
            Ok(msg) => Ok(DeleteOutcome::Withdrawn(msg)),
            Err(BackendError::Api { status: 404, .. }) => Ok(DeleteOutcome::Hidden),
            Err(e) => Err(e),
        }
    }

    /// The degrees (Derajat) the server accepts, from its own catalogue.
    ///
    /// `id_degree` is a FOREIGN KEY, not an enum: the values are
    /// BIASA (1), SEGERA (2), SANGAT SEGERA (3) and KILAT (4) in the
    /// seed, but the contract says to read them, and an unknown id is a
    /// 400 that names the catalogue ("Read the accepted values from
    /// `/helpers` under `message_degrees`"). Reading them means the
    /// console never hard-codes a number the server may change.
    pub fn message_degrees(&self, token: &str) -> Result<Vec<MsgDegree>, BackendError> {
        let data = self.get(token, "/helpers")?;
        let wire: HelperCatalogueWire = crate::backend::decode(data)?;
        Ok(wire
            .helpers
            .message_degrees
            .into_iter()
            .map(MsgDegreeWire::into_degree)
            .collect())
    }

    /// Closure timeline page (assessment ticket): the merged event
    /// stream with its cursor block. Filters pass through verbatim —
    /// empty means unfiltered; the server owns window parsing (a bad
    /// timestamp is a loud 400 naming the field). Events arrive in
    /// assumed_at → source-rank → id order; the client never re-sorts.
    pub fn timeline_page(
        &self,
        token: &str,
        game_id: i64,
        source: Option<&str>,
        personnel: Option<i64>,
        unit: Option<i64>,
        from_assumed: Option<&str>,
        to_assumed: Option<&str>,
        cursor: Option<&str>,
        limit: u64,
    ) -> Result<TimelinePage, BackendError> {
        let mut path = format!("/games/{game_id}/timeline?limit={limit}");
        if let Some(s) = source {
            path += &format!("&source={}", Self::enc(s));
        }
        if let Some(p) = personnel {
            path += &format!("&personnel={p}");
        }
        if let Some(u) = unit {
            path += &format!("&unit={u}");
        }
        if let Some(f) = from_assumed {
            path += &format!("&from_assumed={}", Self::enc(f));
        }
        if let Some(t) = to_assumed {
            path += &format!("&to_assumed={}", Self::enc(t));
        }
        if let Some(c) = cursor {
            path += &format!("&cursor={}", Self::enc(c));
        }
        let resp = self
            .client
            .get(&format!("{}{}", self.base_url, path))
            .bearer_auth(token)
            .send()?;
        let (data, meta) = unwrap_envelope_page(resp)?;
        Self::parse_timeline_page(data, meta)
    }

    /// One timeline page. Every event carries its id, kind, and scenario
    /// instant; the payload may be absent. A page that says there is more
    /// but offers no cursor is refused, because the load-more control
    /// would otherwise stop without saying why.
    fn parse_timeline_page(
        data: serde_json::Value,
        meta: serde_json::Value,
    ) -> Result<TimelinePage, BackendError> {
        let events: Vec<TimelineEventWire> = crate::backend::decode(data)?;
        let meta: TimelineMetaWire = crate::backend::decode(meta)?;
        if meta.has_more && meta.next_cursor.is_none() {
            return Err(BackendError::Other(
                "malformed Minos timeline page: has_more without a next_cursor".to_string(),
            ));
        }
        Ok(TimelinePage {
            events: events
                .into_iter()
                .map(TimelineEventWire::into_event)
                .collect(),
            next_cursor: meta.next_cursor,
            has_more: meta.has_more,
        })
    }

    /// Closure reviews (assessment ticket): the exercise's documents,
    /// optionally narrowed to one subject or one author. A separate
    /// surface from the timeline by product rule, not by transport.
    pub fn reviews_list(
        &self,
        token: &str,
        game_id: i64,
        personnel: Option<i64>,
        author: Option<i64>,
    ) -> Result<Vec<Review>, BackendError> {
        let mut path = format!("/games/{game_id}/review?page_size=100&page_number=1");
        if let Some(p) = personnel {
            path += &format!("&id_personnel={p}");
        }
        if let Some(a) = author {
            path += &format!("&id_author={a}");
        }
        let data = self.get(token, &path)?;
        Self::parse_reviews(data)
    }

    /// A review list. The same wire as one review, so a row without its
    /// subject or author fails the list instead of dropping out of it.
    fn parse_reviews(data: serde_json::Value) -> Result<Vec<Review>, BackendError> {
        let rows: Vec<ReviewWire> = crate::backend::decode(data)?;
        Ok(rows.into_iter().map(ReviewWire::into_review).collect())
    }

    /// File one review: subject plus free-text body. The author is the
    /// caller (never sent). No phase gate backend-side — the workspace
    /// surface is the Closure home by placement, not by refusal.
    pub fn file_review(
        &self,
        token: &str,
        game_id: i64,
        personnel_id: i64,
        body: &str,
    ) -> Result<Review, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/review"),
            serde_json::json!({ "id_personnel": personnel_id, "body": body }),
        )?;
        Self::parse_review(data)
    }

    /// Revise one review's words (subject is fixed at filing). The
    /// author alone may — anyone else gets an explicit 403, which the
    /// UI surfaces instead of pre-hiding with stale data.
    pub fn revise_review(
        &self,
        token: &str,
        game_id: i64,
        review_id: i64,
        body: &str,
    ) -> Result<Review, BackendError> {
        let data = self.patch(
            token,
            &format!("/games/{game_id}/review/{review_id}"),
            serde_json::json!({ "body": body }),
        )?;
        Self::parse_review(data)
    }

    /// One review answer, filed or revised: the subject and author are
    /// identities, so both are required; the body and the derived flag
    /// may be absent.
    fn parse_review(data: serde_json::Value) -> Result<Review, BackendError> {
        let wire: ReviewWire = crate::backend::decode(data)?;
        Ok(wire.into_review())
    }

    /// Hull pictures manifest (images ticket): which hulls have a
    /// picture and the content version. Manifest-first: the UI checks
    /// this before resolving any URL, so hulls without pictures cost
    /// no request. The version answers staleness without headers.
    pub fn unit_image_manifest(&self, token: &str) -> Result<ImageManifest, BackendError> {
        let data = self.get(token, "/assets/unit-images/manifest")?;
        Self::parse_image_manifest(data)
    }

    /// The manifest read, split from the transport so it is testable
    /// against raw JSON. The ETag, both counts, and every entry's
    /// identity and file facts are required; only the human label and
    /// the published measurements may be absent.
    pub fn parse_image_manifest(data: serde_json::Value) -> Result<ImageManifest, BackendError> {
        // The ETag is Minos' content identity: it covers the missing
        // count and every entry's path, type, size, update time, and
        // published physical measurements. `content_changed_at` is only
        // the newest included content clock and may stay fixed while the
        // set of pictures changes.
        let wire: ImageManifestWire = crate::backend::decode(data)?;
        Ok(wire.into_manifest())
    }

    /// One hull's temporary picture URL (images ticket): presigned,
    /// time-limited, absent when the hull has none. Transient by
    /// contract — resolved at render, cached in session memory only,
    /// never mirrored.
    pub fn hull_image_url(
        &self,
        token: &str,
        unit_id: i64,
    ) -> Result<Option<String>, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}"))?;
        Ok(data["image_url"].as_str().map(|s| s.to_string()))
    }

    /// The game's task organisation (hierarchy ticket): a forest,
    /// highest echelon first, children nested. Staff-gated like the
    /// roster and pieces; the read stays open after execution for
    /// review, while the writes that build it close at `execution`
    /// with the rest of the setup window.
    pub fn game_hierarchy(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<Vec<HierarchyNode>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/hierarchy"))?;
        Self::parse_hierarchy_forest(data)
    }

    /// A whole task organisation. The read and every hierarchy write
    /// answer with this shape — the server re-reads the tree and sends it
    /// rather than echoing the one node that changed, so one parser serves
    /// the read and all the writes. A node without an id is an error:
    /// a silently dropped branch is a tree that lies about its shape.
    fn parse_hierarchy_forest(data: serde_json::Value) -> Result<Vec<HierarchyNode>, BackendError> {
        let rows: Vec<HierarchyNodeWire> = crate::backend::decode(data)?;
        Ok(rows.into_iter().map(HierarchyNodeWire::into_node).collect())
    }

    /// One forest node, children recursive. No echelon id, no commander,
    /// no note — all ordinary absences. Only the node's own id is required.
    fn parse_hierarchy_node(data: serde_json::Value) -> Result<HierarchyNode, BackendError> {
        let wire: HierarchyNodeWire = crate::backend::decode(data)?;
        Ok(wire.into_node())
    }

    /// Closure judgements (assessment ticket): the exercise's marks,
    /// optionally narrowed to one person's debrief read. No fix-list
    /// route exists, so citation travels only inside answers.
    pub fn judgements_list(
        &self,
        token: &str,
        game_id: i64,
        personnel: Option<i64>,
    ) -> Result<Vec<Judgement>, BackendError> {
        let mut path = format!("/games/{game_id}/judgements?page_size=100&page_number=1");
        if let Some(p) = personnel {
            path += &format!("&id_personnel={p}");
        }
        let data = self.get(token, &path)?;
        Self::parse_judgements(data)
    }

    /// A judgement list. Every row needs its id, subject, and judge;
    /// the citation and display text may be absent.
    fn parse_judgements(data: serde_json::Value) -> Result<Vec<Judgement>, BackendError> {
        let rows: Vec<JudgementWire> = crate::backend::decode(data)?;
        Ok(rows
            .into_iter()
            .map(JudgementWire::into_judgement)
            .collect())
    }

    /// Record one judgement: subject plus free-text score. The judge
    /// is the caller (never sent); self-judging and non-judge callers
    /// fail loudly server-side. No id_fix — no public fix-list route
    /// exists to cite from (map fog, minos-side).
    pub fn record_judgement(
        &self,
        token: &str,
        game_id: i64,
        personnel_id: i64,
        score: &str,
    ) -> Result<Judgement, BackendError> {
        let body = serde_json::json!({
            "id_personnel": personnel_id,
            "score": score,
        });
        let data = self.post(token, &format!("/games/{game_id}/judgements"), body)?;
        Self::parse_judgement(data)
    }

    /// One judgement answer: the subject and the judge are identities,
    /// so both are required; a citation and the display text may be absent.
    fn parse_judgement(data: serde_json::Value) -> Result<Judgement, BackendError> {
        let wire: JudgementWire = crate::backend::decode(data)?;
        Ok(wire.into_judgement())
    }

    /// Record the caller's read receipt (#99): addressed messages only
    /// — broadcasts carry no per-recipient receipt, and the server
    /// refuses those loudly. Answers the message with the receipt on.
    pub fn mark_read(
        &self,
        token: &str,
        game_id: i64,
        message_id: i64,
    ) -> Result<InboxMsg, BackendError> {
        let data = self.post_empty(
            token,
            &format!("/games/{game_id}/messages/{message_id}/read"),
        )?;
        Self::parse_inbox(data)
    }

    /// Identities staff may send as (#99): per-game scenario roles.
    /// WHERE A TELEGRAM WOULD COME FROM, AND WHO IT MAY GO TO.
    ///
    /// One route, and the only honest source for the composer's audience: the
    /// roster does not say who holds a command post, and a picker built from
    /// it offers recipients the send refuses. `node` is the task-organisation
    /// node a scenario role speaks FROM — mandatory for staff (the server
    /// reads a staff call as a persona) and refused for a commander, who
    /// speaks from the post they hold.
    ///
    /// Read-only and execution-only: outside execution the server answers 409
    /// with a sentence, which is the answer the surface shows.
    pub fn messages_addressing(
        &self,
        token: &str,
        game_id: i64,
        node: Option<i64>,
    ) -> Result<MsgAddressing, BackendError> {
        let path = match node {
            Some(id) => {
                format!("/games/{game_id}/messages/addressing?id_hierarchy_node={id}")
            }
            None => format!("/games/{game_id}/messages/addressing"),
        };
        let data = self.get(token, &path)?;
        Self::parse_addressing(data)
    }

    /// Parse the addressing answer into its typed wire shape.
    ///
    /// The chain's required copies and the blocked list are required, while
    /// `required_cc` is optional on a co-addressee. A response missing either
    /// required list now fails the read instead of becoming a reachable chain
    /// with no breaks, which is the one answer that must never be invented.
    fn parse_addressing(data: serde_json::Value) -> Result<MsgAddressing, BackendError> {
        crate::backend::decode(data)
    }

    pub fn scenario_roles(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<Vec<ScenarioRole>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/scenario-roles"))?;
        Self::parse_scenario_roles(data)
    }

    /// A role list. A role's id and name are both identities — the id
    /// is sent and the name is shown — so neither defaults away.
    fn parse_scenario_roles(data: serde_json::Value) -> Result<Vec<ScenarioRole>, BackendError> {
        let rows: Vec<ScenarioRoleWire> = crate::backend::decode(data)?;
        Ok(rows.into_iter().map(ScenarioRoleWire::into_role).collect())
    }

    /// Author a scenario role (#99): Game-Master authority, refused
    /// loudly otherwise. Answers the created role.
    pub fn create_scenario_role(
        &self,
        token: &str,
        game_id: i64,
        name: &str,
    ) -> Result<ScenarioRole, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/scenario-roles"),
            serde_json::json!({ "name": name }),
        )?;
        Self::parse_scenario_role(data)
    }

    /// One scenario-role answer, created or read.
    fn parse_scenario_role(data: serde_json::Value) -> Result<ScenarioRole, BackendError> {
        let wire: ScenarioRoleWire = crate::backend::decode(data)?;
        Ok(wire.into_role())
    }

    // -----------------------------------------------------------------------
    // The scenario book.
    //
    // A game has exactly ONE book, and the book IS its ordered scenarios —
    // there is no books table and no cross-game template, so the composer
    // authors a game's own book rather than picking from a catalog.
    //
    /// What the server says about whether this game may leave preparation.
    ///
    /// `GET /games/{id}/readiness` — the same path the two readiness WRITES
    /// use, read rather than declared.
    pub fn game_readiness(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<GameReadinessView, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/readiness"))?;
        crate::backend::decode(data)
    }

    // NOT the same thing as `scenario_roles` above. Those are the identities a
    // message is sent AS; these are the beats the Game Master authors. The
    // two names are one word apart and mean unrelated things, which the
    // backend says at its own router and which is why they are separate types
    // here rather than one `Scenario` with a flag.
    //
    // Steps arrive NESTED inside a scenario and nowhere else: there is no
    // step-list route and no single-step read. Every step write answers with
    // the whole scenario, because the ids are server-assigned and the
    // composer redraws from the answer rather than guessing one.
    // -----------------------------------------------------------------------

    /// The whole book. Answers either as a bare array or wrapped, so both are
    /// accepted rather than betting on the envelope.
    pub fn game_scenarios(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<Vec<GameScenario>, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/scenarios"))?;
        Self::parse_scenarios(data, game_id)
    }

    /// One scenario with its steps.
    pub fn game_scenario(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
    ) -> Result<GameScenario, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/scenarios/{scenario_id}"))?;
        Self::parse_scenario(data, game_id)
    }

    /// Add a scenario to the book's end.
    ///
    /// Append only: the caller does not choose a position, so two organizers
    /// adding at once cannot collide on the ordering index.
    pub fn create_game_scenario(
        &self,
        token: &str,
        game_id: i64,
        title: &str,
        description: &str,
    ) -> Result<GameScenario, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/scenarios"),
            serde_json::json!({ "title": title, "description": description }),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Rename a scenario or edit its description. Absent fields leave alone.
    pub fn update_game_scenario(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<GameScenario, BackendError> {
        let mut body = serde_json::Map::new();
        if let Some(t) = title {
            body.insert("title".into(), serde_json::Value::String(t.into()));
        }
        if let Some(d) = description {
            body.insert("description".into(), serde_json::Value::String(d.into()));
        }
        let data = self.patch(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}"),
            serde_json::Value::Object(body),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Put the book's scenarios in a new order: a whole-list PUT of every
    /// live id, checked server-side as a permutation.
    pub fn reorder_scenarios(
        &self,
        token: &str,
        game_id: i64,
        scenario_ids: &[i64],
    ) -> Result<Vec<GameScenario>, BackendError> {
        let data = self.put(
            token,
            &format!("/games/{game_id}/scenarios/order"),
            serde_json::json!({ "scenario_ids": scenario_ids }),
        )?;
        Self::parse_scenarios(data, game_id)
    }

    /// Add a step to the end of a scenario.
    ///
    /// `window` is both ends or neither; the backend refuses a half-window
    /// and [`hhmm_ok`] refuses one before the request goes out.
    pub fn add_scenario_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        content: &str,
        window: Option<(&str, &str)>,
    ) -> Result<GameScenario, BackendError> {
        let mut body = serde_json::Map::new();
        body.insert("content".into(), serde_json::Value::String(content.into()));
        if let Some((start, end)) = window {
            body.insert("start_hour".into(), serde_json::Value::String(start.into()));
            body.insert("end_hour".into(), serde_json::Value::String(end.into()));
        }
        let data = self.post_created(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps"),
            serde_json::Value::Object(body),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Edit one step. Absent fields leave alone, so CLEARING a window means
    /// sending two empty strings rather than omitting them.
    pub fn update_scenario_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        kind: Option<&str>,
        content: Option<&str>,
        window: Option<Option<(&str, &str)>>,
    ) -> Result<GameScenario, BackendError> {
        let mut body = serde_json::Map::new();
        if let Some(kind) = kind {
            body.insert("kind".into(), serde_json::Value::String(kind.into()));
        }
        if let Some(c) = content {
            body.insert("content".into(), serde_json::Value::String(c.into()));
        }
        if let Some(w) = window {
            match w {
                Some((start, end)) => {
                    body.insert("start_hour".into(), serde_json::Value::String(start.into()));
                    body.insert("end_hour".into(), serde_json::Value::String(end.into()));
                }
                None => {
                    body.insert(
                        "start_hour".into(),
                        serde_json::Value::String(String::new()),
                    );
                    body.insert("end_hour".into(), serde_json::Value::String(String::new()));
                }
            }
        }
        let data = self.patch(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}"),
            serde_json::Value::Object(body),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Take a step out. Answers with the scenario that remains; positions are
    /// NOT renumbered, so a gap in the order is legal and expected.
    pub fn delete_scenario_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<GameScenario, BackendError> {
        let data = self.delete(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}"),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Add a command to a step: one instruction to one audience.
    ///
    /// A `beat` carries NO sub-steps — the server answers 409 — so the
    /// composer refuses a drop on a beat locally with the server's own
    /// sentence rather than sending this and translating a refusal. Answers
    /// with the whole scenario, like every other step-route write.
    pub fn add_game_substep(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        content: &str,
    ) -> Result<GameScenario, BackendError> {
        let data = self.post(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/substeps"),
            serde_json::json!({ "content": content }),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Rewrite one saved command's text. The body carries `content` alone;
    /// the audience has its own route because it is a different write.
    pub fn update_game_substep(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        substep_id: i64,
        content: &str,
    ) -> Result<GameScenario, BackendError> {
        let data = self.patch(
            token,
            &format!(
                "/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/substeps/{substep_id}"
            ),
            serde_json::json!({ "content": content }),
        )?;
        Self::parse_scenario(data, game_id)
    }

    /// Replace a sub-step's whole audience: the exercise's hulls, nothing
    /// else. THE WHOLE LIST, not a delta — an empty list clears it.
    ///
    /// The body is the step-level related route's own shape
    /// (`{related:[{kind:"hull", id}]}`), which is why this takes hulls
    /// alone: a sub-step's command is addressed to hulls, and a node is not
    /// an audience at a command.
    pub fn set_game_substep_related(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        substep_id: i64,
        hulls: &[i64],
    ) -> Result<StepRelated, BackendError> {
        let refs: Vec<serde_json::Value> = hulls
            .iter()
            .map(|id| serde_json::json!({ "kind": "hull", "id": id }))
            .collect();
        let data = self.put(
            token,
            &format!(
                "/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/substeps/{substep_id}/related"
            ),
            serde_json::json!({ "related": refs }),
        )?;
        Self::parse_step_related(data)
    }

    /// A sub-step's audience, resolved — the same shape a step's related read
    /// gives, because the server resolves both through one vocabulary.
    pub fn game_substep_related(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        substep_id: i64,
    ) -> Result<StepRelated, BackendError> {
        let data = self.get(
            token,
            &format!(
                "/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/substeps/{substep_id}/related"
            ),
        )?;
        Self::parse_step_related(data)
    }

    /// Read whether a step may start, and who is holding it back. Readable
    /// in every state — the gate only bites when something starts the step,
    /// but the answer is worth having while it is still answerable, because
    /// that is how the Game Master finds out the node they picked obliges
    /// only a referee.
    pub fn step_readiness(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<StepReadiness, BackendError> {
        let data = self.get(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/readiness"),
        )?;
        Self::parse_step_readiness(data)
    }

    /// Start a step. No body: everything play needs is in the path, and the
    /// instant is stamped from the exercise clock. Answers the run, so no
    /// second call is needed to draw the panel.
    pub fn play_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<GameStepRun, BackendError> {
        self.step_run_command(token, game_id, scenario_id, step_id, "play")
    }

    /// Move past a step without playing it. Allowed while people are
    /// outstanding, and recorded as an override — the marker and the clock
    /// jump land together.
    pub fn skip_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<GameStepRun, BackendError> {
        self.step_run_command(token, game_id, scenario_id, step_id, "skip")
    }

    /// Close a playing step. Nothing about the clock moves — a skip is the
    /// control that jumps it.
    pub fn end_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<GameStepRun, BackendError> {
        self.step_run_command(token, game_id, scenario_id, step_id, "end")
    }

    /// Replay a step: the clock goes back to where it began and the
    /// abandoned attempt is erased — orders, drags, reports, judgements
    /// of that span included. Answers what the operation cost and
    /// changed, not a run: a Game Master who just erased an attempt is
    /// entitled to know how much of one.
    pub fn rewind_step(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<StepRewind, BackendError> {
        let data = self.post_empty(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/rewind"),
        )?;
        Self::parse_step_rewind(data)
    }

    fn step_run_command(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        verb: &str,
    ) -> Result<GameStepRun, BackendError> {
        let data = self.post_empty(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/{verb}"),
        )?;
        Self::parse_step_run(data)
    }

    /// Read a step's related list: the posts it names plus the personnel
    /// those oblige. Readable wherever the book reads.
    pub fn step_related(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<StepRelated, BackendError> {
        let data = self.get(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/related"),
        )?;
        Self::parse_step_related(data)
    }

    /// Replace a step's whole related list: hulls of the exercise and
    /// nodes of its task organisation, nothing else. An empty list is
    /// legal and clears it. Answers the same resolved shape the read
    /// gives, so the editor redraws from what the server resolved rather
    /// than from what it sent. Refusals name the entry (`related[i]`)
    /// before the transaction opens; a post that left the exercise
    /// between read and write is a 409, which is a race nobody caused.
    pub fn set_step_related(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
        related: &[(String, i64)],
    ) -> Result<StepRelated, BackendError> {
        let refs: Vec<serde_json::Value> = related
            .iter()
            .map(|(kind, id)| serde_json::json!({ "kind": kind, "id": id }))
            .collect();
        let data = self.put(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/related"),
            serde_json::json!({ "related": refs }),
        )?;
        Self::parse_step_related(data)
    }

    /// A step's related list, resolved: posts with server-resolved names
    /// plus the personnel they oblige.
    fn parse_step_related(data: serde_json::Value) -> Result<StepRelated, BackendError> {
        let wire: StepRelatedWire = crate::backend::decode(data)?;
        Ok(StepRelated {
            posts: wire.related,
            personnel: wire.personnel,
        })
    }

    /// Declare ready for one step: the participant's own write, and the
    /// route the step's gate waits for. Pressing it twice is one
    /// declaration with a later instant, not an error.
    pub fn declare_step_readiness(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<(), BackendError> {
        self.put_empty(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/readiness"),
        )?;
        Ok(())
    }

    /// Take the caller's own step declaration back. Idempotent: about a
    /// step never declared for, the honest answer is "not declared".
    pub fn withdraw_step_readiness(
        &self,
        token: &str,
        game_id: i64,
        scenario_id: i64,
        step_id: i64,
    ) -> Result<(), BackendError> {
        self.delete(
            token,
            &format!("/games/{game_id}/scenarios/{scenario_id}/steps/{step_id}/readiness"),
        )?;
        Ok(())
    }

    // -- Saved Scenarios: the detached missions START FROM lists --------

    /// The Saved Scenarios: `GET /scenario-missions`.
    ///
    /// A Saved Scenario IS a detached mission on the server — the row is
    /// `scenario_mission` and the operator's word is scenario (`CONTEXT.md`)
    /// — with its steps, their sub-steps, and the hulls those sub-steps
    /// oblige by REGISTER id, no game anywhere.
    ///
    /// Paged like every list: a detached mission is cheap to hold and a
    /// client that stopped at the first page would silently lose the rest.
    pub fn scenario_missions(&self, token: &str) -> Result<Vec<ScenarioMission>, BackendError> {
        self.paged(token, "/scenario-missions")?
            .into_iter()
            .map(Self::parse_mission)
            .collect()
    }

    /// One Saved Scenario, with its steps, sub-steps and audiences.
    pub fn scenario_mission(
        &self,
        token: &str,
        mission_id: i64,
    ) -> Result<ScenarioMission, BackendError> {
        let data = self.get(token, &format!("/scenario-missions/{mission_id}"))?;
        Self::parse_mission(data)
    }

    /// Create a Saved Scenario. `code` is omitted: the server normalises it to
    /// upper case and makes it unique among live missions, and a draft that
    /// has not asked for one must not invent it (§18.6: the code may be
    /// omitted, driven against the live API).
    pub fn create_scenario_mission(
        &self,
        token: &str,
        title: &str,
        description: &str,
    ) -> Result<ScenarioMission, BackendError> {
        let data = self.post(
            token,
            "/scenario-missions",
            serde_json::json!({ "title": title, "description": description }),
        )?;
        Self::parse_mission(data)
    }

    /// Append a step to a Saved Scenario. Append only — the caller does not
    /// choose a position, so two authors adding at once cannot collide on the
    /// ordering index.
    ///
    /// `kind` is sent only when the draft has one: a step created without a
    /// kind takes the server's own default, which is what the console's
    /// composer has always sent.
    pub fn add_mission_step(
        &self,
        token: &str,
        mission_id: i64,
        kind: Option<&str>,
        content: &str,
        window: Option<(&str, &str)>,
    ) -> Result<ScenarioMission, BackendError> {
        let mut body = serde_json::Map::new();
        body.insert("content".into(), serde_json::Value::String(content.into()));
        if let Some(kind) = kind {
            body.insert("kind".into(), serde_json::Value::String(kind.into()));
        }
        if let Some((start, end)) = window {
            body.insert("start_hour".into(), serde_json::Value::String(start.into()));
            body.insert("end_hour".into(), serde_json::Value::String(end.into()));
        }
        let data = self.post(
            token,
            &format!("/scenario-missions/{mission_id}/steps"),
            serde_json::Value::Object(body),
        )?;
        Self::parse_mission(data)
    }

    /// Append a command to a step of a Saved Scenario. A `beat` refuses this
    /// with a 409, so the composer refuses it locally first.
    pub fn add_mission_substep(
        &self,
        token: &str,
        mission_id: i64,
        step_id: i64,
        content: &str,
    ) -> Result<ScenarioMission, BackendError> {
        let data = self.post(
            token,
            &format!("/scenario-missions/{mission_id}/steps/{step_id}/substeps"),
            serde_json::json!({ "content": content }),
        )?;
        Self::parse_mission(data)
    }

    /// Replace a command's audience in a Saved Scenario: REGISTER hull ids
    /// under `units`, which is the template ladder's own shape — the game
    /// ladder's is `related:[{kind:"hull", id}]`, and the two are not
    /// interchangeable (§11).
    pub fn set_mission_substep_related(
        &self,
        token: &str,
        mission_id: i64,
        step_id: i64,
        substep_id: i64,
        units: &[i64],
    ) -> Result<Vec<RelatedHull>, BackendError> {
        let data = self.put(
            token,
            &format!(
                "/scenario-missions/{mission_id}/steps/{step_id}/substeps/{substep_id}/related"
            ),
            serde_json::json!({ "units": units }),
        )?;
        Self::parse_related_hulls(data)
    }

    /// Remove a step from a Saved Scenario. Positions are not renumbered, so a
    /// gap in the order is legal and expected — the same rule the game's book
    /// follows.
    pub fn delete_mission_step(
        &self,
        token: &str,
        mission_id: i64,
        step_id: i64,
    ) -> Result<ScenarioMission, BackendError> {
        let data = self.delete(
            token,
            &format!("/scenario-missions/{mission_id}/steps/{step_id}"),
        )?;
        Self::parse_mission(data)
    }

    /// A command's audience in a Saved Scenario, as register hulls.
    pub fn mission_substep_related(
        &self,
        token: &str,
        mission_id: i64,
        step_id: i64,
        substep_id: i64,
    ) -> Result<Vec<RelatedHull>, BackendError> {
        let data = self.get(
            token,
            &format!(
                "/scenario-missions/{mission_id}/steps/{step_id}/substeps/{substep_id}/related"
            ),
        )?;
        Self::parse_related_hulls(data)
    }

    /// One Saved Scenario, steps nested.
    ///
    /// A mission without an id is a decode error rather than a dropped row,
    /// for the reason a scenario without one is: the draft either seeds from
    /// THIS mission or it does not exist, and a silently skipped row leaves
    /// the operator looking at an empty list with nothing on screen to explain
    /// it.
    ///
    /// STEPS ARE ORDERED BY `position`, and their sub-steps with them. The
    /// array's own order is not a promise, and the number the operator reads
    /// (`01`, `02`) is the position — a list drawn in array order could number
    /// the same book two ways.
    fn parse_mission(data: serde_json::Value) -> Result<ScenarioMission, BackendError> {
        let wire: ScenarioMissionWire = crate::backend::decode(data)?;
        Ok(wire.into_mission())
    }

    /// A `related` list of hulls, as the template ladder states it:
    /// `{id_unit, unit_name, hull_number}` — REGISTER ids.
    fn parse_related_hulls(data: serde_json::Value) -> Result<Vec<RelatedHull>, BackendError> {
        let wire: RelatedListWire = crate::backend::decode(data)?;
        Ok(wire.related)
    }

    /// Where the exercise is, and what the caller is being asked to
    /// declare: the participant's only door onto the plan. `current`
    /// is the step in play (absent between steps); `asking` is the
    /// first unreached step that asks THIS caller (absent when none
    /// does). Counts are numbers, not names — a commander learns
    /// whether they hold the step up, not the opposing force.
    pub fn game_current_step(
        &self,
        token: &str,
        game_id: i64,
    ) -> Result<CurrentStepView, BackendError> {
        let data = self.get(token, &format!("/games/{game_id}/current-step"))?;
        Self::parse_current_step(data)
    }

    /// The `current-step` answer, parsed. Absent halves stay absent —
    /// a missing `asking` means no step asks this caller, never an
    /// empty step to render.
    fn parse_current_step(data: serde_json::Value) -> Result<CurrentStepView, BackendError> {
        let wire: CurrentStepViewWire = crate::backend::decode(data)?;
        Ok(wire.into_view())
    }

    /// One step run, as the control answers it.
    fn parse_step_run(data: serde_json::Value) -> Result<GameStepRun, BackendError> {
        crate::backend::decode(data)
    }

    /// A rewind's answer: what it cost and changed, flat so the client
    /// renders one sentence from it.
    fn parse_step_rewind(data: serde_json::Value) -> Result<StepRewind, BackendError> {
        crate::backend::decode(data)
    }

    /// B4's answer: whether the step may start, and who holds it back.
    fn parse_step_readiness(data: serde_json::Value) -> Result<StepReadiness, BackendError> {
        crate::backend::decode(data)
    }

    /// The book, from either envelope shape.
    fn parse_scenarios(
        data: serde_json::Value,
        game_id: i64,
    ) -> Result<Vec<GameScenario>, BackendError> {
        let wire: ScenarioBookWire = crate::backend::decode(data)?;
        Ok(wire
            .into_rows()
            .into_iter()
            .map(|scenario| scenario.into_scenario(game_id))
            .collect())
    }

    /// One scenario, steps nested.
    ///
    /// A scenario without an id is a decode error rather than a dropped row:
    /// the composer's whole job is editing THIS scenario, and silently
    /// omitting it would leave the author looking at an empty list with no
    /// idea why.
    fn parse_scenario(
        data: serde_json::Value,
        fallback_game: i64,
    ) -> Result<GameScenario, BackendError> {
        let wire: GameScenarioWire = crate::backend::decode(data)?;
        Ok(wire.into_scenario(fallback_game))
    }

    /// One message as the inbox draws it (#99).
    ///
    /// `sender` is the assumed identity where one was claimed, else the real
    /// author where entitled, else unknown. The server omits what the caller
    /// may not see, so the fallback is part of the wire conversion.
    fn parse_inbox(data: serde_json::Value) -> Result<InboxMsg, BackendError> {
        let wire: InboxMsgWire = crate::backend::decode(data)?;
        Ok(wire.into_message())
    }

    /// One placement row of the setup view.
    fn parse_placements(
        data: serde_json::Value,
    ) -> Result<PlacementList, BackendError> {
        crate::backend::decode(data)
    }

    /// The join/readiness answer pair: the game entered plus the
    /// caller's own row. A missing game or participant is a decode
    /// error, never an empty default the UI could mistake for a room.
    fn parse_join(data: serde_json::Value) -> Result<JoinResult, BackendError> {
        let wire: JoinResultWire = crate::backend::decode(data)?;
        Ok(wire.into_result())
    }
}

#[derive(serde::Deserialize)]
struct MeWire {
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct BackendUserStatusWire {
    id: Option<i64>,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct BackendUserWire {
    id: i64,
    #[serde(default)]
    username: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    nrp: String,
    #[serde(default)]
    pangkat: String,
    #[serde(default)]
    satuan: String,
    #[serde(default)]
    jabatan: String,
    #[serde(default)]
    status: Option<BackendUserStatusWire>,
}

impl BackendUserWire {
    fn into_user(self) -> BackendUser {
        let (status_id, status_name) = match self.status {
            Some(status) => (status.id, status.name),
            None => (None, String::new()),
        };
        BackendUser {
            id: self.id,
            username: self.username,
            name: self.name,
            nrp: self.nrp,
            pangkat: self.pangkat,
            satuan: self.satuan,
            jabatan: self.jabatan,
            status_id,
            status_name,
        }
    }
}

/// Backend user row for the session-users panel (live-read, no mirror).
/// Carries the personnel identity fields the picker shows — rank, unit,
/// position — so same-named accounts stay distinguishable, plus the
/// account status lookup row.
#[derive(Debug, Clone, PartialEq)]
pub struct BackendUser {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub nrp: String,
    pub pangkat: String,
    pub satuan: String,
    pub jabatan: String,
    pub status_id: Option<i64>,
    pub status_name: String,
}

impl BackendUser {
    /// What to send as `call_sign` when seating this account.
    ///
    /// The roster write requires it and the directory is the only
    /// identity the picker holds, so the username is the honest
    /// default: stable, unique, and already what the seed scripts
    /// send (`name.upper()[:16]`). Upper-cased and bounded to 16
    /// characters to match that convention; falls back to the
    /// display name, then to `USER-<id>`, so it never sends empty.
    pub fn seat_call_sign(&self) -> String {
        let base = if !self.username.trim().is_empty() {
            self.username.trim().to_string()
        } else if !self.name.trim().is_empty() {
            self.name.trim().to_string()
        } else {
            return format!("USER-{}", self.id);
        };
        let upper = base.to_uppercase();
        let clipped: String = upper.chars().take(16).collect();
        if clipped.trim().is_empty() {
            format!("USER-{}", self.id)
        } else {
            clipped
        }
    }
}

#[derive(serde::Deserialize)]
struct GameRowWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl GameRowWire {
    fn into_row(self) -> GameRow {
        GameRow {
            id: self.id,
            name: self.name,
            state: self.state,
            mode: self.mode,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// Game summary row for the session-users game picker.
#[derive(Debug, Clone, PartialEq)]
pub struct GameRow {
    pub id: i64,
    pub name: String,
    pub state: String,
    /// The exercise's mode, as the server states it.
    ///
    /// The mode changes what the console may offer, so a list of exercises
    /// that threw it away left the operator unable to tell a scenario
    /// exercise from a maneuver one before holding it.
    pub mode: String,
    /// When the game was made, as the server stamps it. The landing's `WHEN`
    /// column reads this and nothing else: the sheet's `ORIGIN` column has no
    /// API backing and is dropped (erratum 11), so provenance is a backend
    /// field request rather than a client guess from names.
    pub created_at: String,
    pub updated_at: String,
}

/// A game's planned window: two clocks, each with a start and an end.
///
/// Incomplete is a real state and not a parse failure. The backend supplies
/// NO default for either end — the window is the Game Master's declaration of
/// when the exercise finishes — so a draft holding a start and no end is legal
/// all the way to the transition, which is where the gate refuses it. Four
/// independent options rather than two pairs is what lets an unfinished window
/// be written without pretending the finished half is whole.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct TimeWindow {
    /// Real-world window, RFC3339 as Minos speaks it.
    pub actual_start: Option<String>,
    pub actual_end: Option<String>,
    /// Exercise clock. RFC3339 too, but only its TIME is meaningful; the date
    /// is a fixed base because nothing compares the two clocks.
    pub assumed_start: Option<String>,
    pub assumed_end: Option<String>,
}

impl TimeWindow {
    /// Whether the window says nothing at all. The edit form's "leave alone":
    /// six blank fields must not become a write that blanks a window somebody
    /// else authored.
    pub fn is_empty(&self) -> bool {
        self.actual_start.is_none()
            && self.actual_end.is_none()
            && self.assumed_start.is_none()
            && self.assumed_end.is_none()
    }
}

/// How much ceremony an exercise carries, which is a different question from
/// how fast its clock runs. Two values on the wire, and the second one buys
/// exactly one thing: the readiness declaration is waived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePace {
    Standard,
    Fast,
}

impl GamePace {
    /// Whether every non-judge participant must declare readiness before the
    /// exercise may start. The one condition `fast` waives, and the only thing
    /// this flag is allowed to switch off — the window, the pieces, the
    /// placements and the fighters all still apply under it.
    pub fn requires_readiness_declaration(self) -> bool {
        match self {
            GamePace::Standard => true,
            GamePace::Fast => false,
        }
    }

    /// The wire spelling. Read back by [`GamePace::parse`], so the two
    /// directions are one table rather than a match each way that can drift.
    pub fn wire(self) -> &'static str {
        match self {
            GamePace::Standard => "standard",
            GamePace::Fast => "fast",
        }
    }

    /// A pace off the wire, or `None` for a value this build has not heard of.
    /// `None` is not a third pace — see [`GameDetail::pace`].
    pub fn parse(s: &str) -> Option<GamePace> {
        match s {
            "standard" => Some(GamePace::Standard),
            "fast" => Some(GamePace::Fast),
            _ => None,
        }
    }
}

/// The body `POST /games` takes, from the draft the wizard states.
///
/// A PURE function, and that is the point: the wire shape of a create is a
/// contract, and a contract that only exists inside a function that also
/// does the HTTP is a contract with no test.
///
/// Three rules, each from the server's own schema:
///
/// - `name` and `mode` are always sent: they are the two required fields.
/// - A blank optional is OMITTED, never sent empty. The server treats an
///   empty string as "clear this field", and a create that cleared fields
///   nobody had set would be saying something false.
/// - The window goes one key at a time. A window is two clocks, and a clock
///   with one end is a state the server accepts on its own — so a half
///   window is written as a half window, and the gate, not this body, is
///   where it is refused.
pub fn new_game_body(req: &NewGame) -> serde_json::Value {
    let mut body = serde_json::json!({ "name": req.name, "mode": req.mode });
    for (k, v) in [
        ("description", &req.description),
        ("purpose", &req.purpose),
        ("target", &req.target),
        ("area", &req.area),
        ("map_tag", &req.map_tag),
    ] {
        if !v.trim().is_empty() {
            body[k] = serde_json::Value::String(v.to_string());
        }
    }
    // The pace, when the operator chose one: absent leaves the server's
    // own default alone, which is the honest reading of "not stated".
    if let Some(pace) = req.pace {
        body["pace"] = serde_json::Value::String(pace.wire().to_string());
    }
    // The ceiling is a RANK NUMBER (erratum 7): the server takes `40`, not the
    // hierarchy row's id, so it is sent as it is held.
    if let Some(rank) = req.max_echelon_rank {
        body["max_echelon_rank"] = serde_json::json!(rank);
    }
    // The factor rides beside the ends it produced, because a create is one
    // statement of the time base: the two real ends and the ratio that made
    // the assumed ones.
    if let Some(factor) = req.time_factor {
        body["time_factor"] = serde_json::json!(factor);
    }
    for (k, v) in [
        ("actual_start", &req.window.actual_start),
        ("actual_end", &req.window.actual_end),
        ("assumed_start", &req.window.assumed_start),
        ("assumed_end", &req.window.assumed_end),
    ] {
        if let Some(v) = v {
            body[k] = serde_json::Value::String(v.clone());
        }
    }
    body
}

/// A new exercise, as the create form states it.
///
/// The mirror of [`GameUpdate`] with the two fields the server requires made
/// plain: `name` and `mode`. Everything else is optional, and an empty
/// optional is OMITTED rather than sent as an empty string — the server
/// treats an empty string as "clear this field", and a create that cleared
/// fields that were never set would be a create that said something false.
///
/// The window is here for the same reason it is on the update: the gate
/// refuses an exercise whose window is incomplete, and the create is one of
/// the two routes that can write it.
#[derive(Debug, Clone, Default)]
pub struct NewGame {
    pub name: String,
    pub mode: String,
    pub description: String,
    pub purpose: String,
    pub target: String,
    pub area: String,
    pub map_tag: String,
    /// Absent leaves the server's own pace alone.
    pub pace: Option<GamePace>,
    /// The planned window, both clocks.
    pub window: TimeWindow,
    /// `max_echelon_rank` — THE RANK NUMBER, e.g. `40`, not a hierarchy id
    /// (erratum 7: driven against the live API). Absent means the server's own
    /// ceiling, which is every level.
    pub max_echelon_rank: Option<i64>,
    /// The assumed-to-real ratio. Absent leaves the server's own, and the
    /// create accepts it beside the ends the client derived from it (§4.1).
    pub time_factor: Option<f64>,
}

/// Partial game edit: the six text fields the create form owns, plus pace
/// and the planned window. None means leave alone (absent on the wire, never
/// null).
#[derive(Debug, Clone, Default)]
pub struct GameUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub purpose: Option<String>,
    pub target: Option<String>,
    pub area: Option<String>,
    pub map_tag: Option<String>,
    /// Absent leaves the pace alone. An operator who never touched the combo
    /// has not chosen a pace, and defaulting one here would silently re-pace
    /// a game every time somebody renamed it.
    pub pace: Option<GamePace>,
    pub window: TimeWindow,
}

/// One game's authoritative projection (H1): the detail read the held
/// game's local stage derives from. `state` is one of planning,
/// preparation, execution, closure; `mode` is maneuver, scenario or
/// static, fixed at creation.
/// The anchor + factor (H2) ride along: Minos stamps both on the
/// execution transition, so a client selecting mid-exercise learns
/// what the clock started from without ever being able to move it.
#[derive(Debug, Clone, PartialEq)]
pub struct GameDetail {
    pub id: i64,
    pub name: String,
    pub mode: String,
    pub state: String,
    /// The Game Master's prose. Sent to EVERYONE entitled to the game, so
    /// unlike `area` there is no withholding rule and an empty string
    /// unambiguously means "not written".
    pub description: String,
    pub purpose: String,
    pub target: String,
    /// Absent means unset OR withheld — the server omits both with the same
    /// shape, so the client cannot tell them apart from the response alone.
    /// `GameDetail::area_is_withheld` gives the honest reading.
    pub area: Option<String>,
    pub map_tag: Option<String>,
    /// Written to be displayed above the map during planning and preparation.
    /// Never withheld; hidden at execution by a rule the CLIENT applies, from
    /// the state it already has. Absent means unset.
    pub overlay_text: Option<String>,
    /// The planned window, both clocks. Incomplete is the ordinary state of a
    /// draft, and it is the reason the execution transition is refused, so it
    /// is carried as read rather than filled in with a default nobody chose.
    pub window: TimeWindow,
    /// The exercise's pace, off the wire.
    ///
    /// `None` is an UNRECOGNISED value, and it means the ceremony applies. An
    /// unknown value is not a pace at all, so there is nothing to infer from
    /// it. What decides the direction is the cost of being wrong. Reading it
    /// as `fast` waives the readiness declaration on the strength of a version
    /// skew, and an exercise that starts while half the exercise side is still
    /// reading the brief is not a mistake you can undo. A gate that turns out
    /// to be inconvenient is only inconvenient.
    pub pace: Option<GamePace>,
    pub time_factor: f64,
    /// The highest echelon rank this game's task organisation may hold. A
    /// RANK NUMBER — `40`, not a hierarchy id (erratum 7, driven against the
    /// live API: the create takes the number) — so a client compares numbers
    /// rather than resolving a level and comparing ids.
    ///
    /// `None` means the server sent none, which is "no ceiling", not "rank
    /// zero": a reopened draft reads it here and a blank one picks it in
    /// stage 03.
    pub max_echelon_rank: Option<i64>,
    /// What personnel type to enter the room. Null until the game
    /// enters preparation — a planning game has no room to enter —
    /// and sent to every entitled caller, participants included,
    /// because withholding it from the group that must use it would
    /// make the feature impossible.
    pub room_key: Option<String>,
}

/// The detail body as Minos publishes it. The window is flattened because
/// its four clocks sit beside the game's other fields, not in a nested object.
#[derive(serde::Deserialize)]
struct GameDetailWire {
    id: i64,
    name: String,
    mode: String,
    state: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    area: String,
    #[serde(default)]
    map_tag: String,
    #[serde(default)]
    overlay_text: String,
    #[serde(flatten)]
    window: TimeWindow,
    #[serde(default)]
    pace: Option<String>,
    #[serde(default)]
    time_factor: f64,
    max_echelon_rank: Option<i64>,
    room_key: Option<String>,
}

impl GameDetailWire {
    fn into_detail(self) -> GameDetail {
        GameDetail {
            id: self.id,
            name: self.name,
            mode: self.mode,
            state: self.state,
            description: self.description,
            purpose: self.purpose,
            target: self.target,
            area: nonempty(self.area),
            map_tag: nonempty(self.map_tag),
            overlay_text: nonempty(self.overlay_text),
            window: self.window,
            pace: self.pace.as_deref().and_then(GamePace::parse),
            time_factor: self.time_factor,
            max_echelon_rank: self.max_echelon_rank,
            room_key: self.room_key,
        }
    }
}

fn nonempty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

impl GameDetail {
    /// Whether an absent `area` means WITHHELD rather than unset.
    ///
    /// The two are the same shape on the wire, so this is a question about
    /// WHO IS ASKING rather than about the payload: a Game Master is never
    /// withheld, so for them absence means unset; a participant receives the
    /// area only from execution onward, so before that its absence IS the
    /// withholding.
    ///
    /// `(is_game_master, state)` rather than a bool because both halves are
    /// needed and computing them at each call site is how the two get mixed
    /// up — reading `state == "execution"` alone would show "withheld" to the
    /// Game Master, who is simply looking at an exercise with no area yet.
    pub fn area_is_withheld(&self, is_game_master: bool) -> bool {
        self.area.is_none() && !is_game_master && self.state != "execution"
    }
}

/// One hull's starting position on the map (C2): a Minos placement row.
/// No unit name by contract — the pieces list owns names.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GamePlacement {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    pub latitude: f64,
    pub longitude: f64,
}

/// The setup view of an exercise's map (C2): placements plus the
/// gate's placement arithmetic, straight from the server.
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct PlacementList {
    pub placements: Vec<GamePlacement>,
    pub placed: usize,
    pub unplaced: i64,
    pub ready: bool,
}

/// The join answer's game half: the room entered.
#[derive(serde::Deserialize)]
struct JoinGameWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
}

/// The join answer's participant half: the caller's own seat. The seat
/// and its role are identities, so both ids are required; the display
/// strings and readiness flags may be absent. The call sign arrives
/// under either spelling, and `call_sign` wins when both appear.
#[derive(serde::Deserialize)]
struct JoinParticipantWire {
    id_user: i64,
    #[serde(default)]
    user_name: String,
    #[serde(default)]
    call_sign: Option<String>,
    #[serde(default)]
    callsign: Option<String>,
    id_game_role: i64,
    #[serde(default)]
    role_name: String,
    #[serde(default)]
    is_judge_side: bool,
    #[serde(default)]
    is_ready: bool,
}

#[derive(serde::Deserialize)]
struct JoinResultWire {
    game: JoinGameWire,
    participant: JoinParticipantWire,
    /// The caller's own pieces (empty, never null by contract): the
    /// only order authority a participant who can never read the staff
    /// unit list will ever see.
    #[serde(default)]
    commanded_units: Vec<GameUnit>,
}

impl JoinResultWire {
    fn into_result(self) -> JoinResult {
        JoinResult {
            game_id: self.game.id,
            game_name: self.game.name,
            game_state: self.game.state,
            user_id: self.participant.id_user,
            user_name: self.participant.user_name,
            call_sign: self
                .participant
                .call_sign
                .or(self.participant.callsign)
                .unwrap_or_default(),
            role_id: self.participant.id_game_role,
            role_name: self.participant.role_name,
            judge: self.participant.is_judge_side,
            ready: self.participant.is_ready,
            commanded_units: self.commanded_units,
        }
    }
}

/// The join/readiness answer pair (C2): the game entered plus the
/// caller's own participant row plus the hulls they may steer.
/// Both write paths (join, readiness) answer through the same
/// writer, so both carry all three.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinResult {
    pub game_id: i64,
    pub game_name: String,
    pub game_state: String,
    pub user_id: i64,
    pub user_name: String,
    /// The seat's call sign, as the roster writes it. Empty is an ordinary
    /// answer: a seat that never had one set reads as its user name.
    pub call_sign: String,
    pub role_id: i64,
    pub role_name: String,
    pub judge: bool,
    pub ready: bool,
    /// The caller's own pieces only — never the force. The order
    /// authority for callers who cannot read the staff unit list.
    pub commanded_units: Vec<GameUnit>,
}

#[derive(serde::Deserialize)]
struct TimelineEventWire {
    id: String,
    #[serde(rename = "type")]
    etype: String,
    assumed_at: String,
    #[serde(default)]
    data: serde_json::Value,
}

impl TimelineEventWire {
    fn into_event(self) -> TimelineEvent {
        TimelineEvent {
            id: self.id,
            etype: self.etype,
            assumed_at: self.assumed_at,
            data: self.data,
        }
    }
}

#[derive(serde::Deserialize)]
struct TimelineMetaWire {
    has_more: bool,
    next_cursor: Option<String>,
}

/// One Closure timeline event: id `<source>:<row>`, the type
/// discriminator, its scenario instant, and the source-specific
/// payload (transition move, clock change, order + fix proof,
/// message, judgement). Payload fields read at render; unknown
/// shapes render their type + instant, never fail the page.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineEvent {
    pub id: String,
    pub etype: String,
    pub assumed_at: String,
    pub data: serde_json::Value,
}

#[derive(serde::Deserialize)]
struct UnitImageEntryWire {
    asset_kind: String,
    id_unit: i64,
    #[serde(default)]
    name: String,
    hull_number: Option<String>,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    // Intrinsic dimensions ride the manifest so the renderer can size
    // the asset before its bytes arrive. Validation policy belongs to
    // the renderer, not to transport parsing.
    width_px: Option<u32>,
    height_px: Option<u32>,
    // Physical measurements are part of the manifest contract when
    // Minos publishes them; absence stays `None`, never zero.
    loa_m: Option<f64>,
    beam_m: Option<f64>,
}

impl UnitImageEntryWire {
    fn into_entry(self) -> UnitImageEntry {
        UnitImageEntry {
            asset_kind: self.asset_kind,
            unit_id: self.id_unit,
            name: self.name,
            hull_number: self.hull_number,
            file_name: self.file_name,
            content_type: self.content_type,
            size_bytes: self.size_bytes,
            width_px: self.width_px,
            height_px: self.height_px,
            loa_m: self.loa_m,
            beam_m: self.beam_m,
        }
    }
}

#[derive(serde::Deserialize)]
struct ImageManifestWire {
    etag: String,
    entry_count: usize,
    units_without_image_count: i64,
    entries: Vec<UnitImageEntryWire>,
}

impl ImageManifestWire {
    fn into_manifest(self) -> ImageManifest {
        ImageManifest {
            version: self.etag,
            entry_count: self.entry_count,
            units_without_image: self.units_without_image_count,
            entries: self
                .entries
                .into_iter()
                .map(UnitImageEntryWire::into_entry)
                .collect(),
        }
    }
}

/// One hull picture in the manifest (images ticket): identity for
/// humans and program, file location inside the bundle. The manifest
/// decides WHETHER a hull has a picture; the bytes always travel
/// through the hull's own temporary URL, never the mirror.
///
/// `width_px`/`height_px` are the intrinsic image dimensions Minos
/// measured when it validated the upload. `loa_m`/`beam_m` are the
/// optional physical measurements for the true-scale map renderer.
/// `None` means the backend did not publish the value — not that it is
/// zero.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnitImageEntry {
    /// Stable contract discriminator. The current manifest speaks
    /// `unit_image`; an unknown future kind is preserved here and
    /// rejected by the map layer, never guessed into a picture.
    pub asset_kind: String,
    pub unit_id: i64,
    pub name: String,
    pub hull_number: Option<String>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub width_px: Option<u32>,
    pub height_px: Option<u32>,
    /// Physical dimensions published with the manifest entry, when the
    /// active Minos specification carries them. These are the map's
    /// true-scale inputs; image pixel dimensions are not a substitute.
    pub loa_m: Option<f64>,
    pub beam_m: Option<f64>,
}

/// The image manifest with its version block (images ticket):
/// `version` is Minos' ETag, the content identity used for cache
/// invalidation — NOT the per-unit presigned URL, which expires and is
/// never compared for change. `units_without_image` counts live hulls
/// still awaiting a picture, so the client can report coverage without
/// a second request.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImageManifest {
    pub version: String,
    pub entry_count: usize,
    pub units_without_image: i64,
    pub entries: Vec<UnitImageEntry>,
}

#[derive(serde::Deserialize)]
struct HierarchyNodeWire {
    id: i64,
    id_unit_hierarchy: Option<i64>,
    #[serde(default)]
    echelon_name: String,
    #[serde(default)]
    echelon_rank: i64,
    parent_id: Option<i64>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    note: String,
    id_commander: Option<i64>,
    #[serde(default)]
    children: Vec<HierarchyNodeWire>,
}

impl HierarchyNodeWire {
    fn into_node(self) -> HierarchyNode {
        HierarchyNode {
            id: self.id,
            unit_hierarchy_id: self.id_unit_hierarchy,
            echelon_name: self.echelon_name,
            echelon_rank: self.echelon_rank,
            parent_id: self.parent_id,
            name: self.name,
            icon: self.icon,
            note: self.note,
            commander_id: self.id_commander,
            children: self
                .children
                .into_iter()
                .map(HierarchyNodeWire::into_node)
                .collect(),
        }
    }
}

/// One node of a game's task organisation (hierarchy ticket): the
/// tree the command centre draws, as a forest — a game may hold
/// several trees. Children always an array, rank orders the levels.
#[derive(Debug, Clone, PartialEq)]
pub struct HierarchyNode {
    pub id: i64,
    /// The ECHELON this node sits at: an id into the vocabulary
    /// [`MinosMaster::echelon_levels`] reads, which is what a create
    /// names. Kept apart from `echelon_name`, which an operator may
    /// rename, so a node can be re-created at its level without
    /// matching on a spelling.
    pub unit_hierarchy_id: Option<i64>,
    pub echelon_name: String,
    pub echelon_rank: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub icon: String,
    pub note: String,
    /// The participant appointed to command this node, when one is. The tree
    /// read carries it; the shell needs it so a crew screen can show the task
    /// group under the person who commands it.
    pub commander_id: Option<i64>,
    pub children: Vec<HierarchyNode>,
}

/// A person reference on an assessment row: the subject, the author, or
/// the judge. The id is the identity; the name may be absent.
#[derive(serde::Deserialize)]
struct PersonRefWire {
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct ReviewWire {
    id: i64,
    personnel: PersonRefWire,
    author: PersonRefWire,
    #[serde(default)]
    body: String,
    #[serde(default)]
    revised: bool,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl ReviewWire {
    fn into_review(self) -> Review {
        Review {
            id: self.id,
            personnel_id: self.personnel.id,
            personnel_name: self.personnel.name,
            author_id: self.author.id,
            author_name: self.author.name,
            body: self.body,
            revised: self.revised,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(serde::Deserialize)]
struct JudgementActionWire {
    unit_name: Option<String>,
}

#[derive(serde::Deserialize)]
struct JudgementWire {
    id: i64,
    personnel: PersonRefWire,
    judge: PersonRefWire,
    #[serde(default)]
    assumed_at: String,
    #[serde(default)]
    score: String,
    #[serde(default)]
    created_at: String,
    action: Option<JudgementActionWire>,
}

impl JudgementWire {
    fn into_judgement(self) -> Judgement {
        Judgement {
            id: self.id,
            personnel_id: self.personnel.id,
            personnel_name: self.personnel.name,
            judge_id: self.judge.id,
            judge_name: self.judge.name,
            cited_unit: self.action.and_then(|action| action.unit_name),
            assumed_at: self.assumed_at,
            score: self.score,
            created_at: self.created_at,
        }
    }
}

/// One review as read back (assessment ticket): who it is about,
/// who filed it, the body, and the derived revised flag. The author
/// alone may revise; nobody may delete — neither is modeled beyond
/// what the contract offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub id: i64,
    pub personnel_id: i64,
    pub personnel_name: String,
    pub author_id: i64,
    pub author_name: String,
    pub body: String,
    pub revised: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// One judgement as read back (assessment ticket): who it is
/// about, who recorded it, the free-text score, and the cited order
/// when the judge cited one. Append-only by contract — no update or
/// delete exists, so none is modeled.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub id: i64,
    pub personnel_id: i64,
    pub personnel_name: String,
    pub judge_id: i64,
    pub judge_name: String,
    pub cited_unit: Option<String>,
    pub assumed_at: String,
    pub score: String,
    pub created_at: String,
}

/// One timeline page with its cursor block: `next_cursor` absent on
/// the last page; `has_more` binds the load-more control.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelinePage {
    pub events: Vec<TimelineEvent>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

/// One leg of a hull's track, as the API reports it (C3): the fix the
/// order closed at — where the hull HAD reached when the order landed,
/// derived from the previous leg and elapsed assumed time. The client
/// sends heading + speed only; position and time are the server's.
/// `requested_speed` is present only when the order was clamped.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameFix {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    pub assumed_time: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(rename = "heading_deg")]
    pub heading: f64,
    #[serde(rename = "speed_kn")]
    pub speed: f64,
    #[serde(rename = "requested_speed_kn")]
    pub requested_speed: Option<f64>,
    pub clamped: bool,
    /// Audit metadata emitted by MinOS' Go DTO but not required by the
    /// older OpenAPI schema. Keep it when present; never use it to fill a
    /// required movement field.
    pub created_at: Option<String>,
    pub created_by: Option<i64>,
}

/// What an order's answer was, and the two answers are not
/// interchangeable.
///
/// An order in a `maneuver` exercise is applied at once and the server
/// answers 201 with the fix it closed at. An order in a `scenario`
/// exercise is HELD until a step that relates the hull is played, and
/// the server answers 202 with the held order — a heading and a speed
/// and no position and no instant, because neither is known until the
/// order is released. The client must be able to say which it got: a
/// held order is not a fix, and drawing it as one would put a hull on
/// the plot that has not moved.
#[derive(Debug, Clone, PartialEq)]
pub enum OrderOutcome {
    /// The order was applied; the hull is on a new leg.
    Applied(GameFix),
    /// The order was accepted and is waiting for a step to release it.
    Staged(StagedOrder),
}

/// One HELD order, as the server publishes it.
///
/// It carries what the hull WILL do when the order is released, which
/// is not always what the caller asked for: the speed is clamped
/// against the hull's published maximum at the moment the order is
/// held, so a commander learns at once that their slider sat one notch
/// high rather than when the step is played.
///
/// `staged_at` is WALL TIME, not an instant on the exercise's clock —
/// a held order has none, which is the whole of the matter. A client
/// must never treat it as the time the hull turns.
#[derive(Debug, Clone, PartialEq)]
pub struct StagedOrder {
    pub unit_id: i64,
    pub heading_deg: f64,
    pub speed_kn: f64,
    /// Present only when the order had to be reduced.
    pub requested_speed_kn: Option<f64>,
    pub clamped: bool,
    pub staged_at: String,
    /// The server's sentence naming the event that will apply the
    /// order. Carried through verbatim rather than parsed: it states
    /// the rule rather than describing one hull's situation.
    pub released_by: String,
}

/// Which question the held-orders list answered.
///
/// The server publishes ONE list with two reaches, and the scope says
/// which was given: everything the exercise holds for the caller who
/// runs it, and the orders waiting for the caller's own hulls for
/// anybody else. Inferring the reach from the list's length would be a
/// guess, so the server states it and the client keeps the word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedOrderScope {
    /// The caller runs the exercise: the list is everything it holds.
    Game,
    /// The caller commands hulls: the list is the orders waiting for
    /// them.
    Own,
    /// A reach this client does not know. The list is still true; only
    /// its reach is in doubt.
    Unknown,
}

impl StagedOrderScope {
    /// The Minos wire value. An unrecognised one reads as `Unknown`,
    /// never as a guess: a list of somebody else's orders read as
    /// one's own would be a reach the caller does not have.
    pub fn from_wire(s: &str) -> Self {
        match s {
            "game" => StagedOrderScope::Game,
            "own" => StagedOrderScope::Own,
            _ => StagedOrderScope::Unknown,
        }
    }
}

/// What an exercise is holding, and for whom.
#[derive(Debug, Clone, PartialEq)]
pub struct StagedOrderList {
    pub game_id: i64,
    pub scope: StagedOrderScope,
    pub items: Vec<StagedOrder>,
}

/// A hull's position, set by hand, in a static exercise.
///
/// ITS OWN TYPE AND NOT A `GameFix`, because the server's answer to a
/// set position is a JUMP and `GameFix` cannot say so: it has no
/// `kind`, so a fix parsed from a jump would present a stationary hull
/// as a leg — a course due north at nought knots. A jump carries no
/// course and no speed at all, so the three facts it has are the ones
/// kept here.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionSet {
    pub unit_id: i64,
    pub assumed_time: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// One FRAME of a drag, as the server echoed it.
///
/// NOT the commit's `PositionSet`. That one is a recorded jump — a fact
/// about where a hull IS; this one is where a pointer is, which the server
/// knows nothing about until the next frame replaces it. Modelling a frame
/// as a position would invite a client to store it beside the
/// authoritative ones.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionPreview {
    pub unit_id: i64,
    pub assumed_time: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// One hull's computed position at the answered instant (C3): the leg
/// in force, so a client draws the arrow without a second call.
/// Measure fields (`from_unit` queries) are a later slice.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameHullPos {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(rename = "heading_deg")]
    pub heading: f64,
    #[serde(rename = "speed_kn")]
    pub speed: f64,
    /// Position clamp is separate from order-response speed clamping.
    pub clamped: bool,
    pub assumed_time: String,
}

/// Every hull's position at one assumed instant (C3): the command
/// centre's plot. The instant is echoed back — with `at` omitted the
/// client did not know what now was. Hulls with no leg at the instant
/// are absent, never zeroed: no position before the origin exists.
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct PositionList {
    pub assumed_time: String,
    pub positions: Vec<GameHullPos>,
}

/// A game-position sample normalized across the REST plot and the
/// WebSocket publication. The REST contract always carries heading and
/// speed; the socket contract may omit either one, so both remain
/// optional here rather than being invented as zero.
#[derive(Debug, Clone, PartialEq)]
pub struct GamePositionUpdate {
    pub game_id: i64,
    pub assumed_time: String,
    pub positions: Vec<GamePositionFix>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GamePositionFix {
    pub unit_id: i64,
    pub latitude: f64,
    pub longitude: f64,
    pub heading_deg: Option<f64>,
    pub speed_kn: Option<f64>,
    pub assumed_time: String,
}

impl GamePositionUpdate {
    pub fn from_plot(game_id: i64, plot: PositionList) -> Self {
        let PositionList {
            assumed_time,
            positions: rows,
        } = plot;
        let positions = rows
            .into_iter()
            .map(|p| GamePositionFix {
                unit_id: p.unit_id,
                latitude: p.latitude,
                longitude: p.longitude,
                heading_deg: Some(p.heading),
                speed_kn: Some(p.speed),
                assumed_time: p.assumed_time,
            })
            .collect();
        Self {
            game_id,
            assumed_time,
            positions,
        }
    }

    pub fn from_fix(game_id: i64, fix: GameFix) -> Self {
        Self {
            game_id,
            assumed_time: fix.assumed_time.clone(),
            positions: vec![GamePositionFix {
                unit_id: fix.unit_id,
                latitude: fix.latitude,
                longitude: fix.longitude,
                heading_deg: Some(fix.heading),
                speed_kn: Some(fix.speed),
                assumed_time: fix.assumed_time,
            }],
        }
    }
}

/// The game identity is part of a position publication, not an
/// incidental envelope field. Keeping it here prevents a late result
/// from an old exercise entering the current Registry.
#[derive(Debug, Clone, PartialEq)]
pub struct GameOrderEvent {
    pub game_id: i64,
    pub fix: GameFix,
}

/// One entry in an exercise's rate history (H2): the factor in force
/// since `effective_from`, and why (`pause`, `resume`, `gm` …). Oldest
/// first — the order the assumed-time integral requires.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameClockSegment {
    pub factor: f64,
    pub effective_from: String,
    pub source: String,
}

/// An exercise's scenario clock (H2): the Game Master's chosen rate,
/// whether the clock advances, whether orders apply, and the instant
/// this response was built for. `time_factor` vs `running` vs
/// `accepting_actions` are three separate truths by contract: the
/// slider position, the last segment's rate, and the order gate — a
/// blackout runs with orders closed, and a pause holds the chosen
/// rate for resume. Never recompute assumed-now client-side: the
/// integral needs every segment plus the anchor, which is three
/// chances to disagree about what time it is in the exercise.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameClock {
    pub state: String,
    pub actual_start: Option<String>,
    pub assumed_start: Option<String>,
    pub assumed_now: Option<String>,
    pub time_factor: f64,
    pub accepting_actions: bool,
    pub running: bool,
    pub segments: Vec<GameClockSegment>,
}

/// One addressee with their own receipt state (#99).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct MsgRecipient {
    #[serde(rename = "id_user")]
    pub user_id: i64,
    /// `to` or `cc`.
    #[serde(default)]
    pub kind: String,
    /// When this addressee first read it. `None` until the receipt is
    /// taken — and a broadcast has NO receipts at all, because the
    /// server refuses a receipt for a message nobody was addressed by.
    pub read_at: Option<String>,
    /// This addressee hid the message (the delete-for-me branch).
    #[serde(default)]
    pub deleted: bool,
    /// When they hid it.
    pub deleted_at: Option<String>,
}

/// The marking block on a message.
#[derive(Debug, Default, serde::Deserialize)]
struct ClassificationWire {
    #[serde(default)]
    code: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    border_color: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct SenderIdentityWire {
    id: Option<i64>,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct InboxSenderWire {
    assumed_role: Option<SenderIdentityWire>,
    author: Option<SenderIdentityWire>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct InboxDegreeWire {
    id: Option<i64>,
    #[serde(default)]
    name: String,
}

/// One message as the wire publishes it.
#[derive(serde::Deserialize)]
struct InboxMsgWire {
    id: i64,
    id_game: Option<i64>,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    classification: ClassificationWire,
    #[serde(default)]
    sender: InboxSenderWire,
    #[serde(default)]
    broadcast: bool,
    #[serde(default)]
    content: String,
    #[serde(default)]
    callsign: String,
    #[serde(default)]
    sending_note: String,
    #[serde(default)]
    group_name: String,
    #[serde(default)]
    per: String,
    #[serde(default)]
    registration_number: String,
    degree: Option<InboxDegreeWire>,
    id_reply_to: Option<i64>,
    #[serde(default)]
    assumed_at: String,
    #[serde(default)]
    created_at: String,
    sender_deleted_at: Option<String>,
    #[serde(default)]
    recipients: Vec<MsgRecipient>,
}

impl InboxMsgWire {
    fn into_message(self) -> InboxMsg {
        let assumed_role_id = self.sender.assumed_role.as_ref().and_then(|who| who.id);
        let assumed_name = self
            .sender
            .assumed_role
            .as_ref()
            .map(|who| who.name.trim())
            .filter(|name| !name.is_empty());
        let author_name = self
            .sender
            .author
            .as_ref()
            .map(|who| who.name.trim())
            .filter(|name| !name.is_empty());
        let sender = assumed_name
            .or(author_name)
            .unwrap_or("unknown sender")
            .to_string();
        InboxMsg {
            id: self.id,
            game_id: self.id_game.unwrap_or(0),
            kind: self.kind,
            class_code: self.classification.code,
            class_label: self.classification.label,
            border_color: self.classification.border_color,
            sender,
            assumed_role_id,
            author_id: self.sender.author.as_ref().and_then(|who| who.id),
            author_name: self
                .sender
                .author
                .as_ref()
                .map(|who| who.name.clone())
                .filter(|name| !name.trim().is_empty()),
            broadcast: self.broadcast,
            content: self.content,
            callsign: self.callsign,
            sending_note: self.sending_note,
            group_name: self.group_name,
            per: self.per,
            registration_number: self.registration_number,
            degree_id: self.degree.as_ref().and_then(|degree| degree.id),
            degree_name: self.degree.map(|degree| degree.name).unwrap_or_default(),
            reply_to: self.id_reply_to,
            assumed_at: self.assumed_at,
            created_at: self.created_at,
            sender_deleted_at: self.sender_deleted_at,
            recipients: self.recipients,
        }
    }
}

/// The materialized page counts, when the server sends them.
#[derive(Debug, Default, serde::Deserialize)]
struct InboxMetaWire {
    total_records: Option<u64>,
    total_pages: Option<u64>,
    current_page: Option<u64>,
    has_next_page: Option<bool>,
    has_previous_page: Option<bool>,
}

/// One inbox message as the client draws it (#99).
///
/// **Every field the server publishes is kept.** The console drew four
/// of them and threw the rest away, which is how the classification
/// (the server's own border colour included) never reached the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxMsg {
    pub id: i64,
    pub game_id: i64,
    /// `telegram` or `administrative` — the server's closed set.
    pub kind: String,
    /// The marking's machine code: TERBUKA, TERBATAS or RAHASIA.
    pub class_code: String,
    /// The marking's printed name ("Terbuka", "Rahasia", …).
    pub class_label: String,
    /// The colour the SERVER says this marking's border is. Parsed on
    /// purpose and NOT used to draw: the console's palette is owned by
    /// `view`, and a server hex would bypass it (and every pixel
    /// assertion with it). The console maps the CODE to its own ink.
    pub border_color: String,
    /// The identity the server showed: an assumed role's name where one
    /// was claimed, else the real author's name, else unknown.
    pub sender: String,
    /// The assumed role's id, when the sender spoke as one.
    pub assumed_role_id: Option<i64>,
    /// The real author's id — present only where the caller is entitled
    /// to see it (the author, the Game Master and the Judges).
    pub author_id: Option<i64>,
    /// The real author's name, on the same entitlement.
    pub author_name: Option<String>,
    /// No `to` and no `cc`: the message went to the whole exercise.
    pub broadcast: bool,
    pub content: String,
    pub callsign: String,
    /// The author's own note about the dispatch.
    pub sending_note: String,
    /// The unit or group the message speaks for.
    pub group_name: String,
    /// The "per" line — who it is for.
    pub per: String,
    pub registration_number: String,
    /// The degree's id and name (BIASA, SEGERA, …).
    pub degree_id: Option<i64>,
    pub degree_name: String,
    /// The message this one answers. Only an administrative message can
    /// be answered; the server refuses the link on a telegram.
    pub reply_to: Option<i64>,
    /// The scenario instant the message was written at.
    pub assumed_at: String,
    /// When the message was written (the server's authoritative
    /// timestamp).
    pub created_at: String,
    /// Set when the author withdrew the message.
    pub sender_deleted_at: Option<String>,
    pub recipients: Vec<MsgRecipient>,
}

/// What a delete did, when the server takes more than one branch.
///
/// The author withdraws a message for everybody; a recipient hides it
/// for themselves alone; anybody else is refused. The server answers
/// 200, 404 and 403 for those three, and the 404 still wrote the
/// tombstone — so the branch has to be named, or a successful hide
/// reads as a failure.
#[derive(Debug, Clone, PartialEq)]
pub enum DeleteOutcome {
    /// The author's withdrawal: the message is gone for everybody.
    Withdrawn(InboxMsg),
    /// The recipient's hide: gone from this caller's view alone.
    Hidden,
}

/// One inbox page with its navigation block (messages ticket): the
/// server's offset paging, so the UI binds prev/next instead of a
/// silent first-100. Totals verify the thread, never re-sliced here.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxPage {
    pub messages: Vec<InboxMsg>,
    pub total_records: u64,
    pub total_pages: u64,
    pub current_page: u64,
    pub has_next: bool,
    pub has_prev: bool,
}

/// A message being composed (#99): every send parameter. Empty
/// strings and empty audiences are omitted on the wire (no audience
/// is what makes a broadcast); `msg_type` stays None until the
/// vocabulary exists.
#[derive(Debug, Clone, Default)]
pub struct MsgDraft {
    pub kind: String,
    pub classification: String,
    pub content: String,
    pub to: Vec<i64>,
    pub cc: Vec<i64>,
    /// The scenario role the sender speaks AS. Required for a judge's
    /// telegram, refused for anybody else's, and legal only for a role
    /// this game issued.
    pub assumed_role: Option<i64>,
    /// The task-organisation node the sender speaks FROM. Required
    /// beside an assumed role ("the role says who is speaking, and the
    /// node says where from") and refused without one.
    pub hierarchy_node: Option<i64>,
    /// The administrative message this one answers.
    pub reply_to: Option<i64>,
    /// The degree (Derajat) — a foreign key into the server's
    /// catalogue, read from `/helpers` rather than guessed.
    pub degree: i64,
    pub callsign: String,
    pub sending_note: String,
    pub group_name: String,
    pub per: String,
    pub registration_number: String,
}

/// One degree (Derajat) the server accepts (#99).
#[derive(Debug, Clone, PartialEq)]
pub struct MsgDegree {
    pub id: i64,
    /// The catalogue's own name: BIASA, SEGERA, SANGAT SEGERA, KILAT.
    pub name: String,
    /// The printed label: Biasa, Segera, …
    pub label: String,
}

#[derive(serde::Deserialize)]
struct HelperCatalogueWire {
    helpers: HelperGroupsWire,
}

#[derive(serde::Deserialize)]
struct HelperGroupsWire {
    #[serde(default)]
    message_degrees: Vec<MsgDegreeWire>,
}

#[derive(serde::Deserialize)]
struct MsgDegreeWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id_name: String,
}

impl MsgDegreeWire {
    fn into_degree(self) -> MsgDegree {
        MsgDegree {
            id: self.id,
            name: self.name,
            label: self.id_name,
        }
    }
}

#[derive(serde::Deserialize)]
struct ScenarioRoleWire {
    id: i64,
    name: String,
}

impl ScenarioRoleWire {
    fn into_role(self) -> ScenarioRole {
        ScenarioRole {
            id: self.id,
            name: self.name,
        }
    }
}

/// One scenario-role identity staff may send as (#99).
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRole {
    pub id: i64,
    pub name: String,
}

/// One command post: a task-organisation node, or a hull placed at one.
///
/// **The kind is not decoration.** Nodes and hulls number from 1
/// independently, so `node 12` and `hull 12` are different posts and an id
/// alone names neither. The server publishes the pair for exactly that
/// reason (`internal/dto/game_addressing.go`).
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct MsgPost {
    /// `node` or `hull`.
    pub kind: String,
    pub id: i64,
    pub name: String,
}

/// One person a message may be addressed to, with the posts the chain
/// obliges the sender to copy.
///
/// `required_cc` is empty for somebody adjacent to the sender, and absent on
/// a co-addressee — the same shape carries both, which is the server's own
/// decision (`GameAddressee`).
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct MsgAddressee {
    #[serde(rename = "id_user")]
    pub user_id: i64,
    /// What the net calls them in THIS exercise. The identity a picker
    /// shows: two people may share a name, and only one answers to it.
    pub call_sign: String,
    /// The post they hold. A person without one can be reached by no
    /// Telegram at all — the server refuses the send in as many words —
    /// so an absent post is a reason not to offer them.
    pub post: Option<MsgPost>,
    /// The posts between the sender's origin and this person, outermost of
    /// each leg first. Their commanders are the CCs the send must carry.
    #[serde(default)]
    pub required_cc: Vec<MsgAddressee>,
}

/// One post the chain cannot reach, and why.
///
/// Returned rather than dropped, because a recipient who is simply absent
/// from a picker is indistinguishable from one who does not exist, and the
/// reason always names the thing to fix.
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct MsgBlockedPost {
    pub post: Option<MsgPost>,
    /// `uncommanded`, `detached`, `no-common-ancestor`, `unknown-post`.
    pub reason: String,
    /// The same fact as a sentence, because a client that only has the code
    /// still has to be able to tell somebody what to do about it.
    pub detail: String,
}

/// Where a caller's Telegram would come from, and who it may go to: the
/// answer to `GET /games/{id}/messages/addressing`.
///
/// **One read, shared with the send on the server** — the picker and the
/// refusal walk the same traversal, so a picker cannot offer somebody the
/// send then refuses. The console therefore builds its audience from THIS
/// and never from the roster.
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
pub struct MsgAddressing {
    /// The post the message speaks from. `None` only when the read was
    /// refused, and a refusal carries its sentence elsewhere.
    pub origin: Option<MsgPost>,
    pub addressees: Vec<MsgAddressee>,
    pub blocked: Vec<MsgBlockedPost>,
}

/// One role row, as both role answers name it. `is_judge_side` stays
/// optional: absence means the answer does not say, never exercise-side.
#[derive(serde::Deserialize)]
struct GameRoleWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id_name: String,
    #[serde(default)]
    is_judge_side: Option<bool>,
}

impl GameRoleWire {
    fn into_role(self) -> GameRole {
        GameRole {
            id: self.id,
            name: self.name,
            id_name: self.id_name,
            judge: self.is_judge_side,
        }
    }
}

/// The role book is a bare array on some answers and an object holding
/// `game_roles` or `data` on others. Both decode; an object holding
/// neither is an error rather than an empty vocabulary.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum GameRoleBookWire {
    Bare(Vec<GameRoleWire>),
    Wrapped(GameRoleBookEnvelopeWire),
}

#[derive(serde::Deserialize)]
struct GameRoleBookEnvelopeWire {
    game_roles: Option<Vec<GameRoleWire>>,
    data: Option<Vec<GameRoleWire>>,
}

impl GameRoleBookWire {
    fn into_roles(self) -> Result<Vec<GameRole>, BackendError> {
        let rows = match self {
            Self::Bare(rows) => rows,
            Self::Wrapped(envelope) => envelope.game_roles.or(envelope.data).ok_or_else(|| {
                BackendError::Other(
                    "game-role answer without a `game_roles` or `data` list".to_string(),
                )
            })?,
        };
        Ok(rows.into_iter().map(GameRoleWire::into_role).collect())
    }
}

/// One game-scoped seating role: the id the roster writes validate
/// against, with both names for display. `judge` rides along when the
/// server publishes it; the helpers mirror stays the authority on the
/// flag, so absence here never reads as exercise-side on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct GameRole {
    pub id: i64,
    pub name: String,
    pub id_name: String,
    pub judge: Option<bool>,
}

/// The book is a bare array on some answers and an object holding
/// `scenarios` on others. Both decode; neither silently drops malformed rows.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum ScenarioBookWire {
    Bare(Vec<GameScenarioWire>),
    Wrapped { scenarios: Vec<GameScenarioWire> },
}

impl ScenarioBookWire {
    fn into_rows(self) -> Vec<GameScenarioWire> {
        match self {
            ScenarioBookWire::Bare(rows) => rows,
            ScenarioBookWire::Wrapped { scenarios } => scenarios,
        }
    }
}

/// One scenario as the wire publishes it, with steps nested.
#[derive(serde::Deserialize)]
struct GameScenarioWire {
    id: i64,
    id_game: Option<i64>,
    #[serde(default)]
    position: i64,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    steps: Vec<GameScenarioStepWire>,
}

impl GameScenarioWire {
    fn into_scenario(self, fallback_game: i64) -> GameScenario {
        GameScenario {
            id: self.id,
            game_id: self.id_game.unwrap_or(fallback_game),
            position: self.position,
            title: self.title,
            description: self.description,
            steps: self
                .steps
                .into_iter()
                .map(|step| step.into_step(self.id))
                .collect(),
        }
    }
}

/// One nested step as the wire publishes it. `scenario_id` comes from the
/// parent when converting, because the child does not carry it.
#[derive(serde::Deserialize)]
struct GameScenarioStepWire {
    id: i64,
    #[serde(default)]
    position: i64,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    content: String,
    start_hour: Option<String>,
    end_hour: Option<String>,
    #[serde(default)]
    substeps: Vec<GameScenarioSubstepWire>,
}

impl GameScenarioStepWire {
    fn into_step(self, scenario_id: i64) -> GameScenarioStep {
        GameScenarioStep {
            id: self.id,
            scenario_id,
            position: self.position,
            kind: self.kind,
            content: self.content,
            start_hour: nonempty_opt(self.start_hour),
            end_hour: nonempty_opt(self.end_hour),
            substeps: self
                .substeps
                .into_iter()
                .map(GameScenarioSubstepWire::into_substep)
                .collect(),
        }
    }
}

/// One command nested inside a step.
#[derive(serde::Deserialize)]
struct GameScenarioSubstepWire {
    id: i64,
    #[serde(default)]
    position: i64,
    #[serde(default)]
    content: String,
}

impl GameScenarioSubstepWire {
    fn into_substep(self) -> GameScenarioSubstep {
        GameScenarioSubstep {
            id: self.id,
            position: self.position,
            content: self.content,
        }
    }
}

fn nonempty_opt(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

/// One scenario: a titled beat in a game's book, with ordered steps.
///
/// A game has exactly one book and the book is its ordered scenarios. There
/// is no cross-game catalog and no template, which is why the composer
/// authors rather than selects.
#[derive(Debug, Clone, PartialEq)]
pub struct GameScenario {
    pub id: i64,
    pub game_id: i64,
    /// Zero-based index in the book. Gaps are legal after a delete.
    pub position: i64,
    /// Required by the backend; may not be blank.
    pub title: String,
    /// May be empty — a plan is authored while it is being written.
    pub description: String,
    /// Nested, and the ONLY place steps arrive: there is no step-list route.
    pub steps: Vec<GameScenarioStep>,
}

/// One step: the free text that says what must happen, plus an optional
/// window on the exercise's assumed clock.
///
/// THERE IS NO TITLE. The backend decided the content *is* the label, so a
/// client that shows a separate title field is inventing a field the
/// contract does not have.
#[derive(Debug, Clone, PartialEq)]
pub struct GameScenarioStep {
    pub id: i64,
    pub scenario_id: i64,
    /// Zero-based within the scenario. Gaps are legal after a delete.
    pub position: i64,
    /// `orders`, `beat`, … — the kind the composer shows as the row's stamp,
    /// and the one that decides whether a command may be posted on the step at
    /// all (a `beat` answers 409 to one). Empty when the server stated none.
    pub kind: String,
    /// May be empty, deliberately: a step whose text is still to come is a
    /// legitimate authoring state, not an error.
    pub content: String,
    /// The window as authored, `HHMM`, four digits. Both ends or neither.
    pub start_hour: Option<String>,
    pub end_hour: Option<String>,
    /// The step's commands, nested like the steps themselves: there is no
    /// sub-step list route. Each one's AUDIENCE is a separate read
    /// ([`MinosMaster::game_substep_related`]) — the nested shape carries the
    /// instruction and not the hulls it obliges.
    pub substeps: Vec<GameScenarioSubstep>,
}

/// One command inside a step of a game's book: one instruction to one
/// audience.
///
/// The audience is NOT here. A game's command carries its hulls on its own
/// related route (`GET .../substeps/{id}/related`), and the nested read gives
/// `{id, position, content}` alone — so a caller that wants the audience asks
/// for it, and one that only draws the row does not pay for it.
#[derive(Debug, Clone, PartialEq)]
pub struct GameScenarioSubstep {
    pub id: i64,
    pub position: i64,
    pub content: String,
}

/// One step run: what happened to one step in one attempt, on the assumed
/// clock. The record rather than a state: `state` says playing, played or
/// skipped, `epoch` says which attempt, and `assumed_end` exists only for
/// a played step — a skip carries the single decision instant elsewhere.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameStepRun {
    pub id: i64,
    #[serde(default, rename = "id_scenario")]
    pub scenario_id: i64,
    #[serde(default, rename = "id_step")]
    pub step_id: i64,
    #[serde(default)]
    pub epoch: i64,
    #[serde(default)]
    pub state: String,
    pub assumed_start: Option<String>,
    pub assumed_end: Option<String>,
    /// How many related personnel had not declared when the step started
    /// or was skipped — the skip's record pairs it with the override.
    #[serde(default)]
    pub outstanding_at_start: i64,
    #[serde(default)]
    pub overrode_readiness: bool,
}

/// One person a step obliges, with the two facts a screen needs to explain
/// them: whether they have declared, and whether they are asked at all. A
/// judge-side name on the resolution is never waited for: showing them as
/// "not ready" would send the Game Master to chase a referee.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct StepReadinessPerson {
    #[serde(rename = "id_user")]
    pub user_id: i64,
    #[serde(default)]
    pub call_sign: String,
    #[serde(default, rename = "is_ready")]
    pub ready: bool,
    #[serde(default)]
    pub asked: bool,
}

/// B4's answer: whether a step may start, and who is holding it back. The
/// counts are both the screen and the sentence: `required` and `ready` are
/// what a progress line draws, `outstanding` what the refusal reports, and
/// `reason` the same sentence the refusal uses — a screen showing one
/// wording and a refusal using another would be two rules.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct StepReadiness {
    pub may_start: bool,
    #[serde(default)]
    pub reason: String,
    pub related: i64,
    pub required: i64,
    pub ready: i64,
    pub outstanding: i64,
    pub excluded: i64,
    #[serde(default)]
    pub personnel: Vec<StepReadinessPerson>,
}

/// A rewind's answer: what the erased attempt cost, table by table, plus
/// which attempt was abandoned and which one the replay writes in.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct StepRewind {
    #[serde(rename = "step")]
    pub step_id: i64,
    #[serde(rename = "run")]
    pub run_id: i64,
    #[serde(default)]
    pub abandoned_attempt: i64,
    #[serde(default)]
    pub attempt: i64,
    #[serde(default)]
    pub erased_orders: i64,
    #[serde(default)]
    pub erased_reports: i64,
    #[serde(default)]
    pub erased_telegrams: i64,
    #[serde(default)]
    pub erased_judgements: i64,
    #[serde(default)]
    pub erased_steps: i64,
}

/// One related post as the read renders it: the ref plus the name the
/// spine knows it by — a client rendering "related to 12" would have to
/// hold the whole task organisation to say what 12 is.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct RelatedPost {
    #[serde(default)]
    pub kind: String,
    pub id: i64,
    #[serde(default)]
    pub name: String,
}

/// One person a step's related list resolves to, and the call sign to
/// hail them by. `via` names the ref that brought them in — the node
/// the author picked, not a hull two levels down they never mentioned.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct RelatedPerson {
    #[serde(rename = "id_user")]
    pub user_id: i64,
    #[serde(default)]
    pub call_sign: String,
}

/// The two lists a related read answers with.
#[derive(serde::Deserialize)]
struct StepRelatedWire {
    #[serde(default)]
    related: Vec<RelatedPost>,
    #[serde(default)]
    personnel: Vec<RelatedPerson>,
}

/// A step's related list, resolved: the posts it names plus the
/// personnel those oblige. The same shape answers the read and the
/// write, so the editor redraws from what the server resolved rather
/// than from what it sent.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRelated {
    pub posts: Vec<RelatedPost>,
    pub personnel: Vec<RelatedPerson>,
}

/// One post reference on a `current-step` command.
#[derive(serde::Deserialize)]
struct CurrentStepViaWire {
    #[serde(default)]
    kind: String,
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct CurrentStepScenarioWire {
    id: i64,
    #[serde(default)]
    title: String,
}

impl CurrentStepScenarioWire {
    fn into_scenario(self) -> CurrentStepScenario {
        CurrentStepScenario {
            id: self.id,
            title: self.title,
        }
    }
}

#[derive(serde::Deserialize)]
struct CurrentStepSubstepWire {
    id: i64,
    #[serde(default)]
    content: String,
    via: CurrentStepViaWire,
}

impl CurrentStepSubstepWire {
    fn into_substep(self) -> CurrentStepSubstep {
        CurrentStepSubstep {
            id: self.id,
            content: self.content,
            via_kind: self.via.kind,
            via_id: self.via.id,
            via_name: self.via.name,
        }
    }
}

#[derive(serde::Deserialize)]
struct CurrentStepStepWire {
    id: i64,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    content: String,
    window_end_at: Option<String>,
    #[serde(default)]
    substeps: Vec<CurrentStepSubstepWire>,
}

impl CurrentStepStepWire {
    fn into_step(self) -> CurrentStepStep {
        CurrentStepStep {
            id: self.id,
            kind: self.kind,
            content: self.content,
            window_end_at: self.window_end_at,
            substeps: self
                .substeps
                .into_iter()
                .map(CurrentStepSubstepWire::into_substep)
                .collect(),
        }
    }
}

#[derive(serde::Deserialize)]
struct CurrentStepRunWire {
    #[serde(default)]
    state: String,
    assumed_start: Option<String>,
}

#[derive(serde::Deserialize)]
struct CurrentStepPlayingWire {
    scenario: CurrentStepScenarioWire,
    step: CurrentStepStepWire,
    run: CurrentStepRunWire,
}

impl CurrentStepPlayingWire {
    fn into_playing(self) -> CurrentStepPlaying {
        CurrentStepPlaying {
            scenario: self.scenario.into_scenario(),
            step: self.step.into_step(),
            state: self.run.state,
            assumed_start: self.run.assumed_start,
        }
    }
}

#[derive(serde::Deserialize)]
struct CurrentStepYouWire {
    #[serde(default)]
    ready: bool,
    via: CurrentStepViaWire,
}

#[derive(serde::Deserialize)]
struct CurrentStepAskingWire {
    scenario: CurrentStepScenarioWire,
    step: CurrentStepStepWire,
    #[serde(default)]
    required: i64,
    #[serde(default)]
    outstanding: i64,
    you: CurrentStepYouWire,
}

impl CurrentStepAskingWire {
    fn into_asking(self) -> CurrentStepAsking {
        CurrentStepAsking {
            scenario: self.scenario.into_scenario(),
            step: self.step.into_step(),
            required: self.required,
            outstanding: self.outstanding,
            you_ready: self.you.ready,
            you_via_kind: self.you.via.kind,
            you_via_id: self.you.via.id,
            you_via_name: self.you.via.name,
        }
    }
}

#[derive(serde::Deserialize)]
struct CurrentStepViewWire {
    assumed_time: Option<String>,
    current: Option<CurrentStepPlayingWire>,
    asking: Option<CurrentStepAskingWire>,
}

impl CurrentStepViewWire {
    fn into_view(self) -> CurrentStepView {
        CurrentStepView {
            assumed_time: self.assumed_time,
            current: self.current.map(CurrentStepPlayingWire::into_playing),
            asking: self.asking.map(CurrentStepAskingWire::into_asking),
        }
    }
}

/// One scenario as the `current-step` answer names it: the title the
/// banner shows, never the plan around it.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentStepScenario {
    pub id: i64,
    pub title: String,
}

/// One command inside a step of a game's book, as `current-step` resolves it
/// FOR THE CALLER: the instruction, and the ref that brought it to them.
///
/// `via` is the post their own plan names — the task group their hull sits
/// under, or the hull itself — so "why am I being told this" has an answer
/// even when the command was addressed three levels up.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentStepSubstep {
    pub id: i64,
    pub content: String,
    pub via_kind: String,
    pub via_id: i64,
    pub via_name: String,
}

/// One step as the `current-step` answer names it: the instruction
/// text for a non-GM caller, plus the window end as an instant.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentStepStep {
    pub id: i64,
    /// `orders` or `beat`. The two shapes answer differently: a beat carries
    /// `content` for everybody, an orders step carries the caller's own
    /// sub-steps and WITHHOLDS its text.
    pub kind: String,
    pub content: String,
    pub window_end_at: Option<String>,
    /// The commands that concern THIS caller, and nothing else. Empty on a
    /// beat, and on an orders step that does not concern them at all.
    pub substeps: Vec<CurrentStepSubstep>,
}

/// The step in play, when the exercise is on one.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentStepPlaying {
    pub scenario: CurrentStepScenario,
    pub step: CurrentStepStep,
    pub state: String,
    pub assumed_start: Option<String>,
}

/// The first unreached step that asks THIS caller to declare, when
/// one does. `you_ready` is the caller's own declaration; the counts
/// say whether they hold the step up, never who else is on it.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentStepAsking {
    pub scenario: CurrentStepScenario,
    pub step: CurrentStepStep,
    pub required: i64,
    pub outstanding: i64,
    pub you_ready: bool,
    pub you_via_kind: String,
    pub you_via_id: i64,
    pub you_via_name: String,
}

/// Where the exercise is, and what the caller owes it. Either half is
/// absent on its own terms — between steps for `current`, "no step
/// asks you" for `asking` — and neither absence is an error.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CurrentStepView {
    pub assumed_time: Option<String>,
    pub current: Option<CurrentStepPlaying>,
    pub asking: Option<CurrentStepAsking>,
}

#[derive(serde::Deserialize)]
struct EchelonLevelWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id_name: String,
    echelon_rank: i64,
}

impl EchelonLevelWire {
    fn into_level(self) -> EchelonLevel {
        EchelonLevel {
            id: self.id,
            name: self.name,
            id_name: self.id_name,
            echelon_rank: self.echelon_rank,
        }
    }
}

/// One level of the echelon vocabulary: the ordered levels a task
/// organisation is built from (Unsur, Satuan Tugas, Gugus, Operasi
/// Gabungan in the seed). Global master data, not per game — every
/// exercise builds its own tree from these words. Ranks may have
/// gaps; treat `echelon_rank` as an order, never an index.
#[derive(Debug, Clone, PartialEq)]
pub struct EchelonLevel {
    pub id: i64,
    pub name: String,
    pub id_name: String,
    pub echelon_rank: i64,
}

impl GameScenarioStep {
    /// The window, if both ends are present.
    ///
    /// One accessor rather than reading the pair at each call site, because a
    /// half-window is unrepresentable on the wire and a caller that checks
    /// one end and uses the other is a caller that will eventually send a
    /// 400.
    pub fn window(&self) -> Option<(&str, &str)> {
        Some((self.start_hour.as_deref()?, self.end_hour.as_deref()?))
    }

    /// The window as one list row, or a dash when there is none.
    pub fn window_label(&self) -> String {
        match self.window() {
            Some((s, e)) => format!("{s}-{e}"),
            None => "-".to_string(),
        }
    }
}

/// Whether `s` is a `HHMM` the backend will accept, and whether a pair runs
/// forwards: `view`'s pure string validation, re-exported here so every
/// existing `backend::hhmm_*` path resolves unchanged.
pub use crate::view::{hhmm_ok, hhmm_window_ok};

// ===========================================================================
// Saved Scenarios: the detached missions the landing's START FROM lists
// ===========================================================================

/// One Saved Scenario as the wire publishes it. Steps are sorted by
/// `position` on conversion, because the array's order is not a promise.
#[derive(serde::Deserialize)]
struct ScenarioMissionWire {
    id: i64,
    #[serde(default)]
    code: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    play_count: i64,
    updated_at: Option<String>,
    #[serde(default)]
    steps: Vec<MissionStepWire>,
}

impl ScenarioMissionWire {
    fn into_mission(self) -> ScenarioMission {
        let mut steps: Vec<MissionStep> = self
            .steps
            .into_iter()
            .map(MissionStepWire::into_step)
            .collect();
        steps.sort_by_key(|step| step.position);
        ScenarioMission {
            id: self.id,
            code: self.code,
            title: self.title,
            description: self.description,
            play_count: self.play_count,
            updated_at: self.updated_at,
            steps,
        }
    }
}

/// One Saved Scenario step as the wire publishes it.
#[derive(serde::Deserialize)]
struct MissionStepWire {
    id: i64,
    #[serde(default)]
    position: i64,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    content: String,
    start_hour: Option<String>,
    end_hour: Option<String>,
    updated_at: Option<String>,
    #[serde(default)]
    substeps: Vec<MissionSubstepWire>,
}

impl MissionStepWire {
    fn into_step(self) -> MissionStep {
        let mut substeps: Vec<MissionSubstep> = self
            .substeps
            .into_iter()
            .map(MissionSubstepWire::into_substep)
            .collect();
        substeps.sort_by_key(|substep| substep.position);
        MissionStep {
            id: self.id,
            position: self.position,
            kind: self.kind,
            content: self.content,
            start_hour: nonempty_opt(self.start_hour),
            end_hour: nonempty_opt(self.end_hour),
            updated_at: self.updated_at,
            substeps,
        }
    }
}

/// One Saved Scenario command; its audience is the nested `related` hulls.
#[derive(serde::Deserialize)]
struct MissionSubstepWire {
    id: i64,
    #[serde(default)]
    position: i64,
    #[serde(default)]
    content: String,
    #[serde(default)]
    related: Vec<RelatedHull>,
}

impl MissionSubstepWire {
    fn into_substep(self) -> MissionSubstep {
        MissionSubstep {
            id: self.id,
            position: self.position,
            content: self.content,
            units: self.related.into_iter().map(|hull| hull.unit_id).collect(),
        }
    }
}

/// One Saved Scenario: a detached mission, with no game anywhere.
///
/// THE SERVER'S ROW IS `scenario_mission` AND THE OPERATOR'S WORD IS
/// SCENARIO. It carries steps, their commands, and the REGISTER hulls those
/// commands oblige — no map, no positions, no seats, no task organisation and
/// no commander, which is what `NO MAP · NO SEATS, NO GROUPS` means on the
/// arrival frame (`docs/creation-flow-handoff.md` §10).
///
/// It is not a template in the CMS's sense: "template" is that vocabulary's
/// word for a scenario ROLE, and a Saved Scenario is a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioMission {
    pub id: i64,
    /// The server's short code, upper case. The landing's START FROM row
    /// prints it beside the title (`Harbour Sweep · Littoral`), which is the
    /// frame's second column and needs no new field.
    pub code: String,
    pub title: String,
    pub description: String,
    pub play_count: i64,
    /// The mission's own stamp when the server sends one. The documented
    /// mission shape carries none, so [`ScenarioMission::date_stamp`] is the
    /// honest accessor: the row still needs a date, and the newest step's own
    /// stamp is a fact the server does state.
    pub updated_at: Option<String>,
    pub steps: Vec<MissionStep>,
}

impl ScenarioMission {
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    pub fn sub_step_count(&self) -> usize {
        self.steps.iter().map(|s| s.substeps.len()).sum()
    }

    /// The date the landing's row shows: the mission's own stamp, or the
    /// newest step's, or nothing.
    ///
    /// A mission has no date field in the documented shape and its steps do,
    /// so a client that only read the mission's would show an empty column for
    /// every Saved Scenario. Nothing is derived beyond "the last thing that
    /// happened in it", which the server does state.
    pub fn date_stamp(&self) -> Option<&str> {
        if let Some(stamp) = &self.updated_at {
            return Some(stamp.as_str());
        }
        self.steps
            .iter()
            .filter_map(|s| s.updated_at.as_deref())
            .max()
    }

    /// The register hulls this mission obliges anywhere, de-duplicated and in
    /// step order: what a draft seeded from it puts in the force.
    pub fn audienced_units(&self) -> Vec<i64> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for step in &self.steps {
            for sub in &step.substeps {
                for unit in &sub.units {
                    if seen.insert(*unit) {
                        out.push(*unit);
                    }
                }
            }
        }
        out
    }
}

/// One step of a Saved Scenario: a kind, an instruction and an optional
/// window, with its commands nested.
#[derive(Debug, Clone, PartialEq)]
pub struct MissionStep {
    pub id: i64,
    /// The order the step runs in. The number the operator reads IS this, and
    /// the array's own order is not a promise.
    pub position: i64,
    /// `orders`, `beat`, … The kind decides whether the step may hold
    /// commands at all: a beat refuses one with a 409.
    pub kind: String,
    pub content: String,
    pub start_hour: Option<String>,
    pub end_hour: Option<String>,
    pub updated_at: Option<String>,
    pub substeps: Vec<MissionSubstep>,
}

impl MissionStep {
    /// The window, if both ends are present. One accessor, for the reason
    /// [`GameScenarioStep::window`] gives: half a window is unrepresentable on
    /// the wire.
    pub fn window(&self) -> Option<(&str, &str)> {
        Some((self.start_hour.as_deref()?, self.end_hour.as_deref()?))
    }

    /// Whether this step carries no commands.
    ///
    /// A BEAT IS A MOMENT, NOT A COMMAND BATCH. The server answers 409 to a
    /// command posted on one, so the composer refuses a drop locally and says
    /// what the server would have said: make it an orders step first.
    pub fn is_beat(&self) -> bool {
        self.kind.eq_ignore_ascii_case("beat")
    }
}

/// One command inside a step: one instruction to one audience.
#[derive(Debug, Clone, PartialEq)]
pub struct MissionSubstep {
    pub id: i64,
    pub position: i64,
    pub content: String,
    /// REGISTER hull ids — the master data's `id_unit`, never a game unit id.
    /// The template ladder's audience is `{units:[…]}` of these (§11).
    pub units: Vec<i64>,
}

/// The `{related:[…]}` wrapper the template ladder answers with.
#[derive(serde::Deserialize)]
struct RelatedListWire {
    related: Vec<RelatedHull>,
}

/// One hull a related list names, as the template ladder resolves it.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct RelatedHull {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    #[serde(default, rename = "unit_name")]
    pub name: String,
    #[serde(default)]
    pub hull_number: String,
}

impl RelatedHull {
    /// The one line a card or a row shows: the name and the pennant.
    pub fn label(&self) -> String {
        match (self.name.trim(), self.hull_number.trim()) {
            ("", "") => format!("hull {}", self.unit_id),
            ("", number) => number.to_string(),
            (name, "") => name.to_string(),
            (name, number) => format!("{name} {number}"),
        }
    }
}

/// The date the exercise clock is stamped with, and it is NOT a real date.
///
/// RFC3339 has no time-only form, and `validateTimeBase` compares the assumed
/// clock ONLY with itself. Nothing in the contract compares the two clocks, so
/// the date half of the pair is free and has one job: be the SAME on both
/// ends. One constant does that, and `assumed_end > assumed_start` then holds
/// exactly when `hhmm_window_ok` says the two `HHMM`s run forwards, which is
/// the guarantee the operator was given when they typed them.
///
/// One consequence worth stating plainly. An assumed window that crosses
/// midnight, 2300 to 0100, is REFUSED, because on one date 01:00 is before
/// 23:00. `hhmm_window_ok` already forbids it for scenario steps, and
/// forbidding it here too keeps one rule for the whole console instead of a
/// client that accepts a window the server will reject. An overnight exercise
/// is two steps, which is what the scenario composer has always taught.
const ASSUMED_CLOCK_BASE_DATE: &str = "2000-01-01";

/// The exercise clock's `HHMM` as Minos speaks it. The date is a fixed base
/// because `validateTimeBase` compares the assumed clock only with itself.
///
/// Validated with [`hhmm_ok`] rather than a second, laxer parser, so the two
/// authoring surfaces in this console cannot disagree about what a military
/// time is.
///
/// THE FRAME IS THE POINT, and it is an argument, not a constant. The server
/// renders every instant in ITS zone, so an instant the console reads back
/// carries that zone's offset — and an instant the console writes back in a
/// DIFFERENT zone is a DIFFERENT instant. A window written as `Z` and read
/// back as `+07:00` is the same wall time and two instants an hour and a
/// half apart, and a plan that round-trips through the server moves by the
/// difference every time it is saved.
///
/// So the offset is an ARGUMENT: the one the server stated, or the client's
/// own when the server has stated none.
pub fn assumed_hhmm_to_rfc3339(hhmm: &str, offset: &str) -> Option<String> {
    if !hhmm_ok(hhmm) {
        return None;
    }
    Some(format!(
        "{ASSUMED_CLOCK_BASE_DATE}T{}:{}:00{}",
        &hhmm[..2],
        &hhmm[2..],
        frame_offset(offset)
    ))
}

/// A real-world date plus `HHMM` as Minos speaks it.
///
/// The date is typed, not guessed: the real clock is the one an operator has
/// to look up, and a default date would put the exercise on the wrong day
/// while every local check passed.
///
/// The offset rides along for the reason [`assumed_hhmm_to_rfc3339`] gives.
pub fn actual_to_rfc3339(date: &str, hhmm: &str, offset: &str) -> Option<String> {
    if !date_ok(date) || !hhmm_ok(hhmm) {
        return None;
    }
    Some(format!(
        "{date}T{}:{}:00{}",
        &hhmm[..2],
        &hhmm[2..],
        frame_offset(offset)
    ))
}

/// THE CLIENT'S OWN ZONE, as an RFC3339 offset (`+07:00`).
///
/// The console can read it: `chrono` is already a dependency and
/// `chrono::Local` is already how `src/calendar.rs` decides what day
/// "today" is and what time "now" is. So the machine's zone is a fact the
/// console has and uses — the question is never WHETHER it can be read, but
/// WHICH frame an instant is written in.
///
/// The client's zone is the DEFAULT frame, and it is right in the common
/// case: the console runs where the exercise is fought, and the server runs
/// in the same country. It is a default and not a rule — the server's own
/// frame wins as soon as the server has stated one, because the server is
/// the authority for the exercise's clock.
pub fn local_offset() -> String {
    chrono::Local::now().format("%:z").to_string()
}

/// The frame an instant is written in: the offset the server stated, or the
/// client's own when it has stated none.
///
/// An offset that is neither empty nor a well-formed RFC3339 offset is
/// REFUSED, and the caller's conversion fails rather than writing a stamp
/// the server will read as a different instant.
fn frame_offset(offset: &str) -> String {
    let offset = offset.trim();
    if offset.is_empty() {
        return local_offset();
    }
    if offset == "Z" {
        return "+00:00".to_string();
    }
    match chrono::DateTime::parse_from_rfc3339(&format!("2026-01-01T00:00:00{offset}")) {
        Ok(at) => at.offset().to_string(),
        Err(_) => local_offset(),
    }
}

/// The offset a server's stamp carries — `+07:00` for a server in Jakarta,
/// `+00:00` for one on UTC.
///
/// This is how the console learns the server's frame. The server renders
/// every instant in its own zone, and that zone is the frame the plan is
/// written in: read a window back, keep the offset, and write it in the
/// same frame, and the plan is the plan the operator typed.
pub fn clock_offset(value: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.offset().to_string())
}

/// Whether two RFC3339 stamps are the same INSTANT.
///
/// Two spellings of one instant are one instant, and the console must not
/// call that a change. The server renders in its own zone; the console
/// writes in the frame it read; comparing the STRINGS would report a
/// difference where there is none, and the write that followed would move
/// the exercise by the difference between the two spellings.
///
/// A stamp that does not parse falls back to the string compare, because a
/// value the console cannot read is a value it has no better opinion about.
pub fn same_instant(a: &str, b: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(a),
        chrono::DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Whether `s` is a calendar date the backend will accept: `YYYY-MM-DD`,
/// real day for real month.
///
/// Strict for the same reason [`hhmm_ok`] is. Go's `time.Time` refuses an
/// out-of-range day outright, so `2026-02-30` arrives as a 400 from the field
/// rather than as something the author sees while typing. Leap years are
/// counted because a check that waved 29 February through three years out of
/// four would be worse than no check at all — it would look like it worked.
pub fn date_ok(s: &str) -> bool {
    if s.len() != 10
        || !s
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return false;
    }
    let part = |a: usize, b: usize| s[a..b].parse::<u32>().ok();
    let (Some(y), Some(m), Some(d)) = (part(0, 4), part(5, 7), part(8, 10)) else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// What the server says about whether an exercise may start.
///
/// A PROJECTION of the gate, not the client's copy of it. Every value was
/// already readable through a route this client has; what the server publishes
/// here is the verdict, and the list of ingredients still missing in the
/// server's own words.
///
/// The client used to derive all of this from the roster and the placements,
/// and derived it wrong: five conditions, four of them implemented, and a
/// button disabled on a game the server would have accepted.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct GameReadinessView {
    /// Whether `preparation` -> `execution` is permitted right now.
    pub can_execute: bool,
    /// Every missing ingredient, as the server words it.
    ///
    /// Empty when `can_execute`. Never rebuilt here: a client that reworded
    /// them would be one more copy of the rule, which is the thing this
    /// endpoint exists to end.
    pub blockers: Vec<String>,
    /// `fast` waives the readiness condition and nothing else.
    pub fast: bool,
}

impl GameReadinessView {
    /// Whether the outstanding list names the readiness condition.
    ///
    /// A question about WORDING, not about the gate — it decides whether the
    /// client may attach the participant names to that one sentence, and
    /// nothing else. Deliberately not a rule: the verdict is `can_execute`.
    pub fn names_readiness(&self) -> bool {
        self.blockers
            .iter()
            .any(|b| b.contains("not declared themselves ready"))
    }
}

/// The two roster shapes the server uses: a wrapped object on the read and
/// writes, and a bare array on older answers. Both decode to the same rows.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum RosterWire {
    Bare(Vec<ParticipantWire>),
    Wrapped { participants: Vec<ParticipantWire> },
}

impl RosterWire {
    fn into_rows(self) -> Vec<ParticipantWire> {
        match self {
            RosterWire::Bare(rows) => rows,
            RosterWire::Wrapped { participants } => participants,
        }
    }
}

/// One participant row as the wire publishes it.
#[derive(serde::Deserialize)]
struct ParticipantWire {
    id_user: i64,
    #[serde(default)]
    user_name: String,
    #[serde(default)]
    id_game_role: i64,
    #[serde(default)]
    role_name: String,
    #[serde(default)]
    is_judge_side: bool,
    #[serde(default)]
    is_ready: bool,
    joined_at: Option<String>,
    #[serde(default, alias = "callsign")]
    call_sign: String,
}

impl ParticipantWire {
    fn into_participant(self) -> Participant {
        Participant {
            user_id: self.id_user,
            user_name: self.user_name,
            role_id: self.id_game_role,
            role_name: self.role_name,
            judge: self.is_judge_side,
            ready: self.is_ready,
            joined_at: self
                .joined_at
                .filter(|stamp| !stamp.trim().is_empty()),
            call_sign: self.call_sign,
        }
    }
}

/// One game roster row: who holds which seat, and on which side.
#[derive(Debug, Clone, PartialEq)]
pub struct Participant {
    pub user_id: i64,
    pub user_name: String,
    pub role_id: i64,
    pub role_name: String,
    pub judge: bool,
    /// Readiness badge: cleared whenever a seat's role changes.
    pub ready: bool,
    /// When this person presented the room key, if they have.
    ///
    /// `None` is a real state and not a gap: assigned but not yet in the
    /// room. That distinction is the whole of the top zone's headcount, and
    /// the client used to throw this field away and then had nothing honest
    /// to show for "how many are online".
    pub joined_at: Option<String>,
    /// The seat's call sign, as Minos holds it. Empty when the server
    /// does not report one — the roster write requires it, so a staged
    /// seat always carries its own.
    pub call_sign: String,
}

/// One game piece with its current commander, if any.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct GameUnit {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    #[serde(default)]
    pub unit_name: String,
    #[serde(default)]
    pub hull_number: String,
    /// The hull's CLASS, as the server names it on every piece row.
    ///
    /// It used to be dropped here, and a dropped class is a class the
    /// console can only guess at: the details panel then had to say "no
    /// class" for a hull whose class the server published on every row.
    #[serde(default, rename = "unit_class_name")]
    pub class_name: String,
    #[serde(rename = "id_commander")]
    pub commander_id: Option<i64>,
    #[serde(default)]
    pub commander_name: String,
    /// Task-organisation node the piece sits under, if any. Omitted
    /// for pieces in the exercise but outside the tree — absence is
    /// unassigned, never an error.
    #[serde(rename = "id_hierarchy_node")]
    pub hierarchy_node: Option<i64>,
    /// THE HULL THAT CARRIES THIS PIECE, in this exercise. Absent for a
    /// piece on the water — and absence is "nowhere", not "unknown".
    ///
    /// This is the exercise's own composition, which is why it is not the
    /// same question as `register_host`: a hull can be aboard in the plan
    /// and on the water in the register, or the other way round.
    #[serde(rename = "id_host")]
    pub host: Option<i64>,
    #[serde(default)]
    pub host_name: String,
    /// WHERE THE FLEET REGISTER SAYS THIS HULL BELONGS. The register's copy
    /// of the composition, carried so the console can say "she arrived
    /// with her boat" rather than "she has a boat somewhere".
    #[serde(rename = "register_host_id")]
    pub register_host: Option<i64>,
    #[serde(default)]
    pub register_host_name: String,
    /// WHAT THE REGISTER SAYS THIS HULL CARRIES — the pre-embarked units.
    ///
    /// Deploying a hull with `with_contents` puts every one of these in the
    /// exercise aboard her, so this list is what a deployment will bring
    /// before anybody presses anything: the client draws the mechanism from
    /// it rather than discovering it in the next read.
    #[serde(default)]
    pub register_contents: Vec<RegisterContent>,
}

/// One hull the fleet register says a hull carries.
///
/// `in_game` is this exercise's answer for the row: already a piece here, so
/// an assignment that brings contents has nothing to add for it. The register
/// read (`GET /units/{id}/embarkations`) has no such flag — what it lists IS
/// inside the host — and a register row parsed from there says `true`.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct RegisterContent {
    #[serde(rename = "id_unit")]
    pub unit_id: i64,
    #[serde(default)]
    pub unit_name: String,
    #[serde(default)]
    pub hull_number: String,
    #[serde(default)]
    pub in_game: bool,
    /// The child's own host, as the row names it. On a register read this is
    /// the host being read.
    #[serde(rename = "id_host")]
    pub host: Option<i64>,
    #[serde(default)]
    pub host_name: String,
}

#[derive(serde::Deserialize)]
struct UnitCommanderWire {
    /// Usually present, but the route already names the hull, so an
    /// omitted field falls back to the path's id.
    id_unit: Option<i64>,
    id_user: i64,
    #[serde(default)]
    user_name: String,
    #[serde(default)]
    from_at: String,
    to_at: Option<String>,
    #[serde(default)]
    note: String,
}

impl UnitCommanderWire {
    fn into_commander(self, expected_unit: i64) -> Result<UnitCommander, BackendError> {
        let unit_id = self.id_unit.unwrap_or(expected_unit);
        if unit_id != expected_unit {
            return Err(BackendError::Other(format!(
                "malformed Minos commander history: id_unit {unit_id} does not match path {expected_unit}"
            )));
        }
        Ok(UnitCommander {
            unit_id,
            user_id: self.id_user,
            user_name: self.user_name,
            from_at: self.from_at,
            to_at: self.to_at,
            note: self.note,
        })
    }
}

/// One row of a vessel's command history. The entry with no `to_at`
/// is the current commander; there is no separate "who commands this
/// now" read, because two ways to ask would be free to disagree.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitCommander {
    pub unit_id: i64,
    pub user_id: i64,
    pub user_name: String,
    pub from_at: String,
    pub to_at: Option<String>,
    pub note: String,
}

/// One published speed row. The medium is the row's identity — an
/// entry without one cannot be chosen — while the label and flag may
/// be absent and the figures are genuinely optional.
#[derive(serde::Deserialize)]
struct UnitSpeedEntryWire {
    medium: String,
    #[serde(default)]
    medium_id_name: String,
    #[serde(default)]
    is_default: bool,
    speed_max_kn: Option<f64>,
    speed_cruise_kn: Option<f64>,
    turn_rate_max_deg_s: Option<f64>,
}

impl UnitSpeedEntryWire {
    fn into_entry(self) -> UnitSpeedEntry {
        UnitSpeedEntry {
            medium: self.medium,
            medium_id_name: self.medium_id_name,
            is_default: self.is_default,
            speed_max_kn: self.speed_max_kn,
            speed_cruise_kn: self.speed_cruise_kn,
            turn_rate_max_deg_s: self.turn_rate_max_deg_s,
        }
    }
}

#[derive(serde::Deserialize)]
struct UnitSpeedsWire {
    id_unit: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    movement_domain: String,
    #[serde(default)]
    speeds: Vec<UnitSpeedEntryWire>,
}

impl UnitSpeedsWire {
    fn into_speeds(self) -> UnitSpeeds {
        UnitSpeeds {
            id_unit: self.id_unit,
            name: self.name,
            movement_domain: self.movement_domain,
            speeds: self
                .speeds
                .into_iter()
                .map(UnitSpeedEntryWire::into_entry)
                .collect(),
        }
    }
}

/// One hull's published speed figures for one medium. `is_default`
/// marks the medium an order naming none is judged in — the hull's own
/// movement domain, when that is also a medium. Amphibious hulls carry
/// no default entry.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitSpeedEntry {
    pub medium: String,
    pub medium_id_name: String,
    pub is_default: bool,
    pub speed_max_kn: Option<f64>,
    pub speed_cruise_kn: Option<f64>,
    pub turn_rate_max_deg_s: Option<f64>,
}

/// A hull's speeds across every medium in the vocabulary, not only
/// the ones it holds a figure for. An entry whose figures are absent
/// says "no figure" — the same answer the order clamp gives.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitSpeeds {
    pub id_unit: i64,
    pub name: String,
    pub movement_domain: String,
    pub speeds: Vec<UnitSpeedEntry>,
}

impl UnitSpeeds {
    /// The entry an order that names no medium is judged in.
    ///
    /// Minos picks the default entry; when the hull is amphibious there is
    /// none, because land and surface are two different published speeds and
    /// an order must say which. The console's helm names no medium, so it
    /// draws the default when there is one, the hull's own movement domain
    /// next, and a sole published entry last. Anything else is honestly
    /// unknown, and the scale falls back to the register's ceiling.
    pub fn judged(&self) -> Option<&UnitSpeedEntry> {
        self.speeds
            .iter()
            .find(|entry| entry.is_default)
            .or_else(|| {
                self.speeds
                    .iter()
                    .find(|entry| entry.medium.eq_ignore_ascii_case(&self.movement_domain))
            })
            .or_else(|| {
                let mut with_max = self
                    .speeds
                    .iter()
                    .filter(|entry| entry.speed_max_kn.is_some());
                let only = with_max.next()?;
                with_max.next().is_none().then_some(only)
            })
    }
}

#[derive(serde::Deserialize)]
struct UnitCapacityWire {
    level: String,
    id_level: i64,
    max_aboard: i64,
}

impl UnitCapacityWire {
    fn into_capacity(self) -> UnitCapacity {
        UnitCapacity {
            level: self.level,
            id_level: self.id_level,
            max_aboard: self.max_aboard,
        }
    }
}

#[derive(serde::Deserialize)]
struct CapacitiesWire {
    #[serde(default)]
    capacities: Vec<UnitCapacityWire>,
}

/// What a unit carries, and how many. `level` is a taxonomy level
/// (class, type, …) and `id_level` its id; a client resolves the id
/// against the taxonomy endpoints it already reads.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitCapacity {
    pub level: String,
    pub id_level: i64,
    pub max_aboard: i64,
}

/// The units lists both embarkation reads answer with. An absent list is
/// an empty one; a row without its id is an error.
#[derive(serde::Deserialize)]
struct EmbarkedUnitsWire {
    #[serde(default)]
    units: Vec<EmbarkedUnitWire>,
}

#[derive(serde::Deserialize)]
struct EmbarkationCandidatesWire {
    #[serde(default)]
    units: Vec<EmbarkationCandidateWire>,
}

#[derive(serde::Deserialize)]
struct EmbarkationCandidateWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    hull_number: String,
    #[serde(default)]
    class_name: String,
}

impl EmbarkationCandidateWire {
    fn into_candidate(self) -> EmbarkationCandidate {
        EmbarkationCandidate {
            id: self.id,
            name: self.name,
            hull_number: self.hull_number,
            class_name: self.class_name,
        }
    }
}

/// A hull that could be put inside a host, or that is already inside
/// one. The picker list and the contents list share the shape.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbarkationCandidate {
    pub id: i64,
    pub name: String,
    pub hull_number: String,
    pub class_name: String,
}

#[derive(serde::Deserialize)]
struct EmbarkedUnitWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    hull_number: String,
    #[serde(default)]
    class_name: String,
    #[serde(default)]
    is_cleared: bool,
    cleared_at: Option<String>,
}

impl EmbarkedUnitWire {
    fn into_unit(self) -> EmbarkedUnit {
        EmbarkedUnit {
            id: self.id,
            name: self.name,
            hull_number: self.hull_number,
            class_name: self.class_name,
            is_cleared: self.is_cleared,
            cleared_at: self.cleared_at,
        }
    }
}

/// A unit directly inside a host, as the contents list draws it.
/// `is_cleared` is the host's permission: a piece that is not cleared
/// takes no orders of its own. (CMS reads carry no clearance — the
/// field stays false there — because permission is an exercise fact.)
#[derive(Debug, Clone, PartialEq)]
pub struct EmbarkedUnit {
    pub id: i64,
    pub name: String,
    pub hull_number: String,
    pub class_name: String,
    pub is_cleared: bool,
    pub cleared_at: Option<String>,
}

#[derive(serde::Deserialize)]
struct OverCapacityWire {
    level: String,
    id_level: i64,
    max_aboard: i64,
    would_hold: i64,
}

impl OverCapacityWire {
    fn into_over_capacity(self) -> OverCapacity {
        OverCapacity {
            level: self.level,
            id_level: self.id_level,
            max_aboard: self.max_aboard,
            would_hold: self.would_hold,
        }
    }
}

/// A complement the whole attach or detach batch went past. A warning,
/// not a refusal — the operation happened.
#[derive(Debug, Clone, PartialEq)]
pub struct OverCapacity {
    pub level: String,
    pub id_level: i64,
    pub max_aboard: i64,
    pub would_hold: i64,
}

#[derive(serde::Deserialize)]
struct EmbarkationResultWire {
    #[serde(default)]
    units: Vec<EmbarkedUnitWire>,
    #[serde(default)]
    over_capacity: Vec<OverCapacityWire>,
}

/// The host's contents after an attach or detach, with any complement
/// the batch went past.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbarkationResult {
    pub units: Vec<EmbarkedUnit>,
    pub over_capacity: Vec<OverCapacity>,
}

#[derive(serde::Deserialize)]
struct AssetGroupWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id_name: String,
    hull_count: i64,
}

impl AssetGroupWire {
    fn into_group(self) -> AssetGroup {
        AssetGroup {
            id: self.id,
            name: self.name,
            id_name: self.id_name,
            hull_count: self.hull_count,
        }
    }
}

/// One asset group (Aset Darat / Laut / Udara / Lainnya) with the
/// number of live hulls in it.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetGroup {
    pub id: i64,
    pub name: String,
    pub id_name: String,
    pub hull_count: i64,
}

#[derive(serde::Deserialize)]
struct ServiceBranchCountWire {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id_name: String,
    hull_count: i64,
}

impl ServiceBranchCountWire {
    fn into_count(self) -> ServiceBranchCount {
        ServiceBranchCount {
            id: self.id,
            name: self.name,
            id_name: self.id_name,
            hull_count: self.hull_count,
        }
    }
}

/// One service branch with the number of live hulls in it.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceBranchCount {
    pub id: i64,
    pub name: String,
    pub id_name: String,
    pub hull_count: i64,
}

fn b2i(b: bool) -> i64 {
    if b { 1 } else { 0 }
}

#[derive(serde::Deserialize)]
struct HullSpecificationWire {
    version: i64,
    speed_max_surface_kn: Option<f64>,
    speed_cruise_kn: Option<f64>,
    range_nm: Option<f64>,
    loa_m: Option<f64>,
    beam_m: Option<f64>,
    draft_m: Option<f64>,
    displacement_standard_t: Option<f64>,
    displacement_full_t: Option<f64>,
    turn_rate_max_deg_s: Option<f64>,
}

#[derive(serde::Deserialize)]
struct HullClassWire {
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct HullSpecWire {
    current_specification: Option<HullSpecificationWire>,
    unit_class: Option<HullClassWire>,
}

impl HullSpecWire {
    fn into_spec(self, unit_id: i64) -> Result<HullSpec, BackendError> {
        let Some(spec) = self.current_specification else {
            return Err(BackendError::NoSpec { unit_id });
        };
        let class = self.unit_class.ok_or_else(|| {
            BackendError::Other(format!(
                "malformed Minos unit answer for {unit_id}: a published spec has no unit_class"
            ))
        })?;
        Ok(HullSpec {
            unit_id,
            version: spec.version,
            class_id: class.id,
            class_name: class.name,
            speed_kn: spec.speed_max_surface_kn,
            cruise_kn: spec.speed_cruise_kn,
            range_nm: spec.range_nm,
            loa_m: spec.loa_m,
            beam_m: spec.beam_m,
            draft_m: spec.draft_m,
            displacement_standard_t: spec.displacement_standard_t,
            displacement_full_t: spec.displacement_full_t,
            turn_rate_max_deg_s: spec.turn_rate_max_deg_s,
        })
    }
}

/// One hull's current figures (spec-sync ticket): the sim-driving
/// numbers for a register hull, carried by name so the picker can
/// match them to a runtime catalog class.
///
/// The physical measurements are the MAP's figures, not the sim's: a
/// hull's real size is what makes a thumbnail true-to-scale, and it
/// comes from Minos alone. Every one is `Option` and stays `None`
/// when the backend omits it — a missing `loa_m` means unknown, and
/// the client never substitutes a default that would draw a real-
/// world size nobody published.
#[derive(Debug, Clone, Default)]
pub struct HullSpec {
    pub unit_id: i64,
    pub version: i64,
    pub class_id: i64,
    pub class_name: String,
    pub speed_kn: Option<f64>,
    pub cruise_kn: Option<f64>,
    pub range_nm: Option<f64>,
    /// Length overall, metres — the thumbnail's long axis.
    pub loa_m: Option<f64>,
    /// Beam, metres — the thumbnail's short axis.
    pub beam_m: Option<f64>,
    /// Draft, metres. Carried for completeness; no first-slice
    /// rendering depends on it.
    pub draft_m: Option<f64>,
    pub displacement_standard_t: Option<f64>,
    pub displacement_full_t: Option<f64>,
    /// Maximum turn rate, degrees per second. The sim has its own
    /// figures; this is what the backend publishes, kept beside
    /// them rather than overriding anything.
    pub turn_rate_max_deg_s: Option<f64>,
}

impl MinosMaster {
    /// Current specification for one hull. Absent when the hull has no
    /// published version yet — the API invents no speed, neither do we.
    pub fn hull_spec(&self, token: &str, unit_id: i64) -> Result<HullSpec, BackendError> {
        self.hull_spec_at(token, unit_id, None)
    }

    /// One hull with a specification version: the current one when
    /// `version` is `None`, or the pinned one a game referenced when it
    /// is `Some`. The review and closure screens read the pinned
    /// version so a figure corrected in October leaves a game judged in
    /// September showing the numbers the judges actually saw.
    pub fn hull_spec_at(
        &self,
        token: &str,
        unit_id: i64,
        version: Option<i64>,
    ) -> Result<HullSpec, BackendError> {
        let path = match version {
            Some(v) => format!("/units/{unit_id}?version={v}"),
            None => format!("/units/{unit_id}"),
        };
        let data = self.get(token, &path)?;
        Self::parse_hull_spec(data, unit_id)
    }

    /// A vessel's command history, newest first. The current commander
    /// is the entry with no `to_at`; a vessel nobody ever commanded
    /// reads as an empty list, never a 404.
    pub fn unit_commander_history(
        &self,
        token: &str,
        unit_id: i64,
    ) -> Result<Vec<UnitCommander>, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}/commander"))?;
        Self::parse_commander_history(data, unit_id)
    }

    /// One command-history answer. The person is the row's identity, so
    /// `id_user` is required; the hull may be omitted (the route names it)
    /// but never contradicted. Display text may be absent.
    fn parse_commander_history(
        data: serde_json::Value,
        unit_id: i64,
    ) -> Result<Vec<UnitCommander>, BackendError> {
        let rows: Vec<UnitCommanderWire> = crate::backend::decode(data)?;
        rows.into_iter()
            .map(|row| row.into_commander(unit_id))
            .collect()
    }

    /// The spec read, split from the transport so it is testable
    /// against raw JSON. A hull with no published version is the
    /// NoSpec refusal — never a zero-filled stand-in, which would
    /// draw a 0 m ship.
    pub fn parse_hull_spec(
        data: serde_json::Value,
        unit_id: i64,
    ) -> Result<HullSpec, BackendError> {
        let wire: HullSpecWire = crate::backend::decode(data)?;
        wire.into_spec(unit_id)
    }

    /// Fetch one hull's current figures and store them. The caller
    /// checks spec_versions first when backfilling.
    pub fn sync_spec(
        &self,
        token: &str,
        conn: &rusqlite::Connection,
        unit_id: i64,
    ) -> Result<HullSpec, BackendError> {
        let spec = self.hull_spec(token, unit_id)?;
        // The mirror carries the MAP's figures alongside the sim's, so
        // a restored hull can be drawn true-to-scale without another
        // round-trip. Nulls are written as nulls, never dropped to a
        // default — an unpublished measurement stays unpublished.
        let body = serde_json::json!({
            "class_id": spec.class_id,
            "class_name": spec.class_name,
            "speed_kn": spec.speed_kn,
            "cruise_kn": spec.cruise_kn,
            "range_nm": spec.range_nm,
            "loa_m": spec.loa_m,
            "beam_m": spec.beam_m,
            "draft_m": spec.draft_m,
            "displacement_standard_t": spec.displacement_standard_t,
            "displacement_full_t": spec.displacement_full_t,
            "turn_rate_max_deg_s": spec.turn_rate_max_deg_s,
        })
        .to_string();
        crate::store::store_spec(conn, unit_id, spec.version, true, &body)
            .map_err(BackendError::Other)?;
        Ok(spec)
    }

    // ── Deployed-unit reads: speeds, capacities, embarkations ──────────

    /// One hull's published speeds, one entry per medium in the
    /// vocabulary. `is_default` marks the medium an order naming none is
    /// judged in (the hull's own movement domain, when that is also a
    /// medium). Amphibious hulls carry no default — an order must name
    /// one. This is the same table the order clamp reads, so a screen
    /// and an order cannot disagree about the limit.
    pub fn unit_speeds(&self, token: &str, unit_id: i64) -> Result<UnitSpeeds, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}/speeds"))?;
        Self::parse_unit_speeds(data, unit_id)
    }

    /// The speed answer is the hull's own: a response naming another
    /// hull is a malformed answer, not a table to draw for this one.
    pub fn parse_unit_speeds(
        data: serde_json::Value,
        unit_id: i64,
    ) -> Result<UnitSpeeds, BackendError> {
        let wire: UnitSpeedsWire = crate::backend::decode(data)?;
        if wire.id_unit != unit_id {
            return Err(BackendError::Other(format!(
                "malformed Minos speed answer: id_unit {} does not match path {unit_id}",
                wire.id_unit
            )));
        }
        Ok(wire.into_speeds())
    }

    /// What a unit carries, and how many — per hull, not per class.
    /// `level` is a taxonomy level and `id_level` its id; a client
    /// resolves the id against the taxonomy endpoints it already reads.
    pub fn unit_capacities(
        &self,
        token: &str,
        unit_id: i64,
    ) -> Result<Vec<UnitCapacity>, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}/capacities"))?;
        Self::parse_capacities(data)
    }

    pub fn parse_capacities(data: serde_json::Value) -> Result<Vec<UnitCapacity>, BackendError> {
        let wire: CapacitiesWire = crate::backend::decode(data)?;
        Ok(wire
            .capacities
            .into_iter()
            .map(UnitCapacityWire::into_capacity)
            .collect())
    }

    /// What could be put inside a unit: live, not the host, not already
    /// inside something, not an ancestor of the host, and of a kind the
    /// host has declared it carries. Capped at 200. Empty means the
    /// host declares no complements — complements are authored in the
    /// register app, never here.
    ///
    /// CMS only: the exercise keeps its own composition (see the `game_*`
    /// embarkation methods below), and this read answers the register's
    /// copy of it. The game picker derives its list from the game's own
    /// pieces instead.
    pub fn embarkation_candidates(
        &self,
        token: &str,
        unit_id: i64,
    ) -> Result<Vec<EmbarkationCandidate>, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}/embarkation-candidates"))?;
        Self::parse_embarkation_units(data)
    }

    /// What is directly inside a unit, in the register's copy.
    /// CMS only — the exercise reads its own composition through
    /// [`Self::game_embarkations`].
    pub fn embarkations(
        &self,
        token: &str,
        unit_id: i64,
    ) -> Result<Vec<EmbarkedUnit>, BackendError> {
        let data = self.get(token, &format!("/units/{unit_id}/embarkations"))?;
        Self::parse_embarked_units(data)
    }

    fn parse_embarked_units(data: serde_json::Value) -> Result<Vec<EmbarkedUnit>, BackendError> {
        let wire: EmbarkedUnitsWire = crate::backend::decode(data)?;
        Ok(wire
            .units
            .into_iter()
            .map(EmbarkedUnitWire::into_unit)
            .collect())
    }

    fn parse_embarkation_units(
        data: serde_json::Value,
    ) -> Result<Vec<EmbarkationCandidate>, BackendError> {
        let wire: EmbarkationCandidatesWire = crate::backend::decode(data)?;
        Ok(wire
            .units
            .into_iter()
            .map(EmbarkationCandidateWire::into_candidate)
            .collect())
    }

    /// Put units directly inside another. All-or-nothing: a ring, a unit
    /// already inside something, an unknown id, or a duplicate id
    /// refuses the whole batch with `unit_ids[<index>]` errors. Going
    /// over a declared complement is a WARNING, not a refusal — the
    /// answer reports which complement was exceeded. The response is
    /// the host's contents after the attach.
    ///
    /// CMS only: the exercise stages its own composition through
    /// [`Self::game_attach_units`].
    pub fn attach_units(
        &self,
        token: &str,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(token, &format!("/units/{unit_id}/embarkations"), body)?;
        Self::parse_embarkation_result(data)
    }

    /// Take units out of a hull. A physical delete, all-or-nothing, with
    /// the same refusal shape as the attach. The response is the host's
    /// remaining contents.
    ///
    /// CMS only: the exercise detaches through
    /// [`Self::game_detach_units`].
    pub fn detach_units(
        &self,
        token: &str,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(
            token,
            &format!("/units/{unit_id}/embarkations/detach"),
            body,
        )?;
        Self::parse_embarkation_result(data)
    }

    /// What one piece of an exercise carries: the exercise's OWN
    /// composition, copied from the register when the hull was assigned
    /// and edited only through the `game_*` methods here. A CMS detach
    /// under a running game cannot change who a telegram reaches.
    pub fn game_embarkations(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
    ) -> Result<Vec<EmbarkedUnit>, BackendError> {
        let data = self.get(
            token,
            &format!("/games/{game_id}/units/{unit_id}/embarkations"),
        )?;
        Self::parse_embarked_units(data)
    }

    /// Put pieces directly inside one of an exercise's pieces. Same
    /// all-or-nothing refusals as the register attach (ring, already
    /// inside, unknown or duplicate id, or not a piece of this game);
    /// a passed complement is a warning in the answer, not a refusal.
    pub fn game_attach_units(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(
            token,
            &format!("/games/{game_id}/units/{unit_id}/embarkations"),
            body,
        )?;
        Self::parse_embarkation_result(data)
    }

    /// Take pieces out of one of an exercise's pieces. A piece that
    /// leaves under way is given a position of its own; the answer is
    /// the host's remaining contents.
    pub fn game_detach_units(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(
            token,
            &format!("/games/{game_id}/units/{unit_id}/embarkations/detach"),
            body,
        )?;
        Self::parse_embarkation_result(data)
    }

    /// Let the pieces inside one piece act: the host's permission for
    /// embarked units to take orders and hold positions of their own.
    /// Cleared pieces stay aboard for messages and readiness.
    pub fn game_clear_aboard(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(
            token,
            &format!("/games/{game_id}/units/{unit_id}/embarkations/clear"),
            body,
        )?;
        Self::parse_embarkation_result(data)
    }

    /// Take the host's permission back. Legs already sailed stay sailed;
    /// what is withdrawn is the permission to take further orders.
    pub fn game_revoke_clearance(
        &self,
        token: &str,
        game_id: i64,
        unit_id: i64,
        unit_ids: &[i64],
    ) -> Result<EmbarkationResult, BackendError> {
        let body = serde_json::json!({ "unit_ids": unit_ids });
        let data = self.post(
            token,
            &format!("/games/{game_id}/units/{unit_id}/embarkations/revoke"),
            body,
        )?;
        Self::parse_embarkation_result(data)
    }

    fn parse_embarkation_result(
        data: serde_json::Value,
    ) -> Result<EmbarkationResult, BackendError> {
        let wire: EmbarkationResultWire = crate::backend::decode(data)?;
        Ok(EmbarkationResult {
            units: wire
                .units
                .into_iter()
                .map(EmbarkedUnitWire::into_unit)
                .collect(),
            over_capacity: wire
                .over_capacity
                .into_iter()
                .map(OverCapacityWire::into_over_capacity)
                .collect(),
        })
    }

    // ── Fleet picker: asset groups and service-branch counts ───────────

    /// Every asset group with the number of live hulls in it. Every
    /// group is returned, including one holding nothing, so a tab with
    /// no hulls renders a zero rather than a missing number. An
    /// unclassified category is counted as `Aset Lainnya`.
    pub fn asset_groups(&self, token: &str) -> Result<Vec<AssetGroup>, BackendError> {
        let data = self.get(token, "/units/asset-groups")?;
        Self::parse_asset_groups(data)
    }

    /// The asset-group counts. An id names the tab and a hull count is
    /// the tab's number, so both are required; the two display names
    /// may be absent.
    fn parse_asset_groups(data: serde_json::Value) -> Result<Vec<AssetGroup>, BackendError> {
        let rows: Vec<AssetGroupWire> = crate::backend::decode(data)?;
        Ok(rows.into_iter().map(AssetGroupWire::into_group).collect())
    }

    /// Every service branch with the number of live hulls in it. Every
    /// branch is returned, including one holding nothing.
    pub fn service_branch_counts(
        &self,
        token: &str,
    ) -> Result<Vec<ServiceBranchCount>, BackendError> {
        let data = self.get(token, "/units/service-branches")?;
        Self::parse_service_branch_counts(data)
    }

    /// The service-branch counts, with the same required id and count.
    fn parse_service_branch_counts(
        data: serde_json::Value,
    ) -> Result<Vec<ServiceBranchCount>, BackendError> {
        let rows: Vec<ServiceBranchCountWire> = crate::backend::decode(data)?;
        Ok(rows
            .into_iter()
            .map(ServiceBranchCountWire::into_count)
            .collect())
    }
}

#[cfg(test)]
mod scenario_tests {
    use super::{GameScenarioStep, MinosMaster, hhmm_ok, hhmm_window_ok};

    /// The client's `HHMM` check has to be exactly as strict as the server's
    /// or it defers a local correction to a 400 from the field. The refused
    /// set here is the server's parser's set, not a guess at it.
    #[test]
    fn hhmm_matches_the_servers_parser() {
        for good in ["0000", "0900", "1000", "1030", "2359"] {
            assert!(hhmm_ok(good), "{good} should be accepted");
        }
        for bad in [
            "", "9", "900", "2400", "10:00", "1060", "9999", "+900", "09 0", "abcd",
        ] {
            assert!(!hhmm_ok(bad), "{bad:?} should be refused");
        }
    }

    /// A window is both ends or neither, and it runs forwards. A window that
    /// crosses midnight is two steps, which is the server's rule and not one
    /// this client gets to relax.
    #[test]
    fn a_window_needs_both_ends_and_must_run_forwards() {
        assert!(hhmm_window_ok("1000", "1030"));
        assert!(!hhmm_window_ok("1030", "1000"), "an end before its start");
        assert!(!hhmm_window_ok("1000", "1000"), "a zero-length window");
        assert!(!hhmm_window_ok("2300", "0100"), "crossing midnight");
        assert!(
            !hhmm_window_ok("0900", "1000 "),
            "a trailing space is not trimmed away silently"
        );
    }

    /// A half-window is unrepresentable on the wire, so reading one is not
    /// possible. Reading the pair through one accessor is what stops a
    /// caller checking one end and using the other.
    #[test]
    fn a_step_window_is_all_or_nothing() {
        let both = GameScenarioStep {
            id: 1,
            scenario_id: 1,
            position: 0,
            kind: "orders".into(),
            content: "sweep".into(),
            start_hour: Some("1000".into()),
            end_hour: Some("1030".into()),
            substeps: Vec::new(),
        };
        assert_eq!(both.window(), Some(("1000", "1030")));
        assert_eq!(both.window_label(), "1000-1030");

        for (s, e) in [(Some("1000"), None), (None, Some("1030")), (None, None)] {
            let step = GameScenarioStep {
                start_hour: s.map(String::from),
                end_hour: e.map(String::from),
                ..both.clone()
            };
            assert_eq!(step.window(), None, "half a window must read as none");
            assert_eq!(step.window_label(), "-");
        }
    }

    /// Steps arrive nested inside the scenario and nowhere else, so the
    /// parse is the only place that has to get it right.
    #[test]
    fn a_scenario_parses_with_its_nested_steps() {
        let v: serde_json::Value = serde_json::json!({
            "id": 12,
            "id_game": 3,
            "position": 0,
            "title": "First light",
            "description": "",
            "steps": [
                { "id": 1, "id_scenario": 12, "position": 0, "content": "sweep north", "start_hour": "1000", "end_hour": "1030" },
                { "id": 2, "id_scenario": 12, "position": 1, "content": "", "start_hour": null, "end_hour": null }
            ]
        });
        let s = MinosMaster::parse_scenario(v, 3).expect("a scenario with an id decodes");
        assert_eq!(s.id, 12);
        assert_eq!(s.title, "First light");
        assert_eq!(s.steps.len(), 2);
        assert_eq!(s.steps[0].window_label(), "1000-1030");
        assert_eq!(
            s.steps[1].content, "",
            "an empty step is a legitimate authoring state, not dropped"
        );
        assert_eq!(s.steps[1].window_label(), "-");
    }

    /// A scenario with no id is a decode error rather than a dropped row.
    /// The composer's whole job is editing this scenario; dropping it would
    /// leave the author staring at an empty list with no idea why.
    #[test]
    fn a_scenario_without_an_id_is_refused() {
        let v = serde_json::json!({ "id_game": 3, "title": "nameless" });
        assert!(MinosMaster::parse_scenario(v, 3).is_err());
    }

    /// A step with no id refuses the book. The composer's delete and edit
    /// verbs address steps by id, so keeping the rest would hand it a list
    /// whose rows cannot all be edited.
    #[test]
    fn a_step_without_an_id_is_refused() {
        let v: serde_json::Value = serde_json::json!({
            "id": 5, "id_game": 3, "position": 0, "title": "t",
            "steps": [{ "position": 0, "content": "no id" }]
        });
        assert!(MinosMaster::parse_scenario(v, 3).is_err());
    }

    /// The step carries NO `id_scenario` of its own; the parent supplies it.
    #[test]
    fn a_step_takes_its_scenario_from_the_parent() {
        let v: serde_json::Value = serde_json::json!({
            "id": 5, "id_game": 3, "position": 0, "title": "t",
            "steps": [{ "id": 2, "position": 1, "content": "has an id" }]
        });
        let s = MinosMaster::parse_scenario(v, 3).expect("the scenario itself decodes");
        assert_eq!(s.steps.len(), 1);
        assert_eq!(s.steps[0].scenario_id, 5);
        assert_eq!(s.steps[0].content, "has an id");
    }

    /// A step's commands arrive NESTED inside it, like the steps inside the
    /// scenario: there is no sub-step list route. The audience does not ride
    /// along — a game command's hulls are its own related read — so the nested
    /// shape is the instruction and nothing more.
    #[test]
    fn a_steps_commands_arrive_nested_and_addressable() {
        let v: serde_json::Value = serde_json::json!({
            "id": 5, "id_game": 3, "title": "t",
            "steps": [{
                "id": 9, "position": 0, "kind": "orders", "content": "take station",
                "substeps": [
                    { "id": 20, "position": 1, "content": "second" },
                    { "id": 19, "position": 0, "content": "first" }
                ]
            }]
        });
        let s = MinosMaster::parse_scenario(v, 3).expect("a scenario");
        assert_eq!(s.steps[0].kind, "orders");
        let ids: Vec<i64> = s.steps[0].substeps.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![20, 19], "kept in the server's order");
        assert_eq!(s.steps[0].substeps[0].content, "second");
    }

    #[test]
    fn a_substep_without_an_id_is_refused() {
        let v: serde_json::Value = serde_json::json!({
            "id": 5, "id_game": 3, "title": "t",
            "steps": [{
                "id": 9, "position": 0,
                "substeps": [{ "position": 0, "content": "no id" }]
            }]
        });
        assert!(MinosMaster::parse_scenario(v, 3).is_err());
    }

    /// The book arrives both as a bare array and as `{scenarios:[…]}`. Both
    /// shapes decode, and a scenario without its game id inherits the game
    /// that was asked for.
    #[test]
    fn the_book_decodes_bare_and_wrapped() {
        let row = serde_json::json!({
            "id": 12,
            "position": 0,
            "title": "First light",
            "steps": []
        });
        for shape in [
            serde_json::json!([row.clone()]),
            serde_json::json!({ "scenarios": [row] }),
        ] {
            let book = MinosMaster::parse_scenarios(shape, 3).expect("the book decodes");
            assert_eq!(book.len(), 1);
            assert_eq!(book[0].game_id, 3);
            assert_eq!(book[0].title, "First light");
        }
    }

    /// A scenario without its required title is refused, rather than drawn as
    /// an unnamed row the author cannot identify.
    #[test]
    fn a_scenario_without_a_title_is_refused() {
        let v = serde_json::json!({ "id": 12, "id_game": 3 });
        assert!(MinosMaster::parse_scenario(v, 3).is_err());
    }
}

#[cfg(test)]
mod mission_tests {
    use super::MinosMaster;

    fn mission(v: serde_json::Value) -> super::ScenarioMission {
        MinosMaster::parse_mission(v).expect("a mission with an id")
    }

    /// A Saved Scenario's steps come back ordered by `position`, because the
    /// number the operator reads IS the position and the array's order is not
    /// a promise. Its commands come with it, and their audience is REGISTER
    /// hull ids.
    #[test]
    fn a_mission_parses_with_ordered_steps_and_commands() {
        let m = mission(serde_json::json!({
            "id": 12, "code": "LITTORAL", "title": "Harbour Sweep",
            "description": "the sweep", "play_count": 3,
            "steps": [
                { "id": 5, "position": 1, "kind": "beat", "content": "contact",
                  "substeps": [] },
                { "id": 4, "position": 0, "kind": "orders", "content": "transit",
                  "start_hour": "0820", "end_hour": "0910",
                  "substeps": [
                    { "id": 8, "position": 1, "content": "second",
                      "related": [ { "id_unit": 352, "unit_name": "Slamet Riyadi",
                                     "hull_number": "352" } ] },
                    { "id": 7, "position": 0, "content": "first",
                      "related": [ { "id_unit": 351, "unit_name": "Ahmad Yani",
                                     "hull_number": "351" } ] }
                  ] }
            ]
        }));
        assert_eq!(m.title, "Harbour Sweep");
        assert_eq!(m.code, "LITTORAL");
        assert_eq!(m.step_count(), 2);
        assert_eq!(m.sub_step_count(), 2);
        let order: Vec<i64> = m.steps.iter().map(|s| s.id).collect();
        assert_eq!(order, vec![4, 5], "ordered by position, not by the array");
        assert_eq!(m.steps[0].window(), Some(("0820", "0910")));
        assert!(m.steps[1].is_beat(), "a beat carries no commands");
        assert!(!m.steps[0].is_beat());
        let ids: Vec<i64> = m.steps[0].substeps.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![7, 8], "the commands are ordered too");
        assert_eq!(m.steps[0].substeps[0].units, vec![351], "register ids");
    }

    /// The force a draft seeded from a Saved Scenario holds: every hull any
    /// command obliges, once, in step order. A hull named by three commands is
    /// one hull.
    #[test]
    fn the_audience_is_the_union_of_every_command() {
        let m = mission(serde_json::json!({
            "id": 1, "title": "t",
            "steps": [
                { "id": 1, "position": 0, "content": "a", "substeps": [
                    { "id": 1, "position": 0, "content": "x",
                      "related": [ { "id_unit": 351 }, { "id_unit": 352 } ] },
                    { "id": 2, "position": 1, "content": "y",
                      "related": [ { "id_unit": 352 } ] }
                ] },
                { "id": 2, "position": 1, "content": "b", "substeps": [
                    { "id": 3, "position": 0, "content": "z",
                      "related": [ { "id_unit": 353 } ] }
                ] }
            ]
        }));
        assert_eq!(m.audienced_units(), vec![351, 352, 353]);
    }

    /// A mission has no date field in the documented shape and its steps do,
    /// so the row's date is the newest stamp either one carries — never a
    /// blank column.
    #[test]
    fn the_date_is_the_missions_or_the_newest_steps() {
        let with_own = mission(serde_json::json!({
            "id": 1, "title": "t", "updated_at": "2026-10-18T09:00:00Z",
            "steps": [ { "id": 1, "position": 0, "content": "a",
                          "updated_at": "2026-10-20T09:00:00Z", "substeps": [] } ]
        }));
        assert_eq!(with_own.date_stamp(), Some("2026-10-18T09:00:00Z"));

        let steps_only = mission(serde_json::json!({
            "id": 1, "title": "t",
            "steps": [
                { "id": 1, "position": 0, "content": "a",
                  "updated_at": "2026-10-15T09:00:00Z", "substeps": [] },
                { "id": 2, "position": 1, "content": "b",
                  "updated_at": "2026-10-18T09:00:00Z", "substeps": [] }
            ]
        }));
        assert_eq!(
            steps_only.date_stamp(),
            Some("2026-10-18T09:00:00Z"),
            "the newest thing that happened in it"
        );

        let neither = mission(serde_json::json!({ "id": 1, "title": "t" }));
        assert_eq!(neither.date_stamp(), None, "nothing to show, and no guess");
    }

    /// A mission without an id is a decode error rather than a dropped row:
    /// a draft either seeds from THIS mission or it does not exist.
    #[test]
    fn a_mission_without_an_id_is_refused() {
        assert!(MinosMaster::parse_mission(serde_json::json!({ "title": "n" })).is_err());
    }

    /// The template ladder resolves an audience to hulls by REGISTER id, and
    /// the label is what a card prints.
    #[test]
    fn a_related_hull_reads_its_register_id_and_labels() {
        let hulls = MinosMaster::parse_related_hulls(serde_json::json!({
            "related": [
                { "id_unit": 351, "unit_name": "KRI Ahmad Yani", "hull_number": "351" },
                { "id_unit": 352, "unit_name": "", "hull_number": "352" }
            ]
        }))
        .expect("the related hulls decode");
        assert_eq!(hulls.len(), 2);
        assert_eq!(hulls[0].unit_id, 351);
        assert_eq!(hulls[0].label(), "KRI Ahmad Yani 351");
        assert_eq!(hulls[1].label(), "352", "a nameless hull is its pennant");
    }

    #[test]
    fn a_mission_without_a_title_is_refused() {
        assert!(MinosMaster::parse_mission(serde_json::json!({ "id": 1 })).is_err());
    }

    #[test]
    fn mission_steps_and_substeps_need_their_ids() {
        let no_step_id = serde_json::json!({
            "id": 1, "title": "t",
            "steps": [{ "position": 0, "content": "a" }]
        });
        assert!(MinosMaster::parse_mission(no_step_id).is_err());

        let no_substep_id = serde_json::json!({
            "id": 1, "title": "t",
            "steps": [{
                "id": 2, "position": 0,
                "substeps": [{ "position": 0, "content": "a" }]
            }]
        });
        assert!(MinosMaster::parse_mission(no_substep_id).is_err());
    }

    #[test]
    fn a_related_list_without_the_wrapper_is_refused() {
        assert!(MinosMaster::parse_related_hulls(serde_json::json!({})).is_err());
    }
}

#[cfg(test)]
mod game_prose_tests {
    use super::{GameDetail, MinosMaster, TimeWindow};

    fn detail(v: serde_json::Value) -> GameDetail {
        MinosMaster::parse_game_detail(v).expect("a game detail decodes")
    }

    /// `max_echelon_rank` is a RANK NUMBER — `40`, not a hierarchy id — so it
    /// reads as a number and is compared as one. Absent is "no ceiling", which
    /// is a different thing from rank zero.
    #[test]
    fn the_ceiling_reads_as_a_rank_number() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning",
            "max_echelon_rank": 40
        }));
        assert_eq!(d.max_echelon_rank, Some(40));
        let none = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning"
        }));
        assert_eq!(none.max_echelon_rank, None, "no ceiling, not rank zero");
    }

    /// A detail body without the game's own identity is refused. The old
    /// read filled a missing id from the request and a missing name with an
    /// empty string, which made a broken answer look like a nameless game.
    #[test]
    fn a_detail_without_its_identity_is_refused() {
        let no_id = serde_json::json!({
            "name": "n", "mode": "maneuver", "state": "planning"
        });
        assert!(MinosMaster::parse_game_detail(no_id).is_err());

        let no_name = serde_json::json!({
            "id": 7, "mode": "maneuver", "state": "planning"
        });
        assert!(MinosMaster::parse_game_detail(no_name).is_err());
    }

    /// An unknown pace is not guessed into `fast`: it stays absent, and the
    /// caller falls back to the ceremony-applying reading.
    #[test]
    fn an_unknown_pace_reads_as_no_pace() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning",
            "pace": "turbo"
        }));
        assert_eq!(d.pace, None);
    }

    /// A list row carries the instant it was made: the landing's `WHEN` column
    /// reads `created_at` and nothing else (there is no origin field to read —
    /// erratum 11).
    #[test]
    fn a_game_row_carries_when_it_was_made() {
        let row = MinosMaster::parse_game_row(serde_json::json!({
            "id": 12,
            "name": "Baltic Shield 26",
            "mode": "maneuver",
            "state": "planning",
            "created_at": "2026-10-23T09:41:00+07:00",
            "updated_at": "2026-10-24T10:00:00+07:00"
        }))
        .expect("a row with an id");
        assert_eq!(row.created_at, "2026-10-23T09:41:00+07:00");
        assert_eq!(row.mode, "maneuver");
        assert_eq!(row.state, "planning");

        assert!(
            MinosMaster::parse_game_row(serde_json::json!({
                "name": "No Id",
                "state": "planning"
            }))
            .is_err(),
            "a game row without its id cannot be opened"
        );
    }

    #[test]
    fn a_directory_row_needs_its_account_id_and_keeps_an_absent_status_absent() {
        let user = MinosMaster::parse_user_row(serde_json::json!({
            "id": 6,
            "username": "budi",
            "name": "Budi Santoso",
            "pangkat": "Serda",
            "status": { "id": 9, "name": "Active" }
        }))
        .expect("a user row with an id");
        assert_eq!(user.id, 6);
        assert_eq!(user.username, "budi");
        assert_eq!(user.status_id, Some(9));
        assert_eq!(user.status_name, "Active");

        let bare = MinosMaster::parse_user_row(serde_json::json!({ "id": 7 }))
            .expect("the prose may be absent");
        assert_eq!(bare.status_id, None);
        assert!(bare.status_name.is_empty());

        assert!(
            MinosMaster::parse_user_row(serde_json::json!({ "username": "no-id" })).is_err(),
            "a directory row without its account id cannot be seated"
        );
    }

    /// The bug this fixes: `description` was sent by the create form and
    /// dropped by the parser, so it was write-only. Every prose field is
    /// asserted together, because the parser dropped six and fixing one would
    /// leave five more of the same shape.
    #[test]
    fn the_prose_fields_survive_the_read() {
        let d = detail(serde_json::json!({
            "id": 7,
            "name": "RIMPAC",
            "mode": "maneuver",
            "state": "planning",
            "description": "two-day exercise",
            "purpose": "train the staff",
            "target": "the exercise area"
        }));
        assert_eq!(d.description, "two-day exercise");
        assert_eq!(d.purpose, "train the staff");
        assert_eq!(d.target, "the exercise area");
    }

    /// Absent prose means "not written", which is an empty string rather than
    /// an absence — these two fields are always sent, so there is no
    /// withholding rule to confuse the two readings.
    #[test]
    fn unwritten_prose_is_empty_not_absent() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning"
        }));
        assert_eq!(d.description, "");
        assert_eq!(d.purpose, "");
        assert_eq!(d.target, "");
    }

    /// The three-state fields omit BOTH "unset" and "withheld" the same way,
    /// so the read has to be an absence — and an empty string must not become
    /// a value, because "the area is the empty string" is not a thing.
    #[test]
    fn a_three_state_field_is_absent_until_it_has_a_value() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning",
            "area": "Strait of Malacca",
            "map_tag": "",
            "overlay_text": "D+1"
        }));
        assert_eq!(d.area.as_deref(), Some("Strait of Malacca"));
        assert_eq!(
            d.map_tag, None,
            "an empty map tag is unset, not set-to-empty"
        );
        assert_eq!(d.overlay_text.as_deref(), Some("D+1"));
    }

    /// The area's two absences are the same shape on the wire, so the
    /// difference is WHO IS ASKING. A Game Master is never withheld, so for
    /// them absence means unset — reading the state alone would tell the
    /// person who is editing the plan that their own area is hidden.
    #[test]
    fn an_absent_area_is_withheld_only_from_a_participant_before_execution() {
        let planning = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning"
        }));
        assert!(
            !planning.area_is_withheld(true),
            "a Game Master looking at an unset area is not being withheld"
        );
        assert!(
            planning.area_is_withheld(false),
            "a participant before execution is being withheld"
        );

        let execution = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "execution"
        }));
        assert!(
            !execution.area_is_withheld(false),
            "execution is when the area stops being withheld"
        );

        // A SET area is never withheld, whoever is asking.
        let set = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning",
            "area": "somewhere"
        }));
        assert!(!set.area_is_withheld(false));
    }

    /// The ends ride the detail too, and comparing them with the realised
    /// finish is the whole point of closure — so the read has to carry all
    /// four, not just the two starts. They arrive as one `TimeWindow` rather
    /// than four loose fields because the gate asks one question of them and
    /// a question about half a window is not one anybody asked.
    #[test]
    fn the_ends_ride_alongside_the_starts() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "execution",
            "actual_start": "2026-10-01T08:00:00Z",
            "assumed_start": "2026-10-01T0600",
            "actual_end": "2026-10-02T16:30:00Z",
            "assumed_end": "2026-10-02T1630"
        }));
        assert_eq!(
            d.window,
            TimeWindow {
                actual_start: Some("2026-10-01T08:00:00Z".into()),
                actual_end: Some("2026-10-02T16:30:00Z".into()),
                assumed_start: Some("2026-10-01T0600".into()),
                assumed_end: Some("2026-10-02T1630".into()),
            }
        );
    }

    /// A game with no planned window is the NORMAL state of a draft, and the
    /// client cannot invent the missing end — the backend supplies no default
    /// because the window is the Game Master's declaration of when the
    /// exercise finishes. So absence reads as an all-`None` window, rather
    /// than as an error or a guessed finish.
    ///
    /// No assertion about completeness, because the client no longer decides
    /// what complete means: `GET /games/{id}/readiness` answers that, and a
    /// local `is_complete` is the kind of second opinion that drifts.
    #[test]
    fn a_detail_with_no_window_reads_as_an_empty_one() {
        let d = detail(serde_json::json!({
            "id": 7, "name": "n", "mode": "maneuver", "state": "planning"
        }));
        assert_eq!(d.window, TimeWindow::default());
        assert!(d.window.is_empty());
    }
}

#[cfg(test)]
mod new_game_tests {
    use super::{GamePace, NewGame, TimeWindow, new_game_body};

    /// THE CREATE BODY, ON THE WIRE.
    ///
    /// A create is a contract with the server and this is the only place
    /// that contract is written down. The keys are the server's names, the
    /// window is RFC3339, and the two required fields are always there.
    #[test]
    fn the_create_body_is_the_servers_own_keys() {
        let req = NewGame {
            name: "Operasi Batu Malang".into(),
            mode: "maneuver".into(),
            pace: Some(GamePace::Fast),
            description: "a trial".into(),
            purpose: String::new(),
            target: String::new(),
            area: "Jakarta".into(),
            map_tag: "jakarta".into(),
            window: TimeWindow {
                actual_start: Some("2026-11-01T08:00:00Z".into()),
                actual_end: Some("2026-11-01T16:00:00Z".into()),
                assumed_start: Some("2000-01-01T08:00:00Z".into()),
                assumed_end: Some("2000-01-01T16:00:00Z".into()),
            },
            max_echelon_rank: Some(40),
            time_factor: Some(2.0),
        };
        let body = new_game_body(&req);
        assert_eq!(body["name"], "Operasi Batu Malang");
        assert_eq!(body["mode"], "maneuver");
        assert_eq!(body["pace"], "fast");
        assert_eq!(body["description"], "a trial");
        assert_eq!(body["area"], "Jakarta");
        assert_eq!(body["map_tag"], "jakarta");
        assert_eq!(body["actual_start"], "2026-11-01T08:00:00Z");
        assert_eq!(body["actual_end"], "2026-11-01T16:00:00Z");
        assert_eq!(body["assumed_start"], "2000-01-01T08:00:00Z");
        assert_eq!(body["assumed_end"], "2000-01-01T16:00:00Z");
        assert_eq!(
            body["max_echelon_rank"], 40,
            "the rank number, not a hierarchy id"
        );
        assert_eq!(body["time_factor"], 2.0);
    }

    /// A BLANK OPTIONAL IS OMITTED, never sent empty.
    ///
    /// The server reads an empty string as "clear this field", and a create
    /// that cleared fields nobody had set would be saying something false.
    #[test]
    fn a_blank_optional_is_omitted_rather_than_sent_empty() {
        let req = NewGame {
            name: "Bare".into(),
            mode: "maneuver".into(),
            ..Default::default()
        };
        let body = new_game_body(&req);
        for absent in [
            "description",
            "purpose",
            "target",
            "area",
            "map_tag",
            "pace",
            "actual_start",
            "actual_end",
            "assumed_start",
            "assumed_end",
        ] {
            assert!(
                body.get(absent).is_none(),
                "{absent} was sent as {:?}",
                body.get(absent)
            );
        }
    }
}

#[cfg(test)]
mod window_authoring_tests {
    use super::{
        GamePace, GameUpdate, MinosMaster, TimeWindow, actual_to_rfc3339, assumed_hhmm_to_rfc3339,
    };

    /// The exercise clock has no date to speak of, so the conversion supplies
    /// a base — and it must be the SAME base on both ends, because that is
    /// the only thing making `assumed_end > assumed_start` hold. One constant
    /// is the whole guarantee, which is why these two are asserted together.
    #[test]
    fn the_assumed_clock_uses_one_base_date_on_both_ends() {
        let start = assumed_hhmm_to_rfc3339("0600", "+00:00").expect("0600 is a military time");
        let end = assumed_hhmm_to_rfc3339("1630", "+00:00").expect("1630 is a military time");
        assert_eq!(start, "2000-01-01T06:00:00+00:00");
        assert_eq!(end, "2000-01-01T16:30:00+00:00");
        assert_eq!(
            start[..10],
            end[..10],
            "the base date has to match or the ordering the author was promised is a fiction"
        );
        assert!(
            end > start,
            "and the ordering survives the trip through RFC3339"
        );
    }

    /// What `hhmm_ok` refuses, this refuses — the two are one rule, so a
    /// value the scenario composer will not send is not one the exercise form
    /// sends either.
    #[test]
    fn the_assumed_clock_reuses_the_scenarios_military_time_rule() {
        for bad in ["", "900", "2400", "10:00", "1060"] {
            assert_eq!(
                assumed_hhmm_to_rfc3339(bad, "+00:00"),
                None,
                "{bad:?} is not a military time"
            );
        }
    }

    /// THE FRAME IS CARRIED, not assumed.
    ///
    /// The server renders every instant in its own zone, so a window the
    /// console reads back carries that zone's offset; writing it in any other
    /// frame writes a DIFFERENT instant. The round trip below is the whole
    /// point: read the server's own string, write it back in the frame it
    /// stated, and the instant is the instant.
    #[test]
    fn the_window_round_trips_in_the_frame_the_server_stated() {
        let server = "2026-11-01T15:00:00+07:00";
        let offset = super::clock_offset(server).expect("the server states a zone");
        assert_eq!(offset, "+07:00");
        // The digits the console reads are the server's digits.
        let (date, hhmm) = crate::window::read_clock(server).expect("a clock the console can read");
        assert_eq!((date.as_str(), hhmm.as_str()), ("2026-11-01", "1500"));
        // And writing them back in that frame is the SAME instant.
        let written = super::actual_to_rfc3339(&date, &hhmm, &offset).expect("a stamp");
        assert_eq!(written, server);
        assert!(
            super::same_instant(&written, server),
            "the round trip is the identity"
        );
    }

    /// TWO SPELLINGS OF ONE INSTANT ARE ONE INSTANT.
    ///
    /// The server says `+07:00` and the console says `Z` for the same
    /// moment. Comparing the STRINGS would call that a change, and the
    /// write that followed would move the exercise by the difference.
    #[test]
    fn two_spellings_of_one_instant_are_one_instant() {
        assert!(super::same_instant(
            "2026-11-01T15:00:00+07:00",
            "2026-11-01T08:00:00Z"
        ));
        assert!(super::same_instant(
            "2026-11-01T08:00:00Z",
            "2026-11-01T08:00:00Z"
        ));
        assert!(!super::same_instant(
            "2026-11-01T15:00:00+07:00",
            "2026-11-01T09:00:00Z"
        ));
        // A stamp the console cannot read falls back to the string compare:
        // it has no better opinion, and refusing to compare is not one.
        assert!(super::same_instant("not a stamp", "not a stamp"));
        assert!(!super::same_instant("not a stamp", "also not a stamp"));
    }

    /// THE CLIENT'S OWN ZONE IS A FACT THE CONSOLE HAS.
    ///
    /// The question is never whether the machine's zone can be read — it can,
    /// and `chrono::Local` is already how the calendar decides what day
    /// "today" is. The question is which frame an instant is written in, and
    /// this pins the default: the client's own zone, until the server
    /// states one.
    #[test]
    fn the_client_knows_its_own_zone() {
        let offset = super::local_offset();
        assert!(
            offset.len() == 6 && (offset.starts_with('+') || offset.starts_with('-')),
            "{offset} is not an RFC3339 offset"
        );
        // And it is a well-formed one, so it can be written with.
        assert!(super::actual_to_rfc3339("2026-11-01", "0800", &offset).is_some());
    }

    /// The real window is a date and two times, and BOTH halves are checked:
    /// a well-formed time on a nonsense date is still a request the field
    /// rejects, which is the failure this check exists to catch.
    #[test]
    fn the_real_window_refuses_a_bad_date_or_a_bad_time() {
        assert_eq!(
            actual_to_rfc3339("2026-11-01", "0800", "+00:00").as_deref(),
            Some("2026-11-01T08:00:00+00:00")
        );
        for bad_date in [
            "",
            "2026-11",
            "01/11/2026",
            "2026-13-01",
            "2026-00-10",
            "2026-02-30",
            "1900-02-29",
            "2026-11-31",
        ] {
            assert_eq!(
                actual_to_rfc3339(bad_date, "0800", "+00:00"),
                None,
                "{bad_date:?} is not a calendar date"
            );
        }
        // And the leap rule is real in both directions, because a check that
        // only ever says no is indistinguishable from no check.
        assert!(actual_to_rfc3339("2024-02-29", "0800", "+00:00").is_some());
        assert!(actual_to_rfc3339("2000-02-29", "0800", "+00:00").is_some());
        assert!(actual_to_rfc3339("2100-02-29", "0800", "+00:00").is_none());

        for bad_time in ["", "800", "2400", "08:00"] {
            assert_eq!(
                actual_to_rfc3339("2026-11-01", bad_time, "+00:00"),
                None,
                "{bad_time:?} is not a military time"
            );
        }
    }

    /// Both wire values parse, and nothing else does. The refusal is the point
    /// of the test: an unrecognised pace is the case that decides whether the
    /// readiness declaration applies, so it has to be a distinct answer rather
    /// than a silently mapped default.
    #[test]
    fn a_pace_parses_the_two_wire_values_and_nothing_else() {
        assert_eq!(GamePace::parse("standard"), Some(GamePace::Standard));
        assert_eq!(GamePace::parse("fast"), Some(GamePace::Fast));
        for bad in ["", "FAST", "Standard", "quick", "standard ", "1"] {
            assert_eq!(GamePace::parse(bad), None, "{bad:?} is not a pace");
        }
    }

    /// The direction that matters: an unknown pace must land on the value
    /// that REQUIRES the declaration. Guessing the other way would waive a
    /// ceremony gate on a version skew, and the failure is an exercise
    /// starting while half the exercise side is still reading the brief.
    #[test]
    fn an_unknown_pace_fails_closed_onto_the_ceremony() {
        let unknown = GamePace::parse("turbo");
        assert!(unknown.is_none(), "an unknown pace is not a pace at all");
        assert!(
            GamePace::Standard.requires_readiness_declaration(),
            "standard is the ceremony-applying value, so an unknown one falls here"
        );
        assert!(!GamePace::Fast.requires_readiness_declaration());
    }

    /// Wire spelling round-trips through the parser, because the two are the
    /// only place the vocabulary lives. A `wire` that drifts from `parse` is a
    /// write the server rejects with a 422.
    #[test]
    fn a_written_pace_reads_back_as_itself() {
        for p in [GamePace::Standard, GamePace::Fast] {
            assert_eq!(GamePace::parse(p.wire()), Some(p));
        }
    }

    /// The roster is wrapped on the wire, and the wrapper is the whole bug.
    ///
    /// `as_array()` on `{"participants": [...]}` is None, so a seated game
    /// rendered as an empty one and nothing said so. Asserted against the
    /// server's real envelope AND the bare array, because the write paths
    /// (`add_participant` and friends) answer with the same wrapper and both
    /// shapes have been seen on this client.
    #[test]
    fn a_wrapped_roster_reads_as_its_rows() {
        let row = serde_json::json!({
            "id_user": 4,
            "user_name": "Super User",
            "id_game_role": 18,
            "role_name": "Game Master",
            "is_judge_side": false,
            "is_ready": false,
            "joined_at": "2026-10-03T23:20:00+07:00"
        });
        let wrapped = serde_json::json!({ "participants": [row.clone()] });
        let bare = serde_json::json!([row]);

        for shape in [wrapped, bare] {
            let roster = MinosMaster::parse_roster(shape.clone()).expect("the roster decodes");
            assert_eq!(roster.len(), 1, "shape {shape}");
            assert_eq!(roster[0].user_id, 4);
            assert_eq!(roster[0].role_name, "Game Master");
            assert!(roster[0].joined_at.is_some(), "a joined_at is a fact");
        }
    }

    /// An answer that is neither shape is a decode failure, not an empty
    /// roster. The old empty fallback made a seated game look unseated.
    #[test]
    fn an_unrecognised_roster_envelope_is_refused() {
        assert!(MinosMaster::parse_roster(serde_json::json!({})).is_err());
        assert!(MinosMaster::parse_roster(serde_json::json!(null)).is_err());
    }

    #[test]
    fn a_roster_row_without_a_user_id_is_refused() {
        let wrapped = serde_json::json!({
            "participants": [{ "user_name": "No Id", "id_game_role": 18 }]
        });
        assert!(MinosMaster::parse_roster(wrapped).is_err());
    }

    /// Older roster answers spelled the field `callsign`; the typed row keeps
    /// accepting that alias, because a dropped call sign is a seat with no
    /// name on the net.
    #[test]
    fn a_callsign_alias_still_names_the_seat() {
        let wrapped = serde_json::json!({
            "participants": [{
                "id_user": 4,
                "user_name": "Super User",
                "id_game_role": 18,
                "role_name": "Game Master",
                "callsign": "OVERLORD"
            }]
        });
        let roster = MinosMaster::parse_roster(wrapped).expect("the alias decodes");
        assert_eq!(roster[0].call_sign, "OVERLORD");
    }

    // ── Deployed-unit reads: speeds, capacities, embarkations ──────────

    #[test]
    fn unit_speeds_parse_every_medium_with_default_flag() {
        let data = serde_json::json!({
            "id_unit": 42,
            "name": "KRI Ahmad Yani",
            "movement_domain": "Sea",
            "speeds": [
                {
                    "medium": "Sea",
                    "medium_id_name": "Laut",
                    "is_default": true,
                    "speed_max_ms": 15.4,
                    "speed_max_kn": 29.9,
                    "speed_cruise_ms": 7.7,
                    "speed_cruise_kn": 15.0,
                    "turn_rate_max_deg_s": 3.5
                },
                {
                    "medium": "Land",
                    "medium_id_name": "Darat",
                    "is_default": false,
                    "speed_max_ms": null,
                    "speed_max_kn": null,
                    "speed_cruise_ms": null,
                    "speed_cruise_kn": null,
                    "turn_rate_max_deg_s": null
                }
            ]
        });
        let speeds = MinosMaster::parse_unit_speeds(data, 42).expect("the speed answer decodes");
        assert_eq!(speeds.id_unit, 42);
        assert_eq!(speeds.name, "KRI Ahmad Yani");
        assert_eq!(speeds.movement_domain, "Sea");
        assert_eq!(speeds.speeds.len(), 2);
        assert_eq!(speeds.speeds[0].medium, "Sea");
        assert!(speeds.speeds[0].is_default);
        assert_eq!(speeds.speeds[0].speed_max_kn, Some(29.9));
        assert_eq!(speeds.speeds[1].medium, "Land");
        assert!(!speeds.speeds[1].is_default);
        assert_eq!(speeds.speeds[1].speed_max_kn, None);
    }

    #[test]
    fn unit_speeds_without_a_list_is_an_empty_table() {
        let speeds = MinosMaster::parse_unit_speeds(serde_json::json!({ "id_unit": 7 }), 7)
            .expect("an absent list is no published speed");
        assert_eq!(speeds.id_unit, 7);
        assert!(speeds.speeds.is_empty());
    }

    #[test]
    fn a_speed_answer_must_name_the_hull_it_belongs_to() {
        assert!(
            MinosMaster::parse_unit_speeds(serde_json::json!({ "id_unit": 8, "speeds": [] }), 7)
                .is_err(),
            "a table for another hull is not this hull's table"
        );
        assert!(
            MinosMaster::parse_unit_speeds(serde_json::json!({ "speeds": [] }), 7).is_err(),
            "an answer without its hull id cannot be verified"
        );
        assert!(
            MinosMaster::parse_unit_speeds(
                serde_json::json!({ "id_unit": 7, "speeds": [{ "speed_max_kn": 12.0 }] }),
                7
            )
            .is_err(),
            "a speed row without a medium cannot be chosen"
        );
    }

    /// An order names no medium, so the helm's ceiling is the entry Minos
    /// judges it in: the default first, the movement domain next, and a sole
    /// published entry last. An amphibious hull has two left and no default,
    /// and the console must not pick one for the server.
    #[test]
    fn the_judged_speed_entry_is_the_one_an_order_names_none_in() {
        let entry = |medium: &str, default: bool, max: Option<f64>| {
            serde_json::json!({
                "medium": medium,
                "medium_id_name": medium,
                "is_default": default,
                "speed_max_kn": max,
            })
        };
        // The default wins even when the hull's domain names another entry.
        let default_wins = MinosMaster::parse_unit_speeds(
            serde_json::json!({
                "id_unit": 1,
                "movement_domain": "Sea",
                "speeds": [
                    entry("Air", true, Some(100.0)),
                    entry("Sea", false, Some(30.0)),
                ]
            }),
            1,
        )
        .expect("the speed answer decodes");
        assert_eq!(
            default_wins.judged().map(|entry| entry.medium.as_str()),
            Some("Air"),
            "the default is the entry the server judges"
        );
        // No default: the hull's own domain.
        let by_domain = MinosMaster::parse_unit_speeds(
            serde_json::json!({
                "id_unit": 2,
                "movement_domain": "Sea",
                "speeds": [
                    entry("Land", false, Some(40.0)),
                    entry("Sea", false, Some(30.0)),
                ]
            }),
            2,
        )
        .expect("the speed answer decodes");
        assert_eq!(
            by_domain.judged().map(|entry| entry.medium.as_str()),
            Some("Sea")
        );
        // No default and no domain match: only a sole entry is unambiguous.
        let sole = MinosMaster::parse_unit_speeds(
            serde_json::json!({
                "id_unit": 3,
                "movement_domain": "Amphibious",
                "speeds": [
                    entry("Land", false, Some(40.0)),
                    entry("Sea", false, None),
                ]
            }),
            3,
        )
        .expect("the speed answer decodes");
        assert_eq!(
            sole.judged().map(|entry| entry.medium.as_str()),
            Some("Land")
        );
        let two = MinosMaster::parse_unit_speeds(
            serde_json::json!({
                "id_unit": 4,
                "movement_domain": "Amphibious",
                "speeds": [
                    entry("Land", false, Some(40.0)),
                    entry("Sea", false, Some(30.0)),
                ]
            }),
            4,
        )
        .expect("the speed answer decodes");
        assert!(
            two.judged().is_none(),
            "an amphibious hull must name the medium"
        );
    }

    #[test]
    fn capacities_parse_level_id_and_max() {
        let data = serde_json::json!({
            "capacities": [
                { "level": "class", "id_level": 555, "max_aboard": 4 },
                { "level": "type", "id_level": 3321, "max_aboard": 2 }
            ]
        });
        let caps = MinosMaster::parse_capacities(data).expect("the capacity answer decodes");
        assert_eq!(caps.len(), 2);
        assert_eq!(caps[0].level, "class");
        assert_eq!(caps[0].id_level, 555);
        assert_eq!(caps[0].max_aboard, 4);
        assert_eq!(caps[1].level, "type");
        assert_eq!(caps[1].id_level, 3321);
        assert_eq!(caps[1].max_aboard, 2);

        assert!(
            MinosMaster::parse_capacities(serde_json::json!({
                "capacities": [{ "id_level": 555, "max_aboard": 4 }]
            }))
            .is_err(),
            "a complement without its level cannot be resolved"
        );
        assert!(
            MinosMaster::parse_capacities(serde_json::json!({
                "capacities": [{ "level": "class", "id_level": 555 }]
            }))
            .is_err(),
            "a complement without its ceiling is not a limit"
        );
        assert!(MinosMaster::parse_capacities(serde_json::json!({}))
            .expect("an absent list is no declared complement")
            .is_empty());
    }

    #[test]
    fn embarkation_candidates_parse_units_list() {
        let data = serde_json::json!({
            "units": [
                { "id": 9987, "name": "KRI Heli", "hull_number": "H-01", "class_name": "AS565" }
            ]
        });
        let units =
            MinosMaster::parse_embarkation_units(data).expect("the candidate answer decodes");
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].id, 9987);
        assert_eq!(units[0].name, "KRI Heli");
        assert_eq!(units[0].hull_number, "H-01");
        assert_eq!(units[0].class_name, "AS565");

        assert!(
            MinosMaster::parse_embarkation_units(serde_json::json!({
                "units": [{ "name": "KRI Heli" }]
            }))
            .is_err(),
            "a candidate without an id cannot be attached"
        );
    }

    #[test]
    fn embarkation_result_parses_units_and_over_capacity() {
        let data = serde_json::json!({
            "units": [
                { "id": 9335, "name": "KRI Heli", "hull_number": "H-01", "class_name": "AS565" }
            ],
            "over_capacity": [
                { "level": "type", "id_level": 5322, "max_aboard": 4, "would_hold": 5 }
            ]
        });
        let result =
            MinosMaster::parse_embarkation_result(data).expect("the attach answer decodes");
        assert_eq!(result.units.len(), 1);
        assert_eq!(result.units[0].id, 9335);
        assert_eq!(result.over_capacity.len(), 1);
        assert_eq!(result.over_capacity[0].level, "type");
        assert_eq!(result.over_capacity[0].max_aboard, 4);
        assert_eq!(result.over_capacity[0].would_hold, 5);

        assert!(
            MinosMaster::parse_embarkation_result(serde_json::json!({
                "units": [],
                "over_capacity": [{ "level": "type", "id_level": 5322, "max_aboard": 4 }]
            }))
            .is_err(),
            "a warning without its would-hold count says nothing"
        );
        assert!(
            MinosMaster::parse_embarkation_result(serde_json::json!({
                "units": [{ "name": "KRI Heli" }]
            }))
            .is_err(),
            "a returned piece without an id cannot be drawn"
        );
    }

    #[test]
    fn asset_groups_require_their_id_and_count() {
        let groups = MinosMaster::parse_asset_groups(serde_json::json!([
            { "id": 2, "name": "Sea", "id_name": "Aset Laut", "hull_count": 88 }
        ]))
        .expect("the asset groups decode");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, 2);
        assert_eq!(groups[0].name, "Sea");
        assert_eq!(groups[0].id_name, "Aset Laut");
        assert_eq!(groups[0].hull_count, 88);

        assert!(
            MinosMaster::parse_asset_groups(serde_json::json!([
                { "name": "Sea", "hull_count": 88 }
            ]))
            .is_err(),
            "an asset group without an id cannot be a tab"
        );
        assert!(
            MinosMaster::parse_asset_groups(serde_json::json!([
                { "id": 2, "name": "Sea" }
            ]))
            .is_err(),
            "a silent zero would count a tab that was never counted"
        );
    }

    #[test]
    fn service_branch_counts_require_their_id_and_count() {
        let branches = MinosMaster::parse_service_branch_counts(serde_json::json!([
            { "id": 3, "name": "Navy", "id_name": "TNI AL", "hull_count": 42 }
        ]))
        .expect("the branch counts decode");
        assert_eq!(branches[0].id, 3);
        assert_eq!(branches[0].hull_count, 42);

        assert!(
            MinosMaster::parse_service_branch_counts(serde_json::json!([
                { "id": 3, "name": "Navy" }
            ]))
            .is_err(),
            "a branch without its count is not a tally"
        );
    }

    #[test]
    fn echelon_levels_sort_by_rank_and_require_id_and_rank() {
        let levels = MinosMaster::parse_echelon_levels(serde_json::json!([
            { "id": 3, "name": "Gugus", "echelon_rank": 30 },
            { "id": 1, "name": "Unsur", "echelon_rank": 10 },
            { "id": 2, "name": "Satuan Tugas", "echelon_rank": 20 }
        ]))
        .expect("the echelon vocabulary decodes");
        assert_eq!(
            levels.iter().map(|level| level.id).collect::<Vec<_>>(),
            vec![1, 2, 3],
            "rank orders the vocabulary, not the wire order"
        );

        assert!(
            MinosMaster::parse_echelon_levels(serde_json::json!([
                { "name": "Unlevelled", "echelon_rank": 10 }
            ]))
            .is_err(),
            "a level without an id cannot be named by a node"
        );
        assert!(
            MinosMaster::parse_echelon_levels(serde_json::json!([
                { "id": 1, "name": "Unlevelled" }
            ]))
            .is_err(),
            "a defaulted rank would reorder the tree silently"
        );
    }

    #[test]
    fn embarked_unit_carries_the_hosts_permission() {
        let data = serde_json::json!({
            "units": [
                { "id": 1503, "name": "Heli", "hull_number": "H-01", "class_name": "AS565", "is_cleared": false, "cleared_at": serde_json::Value::Null },
                { "id": 6523, "name": "Boat", "hull_number": "B-02", "class_name": "RHIB", "is_cleared": true, "cleared_at": "2016-01-31T13:01:33.786Z" }
            ],
            "over_capacity": []
        });
        let units = MinosMaster::parse_embarked_units(data).expect("the contents answer decodes");
        assert_eq!(units.len(), 2);
        assert!(!units[0].is_cleared, "aboard means no orders until cleared");
        assert!(units[1].is_cleared, "a cleared piece may act");
        assert_eq!(
            units[1].cleared_at.as_deref(),
            Some("2016-01-31T13:01:33.786Z")
        );
        // A CMS answer carries no clearance — absence reads as aboard,
        // never as permission.
        let bare = serde_json::json!({ "units": [{ "id": 7 }] });
        let parsed = MinosMaster::parse_embarked_units(bare).expect("the bare answer decodes");
        assert!(!parsed[0].is_cleared);
        assert!(
            MinosMaster::parse_embarked_units(serde_json::json!({
                "units": [{ "name": "Heli" }]
            }))
            .is_err(),
            "an embarked piece without an id cannot be addressed"
        );
    }

    #[test]
    fn current_step_names_the_step_in_play_and_the_one_asking() {
        let data = serde_json::json!({
            "assumed_time": "1990-06-10T12:25:28.780Z",
            "current": {
                "scenario": { "id": 7883, "title": "Plot" },
                "step": { "id": 5317, "content": "Sail", "window_end_at": serde_json::Value::Null },
                "run": { "state": "playing", "assumed_start": "1950-03-20T03:05:48.037Z" }
            },
            "asking": {
                "scenario": { "id": 3990, "title": "Next plot" },
                "step": { "id": 9689, "content": "Hold", "window_end_at": serde_json::Value::Null },
                "required": 3,
                "outstanding": 1,
                "you": { "ready": false, "via": { "kind": "hull", "id": 9683, "name": "KRI A" } }
            }
        });
        let view = MinosMaster::parse_current_step(data).expect("the current-step answer decodes");
        let current = view.current.expect("the step in play is named");
        assert_eq!(current.step.content, "Sail");
        assert_eq!(current.state, "playing");
        let asking = view.asking.expect("the step asking this caller is named");
        assert_eq!(asking.step.content, "Hold");
        assert_eq!(asking.outstanding, 1);
        assert!(!asking.you_ready);
        assert_eq!(asking.you_via_name, "KRI A");
    }

    #[test]
    fn current_step_absent_halves_are_absences_not_empty_steps() {
        let view = MinosMaster::parse_current_step(serde_json::json!({}))
            .expect("an empty answer is two absences");
        assert!(
            view.current.is_none(),
            "between steps is a state, not an error"
        );
        assert!(
            view.asking.is_none(),
            "no step asking is the ordinary rest state"
        );
    }
}

#[cfg(test)]
mod hierarchy_write_tests {
    use super::{GamePace, GameUpdate, HierarchyNode, MinosMaster, TimeWindow};

    /// A created node reads back out of the forest the server answers
    /// with. The write and the read share one parser, and the echelon id
    /// the create named is the field a caller keeps: without it a node
    /// cannot be compared at its level or re-created against a renamed
    /// vocabulary.
    #[test]
    fn a_created_node_reads_back_with_its_echelon() {
        let forest = serde_json::json!([
            {
                "id": 41,
                "id_unit_hierarchy": 7,
                "echelon_name": "Gugus",
                "echelon_rank": 3,
                "name": "Gugus Tempur",
                "icon": "anchor",
                "note": "",
                "children": [
                    {
                        "id": 42,
                        "id_unit_hierarchy": 5,
                        "echelon_name": "Satuan Tugas",
                        "echelon_rank": 2,
                        "parent_id": 41,
                        "name": "Satgas A",
                        "icon": "",
                        "note": "",
                        "children": []
                    }
                ]
            }
        ]);
        let nodes: Vec<HierarchyNode> =
            MinosMaster::parse_hierarchy_forest(forest).expect("the forest decodes");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id, 41);
        assert_eq!(
            nodes[0].unit_hierarchy_id,
            Some(7),
            "the echelon the create named rides the node back"
        );
        assert_eq!(nodes[0].parent_id, None, "a root omits its parent");
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].unit_hierarchy_id, Some(5));
        assert_eq!(nodes[0].children[0].parent_id, Some(41));
    }

    /// A node the server sent without an echelon id still draws — the id
    /// is for the next write, not for rendering — so absence stays `None`
    /// rather than dropping the node out of the tree.
    #[test]
    fn a_node_without_an_echelon_id_is_kept() {
        let node = MinosMaster::parse_hierarchy_node(serde_json::json!({
            "id": 9,
            "name": "Unlevelled"
        }))
        .expect("an id is enough to draw a node");
        assert_eq!(node.unit_hierarchy_id, None);
        assert!(
            node.children.is_empty(),
            "a node with no children key is a leaf, not an absent subtree"
        );
    }

    /// The structural writes carry the bodies the DTO spells out. A wrong
    /// key here is a 400 from the field, so the stub asserts the shape
    /// rather than only that something was sent — and the create asserts
    /// the two omissions, a root's absent parent and a blank icon, which
    /// are the ambiguous cases the body has to get right.
    ///
    /// The clear routes carry no body at all: everything rides the path,
    /// which is why they go through the plain `delete` helper.
    #[test]
    fn the_structural_writes_send_the_dtos_bodies() {
        let server = tiny_http::Server::http("127.0.0.1:18110").expect("bind test port");
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests().take(4) {
                use std::io::Read as _;
                let (method, url) = (rq.method().as_str().to_string(), rq.url().to_string());
                let mut text = String::new();
                rq.as_reader().read_to_string(&mut text).unwrap_or(0);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let body = if method == "POST" && url.ends_with("/games/3/hierarchy") {
                    assert_eq!(
                        v["id_unit_hierarchy"].as_i64(),
                        Some(7),
                        "create names its level"
                    );
                    assert_eq!(v["name"].as_str(), Some("Gugus Tempur"));
                    assert!(
                        v.get("parent_id").is_none(),
                        "a root omits the parent rather than sending null"
                    );
                    assert!(
                        v.get("icon").is_none(),
                        "a blank icon is omitted, not sent empty"
                    );
                    r#"{"status_code":201,"message":"Created","data":[{"id":41,"id_unit_hierarchy":7,"echelon_name":"Gugus","echelon_rank":3,"name":"Gugus Tempur","icon":"","note":"","children":[]}]}"#
                } else if method == "PUT" && url.ends_with("/games/3/hierarchy/41/parent") {
                    assert_eq!(
                        v["parent_id"].as_i64(),
                        Some(19),
                        "the move names its new parent"
                    );
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                } else if method == "PUT" && url.ends_with("/games/3/hierarchy/41/commander") {
                    assert_eq!(
                        v["id_commander"].as_i64(),
                        Some(6),
                        "the appointment names the person"
                    );
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                } else if method == "PUT" && url.ends_with("/games/3/units/13/hierarchy") {
                    assert_eq!(
                        v["id_hierarchy_node"].as_i64(),
                        Some(41),
                        "placement names the node"
                    );
                    r#"{"status_code":200,"message":"Successfull","data":[]}"#
                } else {
                    panic!("unexpected request: {method} {url}");
                };
                let _ = rq.respond(tiny_http::Response::from_string(body));
            }
        });
        let master = MinosMaster::new("http://127.0.0.1:18110/api/v1").expect("client builds");
        let created = master
            .hierarchy_create_node("AT", 3, 7, "Gugus Tempur", None, "", "")
            .expect("create answers the forest");
        assert_eq!(
            created.len(),
            1,
            "the create answer is the tree, not the node"
        );
        assert_eq!(created[0].unit_hierarchy_id, Some(7));
        master.hierarchy_move_node("AT", 3, 41, 19).expect("move");
        master
            .hierarchy_set_commander("AT", 3, 41, 6)
            .expect("appoint");
        master.game_unit_place("AT", 3, 13, 41).expect("place");
    }

    /// THE TERMS PATCH CARRIES ONLY WHAT MOVED.
    ///
    /// The planning phase's ESSENTIALS form writes the exercise's name, pace
    /// and prose as ONE partial edit, and a field nobody touched must be
    /// ABSENT from the body rather than present and empty: Minos reads an
    /// empty string as "clear this", so a form that restated the fields the
    /// server already holds would blank the ones the operator never opened.
    ///
    /// The window rides in the same body, one key at a time, for the reason
    /// `update_game`'s own doc gives: the server merges the clock keys
    /// separately and checks each against the start already on the game.
    #[test]
    fn the_terms_patch_carries_only_what_moved() {
        let server = tiny_http::Server::http("127.0.0.1:18111").expect("bind test port");
        std::thread::spawn(move || {
            let mut rq = server.incoming_requests().next().expect("one request");
            use std::io::Read as _;
            assert_eq!(rq.method().as_str(), "PATCH");
            assert!(
                rq.url().ends_with("/games/9"),
                "the held game: {}",
                rq.url()
            );
            let mut text = String::new();
            rq.as_reader().read_to_string(&mut text).unwrap_or(0);
            let v: serde_json::Value = serde_json::from_str(&text).expect("a JSON body");
            assert_eq!(v["name"].as_str(), Some("Renamed"));
            assert_eq!(v["pace"].as_str(), Some("fast"));
            assert!(
                v.get("purpose").is_none(),
                "a field nobody moved is absent, not empty"
            );
            assert!(v.get("description").is_none());
            assert!(v.get("target").is_none());
            assert_eq!(
                v["actual_start"].as_str(),
                Some("2026-11-01T08:00:00+00:00")
            );
            let body = r#"{"status_code":200,"message":"Successfull","data":{"id":9,"name":"Renamed","mode":"maneuver","state":"planning","pace":"fast"}}"#;
            let _ = rq.respond(tiny_http::Response::from_string(body));
        });
        let master = MinosMaster::new("http://127.0.0.1:18111/api/v1").expect("client builds");
        let update = GameUpdate {
            name: Some("Renamed".into()),
            pace: Some(GamePace::Fast),
            window: TimeWindow {
                actual_start: Some("2026-11-01T08:00:00+00:00".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let detail = master
            .update_game("AT", 9, &update)
            .expect("the patch answers the detail");
        assert_eq!(detail.name, "Renamed");
        assert_eq!(detail.pace, Some(GamePace::Fast));
    }
}

#[cfg(test)]
mod addressing_tests {
    use super::{MinosMaster, MsgAddressee};

    /// The answer as the server publishes it: where a telegram comes from, a
    /// reachable post with the CCs its chain obliges, and a post it cannot
    /// reach with the sentence to act on. Every field is read; nothing is
    /// dropped.
    #[test]
    fn the_addressing_answer_carries_origin_chain_and_breaks() {
        let v = serde_json::json!({
            "origin": { "kind": "hull", "id": 6, "name": "KRI Alpha" },
            "addressees": [{
                "id_user": 21,
                "call_sign": "BRAVO-1",
                "post": { "kind": "node", "id": 3, "name": "Gugus Tempur" },
                "required_cc": [{
                    "id_user": 12,
                    "call_sign": "OSCAR-9",
                    "post": { "kind": "node", "id": 2, "name": "Koarmada" }
                }]
            }],
            "blocked": [{
                "post": { "kind": "node", "id": 4, "name": "Gugus Udara" },
                "reason": "uncommanded",
                "detail": "This post has a force under it and nobody appointed to order it."
            }]
        });
        let address = MinosMaster::parse_addressing(v).expect("the addressing answer decodes");

        let origin = address.origin.expect("the origin is the post it speaks from");
        assert_eq!((origin.kind.as_str(), origin.id), ("hull", 6));
        assert_eq!(origin.name, "KRI Alpha");

        assert_eq!(address.addressees.len(), 1);
        let person = &address.addressees[0];
        assert_eq!(person.user_id, 21);
        assert_eq!(person.call_sign, "BRAVO-1");
        assert_eq!(person.post.as_ref().map(|p| p.name.as_str()), Some("Gugus Tempur"));

        // The required CC is the post the chain passes through, and its
        // commander is who the send must copy.
        let cc: &MsgAddressee = &person.required_cc[0];
        assert_eq!(cc.user_id, 12);
        assert_eq!(cc.call_sign, "OSCAR-9");
        assert!(cc.required_cc.is_empty(), "a co-addressee obliges no further copy");

        assert_eq!(address.blocked.len(), 1);
        assert_eq!(address.blocked[0].reason, "uncommanded");
        assert!(address.blocked[0].detail.starts_with("This post has a force"));
    }

    /// `blocked` is always an array and `required_cc` may be absent; an
    /// answer with neither is a reachable list with no copies owed, not a
    /// failed read.
    #[test]
    fn an_answer_without_breaks_or_copies_is_a_direct_chain() {
        let v = serde_json::json!({
            "origin": { "kind": "node", "id": 1, "name": "Markas" },
            "addressees": [{
                "id_user": 5,
                "call_sign": "ALPHA-1",
                "post": { "kind": "node", "id": 2, "name": "Satgas" }
            }],
            "blocked": []
        });
        let address = MinosMaster::parse_addressing(v).expect("a direct chain decodes");
        assert!(address.addressees[0].required_cc.is_empty());
        assert!(address.blocked.is_empty());
    }

    /// A refusal answer carries an error envelope rather than this payload.
    /// Once the envelope has succeeded, a body with neither required list is
    /// not an empty chain; it is a decode failure the surface can report.
    #[test]
    fn a_body_that_is_not_the_shape_is_refused() {
        assert!(MinosMaster::parse_addressing(serde_json::json!({ "oops": true })).is_err());
    }
}

#[cfg(test)]
mod typed_wire_tests {
    use super::{GameReadinessView, MinosMaster};

    #[test]
    fn the_clock_answer_decodes_with_its_rate_history() {
        let clock = MinosMaster::parse_clock(serde_json::json!({
            "state": "running",
            "actual_start": "2026-11-25T08:00:00+00:00",
            "assumed_start": "2026-11-25T08:00:00+00:00",
            "assumed_now": "2026-11-25T08:02:00+00:00",
            "time_factor": 2.0,
            "accepting_actions": true,
            "running": true,
            "segments": [{
                "factor": 2.0,
                "effective_from": "2026-11-25T08:00:00+00:00",
                "source": "resume"
            }]
        }))
        .expect("the clock answer decodes");

        assert_eq!(clock.time_factor, 2.0);
        assert!(clock.accepting_actions && clock.running);
        assert_eq!(clock.segments[0].source, "resume");
    }

    #[test]
    fn a_clock_without_its_rate_is_refused() {
        let missing_rate = serde_json::json!({
            "state": "running",
            "accepting_actions": true,
            "running": true,
            "segments": []
        });
        assert!(MinosMaster::parse_clock(missing_rate).is_err());
    }

    #[test]
    fn readiness_decodes_the_servers_verdict() {
        let readiness = crate::backend::decode::<GameReadinessView>(serde_json::json!({
            "can_execute": false,
            "blockers": ["2 participants have not declared themselves ready"],
            "fast": false
        }))
        .expect("the readiness answer decodes");

        assert!(!readiness.can_execute);
        assert!(readiness.names_readiness());
        assert!(!readiness.fast);
    }

    #[test]
    fn readiness_without_a_verdict_is_refused() {
        let missing_verdict = serde_json::json!({ "fast": true });
        assert!(crate::backend::decode::<GameReadinessView>(missing_verdict).is_err());
    }
}

#[cfg(test)]
mod unit_and_placement_tests {
    use super::MinosMaster;

    #[test]
    fn a_unit_row_carries_all_three_embarkation_relations() {
        let units = MinosMaster::parse_units(serde_json::json!([{
            "id_unit": 13,
            "unit_name": "KRI Alpha",
            "hull_number": "355",
            "unit_class_name": "Sigma",
            "id_commander": 7,
            "commander_name": "Budi",
            "id_hierarchy_node": 3,
            "id_host": 9,
            "host_name": "KRI Host",
            "register_host_id": 10,
            "register_host_name": "KRI Register Host",
            "register_contents": [{
                "id_unit": 21,
                "unit_name": "KRI Boat",
                "hull_number": "21",
                "in_game": true,
                "id_host": 13,
                "host_name": "KRI Alpha"
            }]
        }]))
        .expect("the unit rows decode");

        let unit = &units[0];
        assert_eq!(unit.unit_id, 13);
        assert_eq!(unit.class_name, "Sigma");
        assert_eq!(unit.host, Some(9), "where the piece IS");
        assert_eq!(unit.register_host, Some(10), "where the register says it belongs");
        assert_eq!(unit.register_contents[0].unit_id, 21);
        assert!(unit.register_contents[0].in_game);
    }

    #[test]
    fn a_unit_without_an_id_is_refused() {
        let no_id = serde_json::json!([{ "unit_name": "No Id" }]);
        assert!(MinosMaster::parse_units(no_id).is_err());
    }

    #[test]
    fn placements_decode_with_the_servers_gate_counters() {
        let list = MinosMaster::parse_placements(serde_json::json!({
            "placements": [{
                "id_unit": 13,
                "latitude": -5.92,
                "longitude": 106.92
            }],
            "placed": 1,
            "unplaced": 2,
            "ready": false
        }))
        .expect("the placement view decodes");

        assert_eq!(list.placed, 1);
        assert_eq!(list.unplaced, 2);
        assert!(!list.ready);
        assert_eq!(list.placements[0].unit_id, 13);
        assert_eq!(list.placements[0].latitude, -5.92);
    }

    #[test]
    fn a_placement_without_coordinates_is_refused() {
        let no_coordinates = serde_json::json!({
            "placements": [{ "id_unit": 13 }],
            "placed": 1,
            "unplaced": 0,
            "ready": false
        });
        assert!(MinosMaster::parse_placements(no_coordinates).is_err());
    }
}

#[cfg(test)]
mod inbox_wire_tests {
    use super::{HelperCatalogueWire, InboxMsgWire, MsgDegreeWire};

    fn message(v: serde_json::Value) -> super::InboxMsg {
        crate::backend::decode::<InboxMsgWire>(v)
            .expect("the message decodes")
            .into_message()
    }

    #[test]
    fn a_message_carries_its_classification_sender_degree_and_receipts() {
        let msg = message(serde_json::json!({
            "id": 44,
            "id_game": 9,
            "kind": "telegram",
            "classification": {
                "code": "RAHASIA",
                "label": "Rahasia",
                "border_color": "#ff0000"
            },
            "sender": {
                "assumed_role": { "id": 7, "name": "OVERLORD" },
                "author": { "id": 4, "name": "Real Author" }
            },
            "broadcast": false,
            "content": "hold the strait",
            "id_degree": 2,
            "degree": { "id": 2, "name": "SEGERA" },
            "id_reply_to": 41,
            "assumed_at": "2026-11-25T08:00:00Z",
            "created_at": "2026-11-25T08:00:01Z",
            "recipients": [{
                "id_user": 5,
                "kind": "to",
                "read_at": "2026-11-25T08:02:00Z",
                "deleted": false
            }]
        }));

        assert_eq!(msg.id, 44);
        assert_eq!(msg.game_id, 9);
        assert_eq!(msg.class_code, "RAHASIA");
        assert_eq!(msg.sender, "OVERLORD", "the assumed identity wins");
        assert_eq!(msg.assumed_role_id, Some(7));
        assert_eq!(msg.author_id, Some(4));
        assert_eq!(msg.author_name.as_deref(), Some("Real Author"));
        assert_eq!(msg.degree_name, "SEGERA");
        assert_eq!(msg.reply_to, Some(41));
        assert_eq!(msg.recipients[0].user_id, 5);
        assert!(msg.recipients[0].read_at.is_some());
    }

    #[test]
    fn a_message_with_no_visible_sender_is_not_nameless() {
        let msg = message(serde_json::json!({ "id": 44 }));
        assert_eq!(msg.sender, "unknown sender");
        assert_eq!(msg.kind, "");
        assert_eq!(msg.class_code, "");
    }

    #[test]
    fn a_message_or_recipient_without_its_id_is_refused() {
        assert!(crate::backend::decode::<InboxMsgWire>(serde_json::json!({})).is_err());

        let bad_recipient = serde_json::json!({
            "id": 44,
            "recipients": [{ "kind": "to" }]
        });
        assert!(crate::backend::decode::<InboxMsgWire>(bad_recipient).is_err());
    }

    #[test]
    fn the_degree_catalogue_decodes_from_the_helpers_block() {
        let helpers = crate::backend::decode::<HelperCatalogueWire>(serde_json::json!({
            "helpers": {
                "message_degrees": [
                    { "id": 1, "name": "BIASA", "id_name": "Biasa" },
                    { "id": 2, "name": "SEGERA", "id_name": "Segera" }
                ]
            }
        }))
        .expect("the helpers block decodes");

        let degrees: Vec<_> = helpers
            .helpers
            .message_degrees
            .into_iter()
            .map(MsgDegreeWire::into_degree)
            .collect();
        assert_eq!(degrees.len(), 2);
        assert_eq!(degrees[1].name, "SEGERA");
        assert_eq!(degrees[1].label, "Segera");
    }
}

#[cfg(test)]
mod scenario_runtime_tests {
    use super::MinosMaster;

    #[test]
    fn current_step_carries_the_callers_own_command_and_via() {
        let view = MinosMaster::parse_current_step(serde_json::json!({
            "assumed_time": "1990-06-10T12:25:28Z",
            "current": {
                "scenario": { "id": 7, "title": "Plot" },
                "step": {
                    "id": 9,
                    "kind": "orders",
                    "content": "Sail",
                    "substeps": [{
                        "id": 11,
                        "content": "take station",
                        "via": { "kind": "hull", "id": 13, "name": "KRI Alpha" }
                    }]
                },
                "run": { "state": "playing", "assumed_start": "1990-06-10T12:00:00Z" }
            }
        }))
        .expect("the current-step answer decodes");

        let current = view.current.expect("the step in play");
        assert_eq!(current.step.id, 9);
        assert_eq!(current.step.substeps[0].via_id, 13);
        assert_eq!(current.step.substeps[0].via_name, "KRI Alpha");
        assert_eq!(current.state, "playing");
    }

    #[test]
    fn a_current_step_command_without_via_is_refused() {
        let bad = serde_json::json!({
            "current": {
                "scenario": { "id": 7 },
                "step": { "id": 9, "substeps": [{ "id": 11, "content": "x" }] },
                "run": {}
            }
        });
        assert!(MinosMaster::parse_current_step(bad).is_err());
    }

    #[test]
    fn step_related_reads_posts_and_personnel() {
        let related = MinosMaster::parse_step_related(serde_json::json!({
            "related": [{ "kind": "node", "id": 3, "name": "Gugus" }],
            "personnel": [{ "id_user": 5, "call_sign": "ALPHA" }]
        }))
        .expect("the related list decodes");
        assert_eq!(related.posts[0].name, "Gugus");
        assert_eq!(related.personnel[0].user_id, 5);
    }

    #[test]
    fn step_readiness_and_run_require_their_verdicts_and_ids() {
        let readiness = MinosMaster::parse_step_readiness(serde_json::json!({
            "may_start": true,
            "reason": "",
            "related": 1,
            "required": 1,
            "ready": 1,
            "outstanding": 0,
            "excluded": 0,
            "personnel": [{ "id_user": 5, "call_sign": "ALPHA", "is_ready": true, "asked": true }]
        }))
        .expect("the readiness answer decodes");
        assert!(readiness.may_start);
        assert_eq!(readiness.personnel[0].user_id, 5);

        assert!(MinosMaster::parse_step_readiness(serde_json::json!({ "related": 1 })).is_err());

        let run = MinosMaster::parse_step_run(serde_json::json!({
            "id": 21, "id_scenario": 7, "id_step": 9, "epoch": 2,
            "state": "playing", "outstanding_at_start": 1
        }))
        .expect("the step run decodes");
        assert_eq!(run.step_id, 9);
        assert_eq!(run.epoch, 2);
        assert!(MinosMaster::parse_step_run(serde_json::json!({ "state": "playing" })).is_err());
    }

    #[test]
    fn a_rewind_carries_the_attempts_it_erased() {
        let rewind = MinosMaster::parse_step_rewind(serde_json::json!({
            "step": 9, "run": 21, "abandoned_attempt": 2, "attempt": 3,
            "erased_orders": 4, "erased_reports": 1, "erased_telegrams": 2,
            "erased_judgements": 0, "erased_steps": 1
        }))
        .expect("the rewind answer decodes");
        assert_eq!(rewind.step_id, 9);
        assert_eq!(rewind.run_id, 21);
        assert_eq!(rewind.erased_orders, 4);
    }
}

#[cfg(test)]
mod seat_identity_tests {
    use super::MinosMaster;

    #[test]
    fn a_role_row_without_an_id_is_refused() {
        let bad = serde_json::json!([{ "name": "Commando", "id_name": "Kommando" }]);
        let err = MinosMaster::parse_game_roles(bad).expect_err("a role needs its id");
        assert!(
            err.to_string().contains("id"),
            "the failure names the missing id: {err}"
        );
    }

    #[test]
    fn role_books_read_bare_and_wrapped_and_refuse_an_unknown_wrapper() {
        let bare = MinosMaster::parse_game_roles(serde_json::json!([
            { "id": 11, "name": "Commando", "id_name": "Kommando" },
            { "id": 14, "name": "Referee", "id_name": "Wasit", "is_judge_side": true }
        ]))
        .expect("the bare book decodes");
        assert_eq!(bare.len(), 2);
        assert_eq!(bare[0].judge, None, "absence is not exercise-side");
        assert_eq!(bare[1].judge, Some(true));

        let wrapped = MinosMaster::parse_game_roles(serde_json::json!({
            "game_roles": [{ "id": 11, "name": "Commando" }]
        }))
        .expect("the wrapped book decodes");
        assert_eq!(wrapped[0].id, 11);

        let data = MinosMaster::parse_game_roles(serde_json::json!({
            "data": [{ "id": 12 }]
        }))
        .expect("the data wrapper decodes");
        assert_eq!(data[0].id, 12);

        assert!(
            MinosMaster::parse_game_roles(serde_json::json!({ "roles": [] })).is_err(),
            "an object that names no known list is not an empty vocabulary"
        );
    }

    #[test]
    fn a_join_answer_requires_its_game_and_participant() {
        let full = MinosMaster::parse_join(serde_json::json!({
            "game": { "id": 3, "name": "Batu Malang", "state": "planning" },
            "participant": {
                "id_user": 6,
                "user_name": "Budi",
                "callsign": "BRAVO-1",
                "id_game_role": 11,
                "role_name": "Commando",
                "is_judge_side": false,
                "is_ready": true
            },
            "commanded_units": [{ "id_unit": 13, "unit_name": "KRI Alpha" }]
        }))
        .expect("the join answer decodes");
        assert_eq!(full.game_id, 3);
        assert_eq!(full.user_id, 6);
        assert_eq!(full.call_sign, "BRAVO-1", "the alternate spelling reads");
        assert_eq!(full.role_id, 11);
        assert_eq!(full.commanded_units[0].unit_id, 13);

        assert!(
            MinosMaster::parse_join(serde_json::json!({
                "participant": { "id_user": 6, "id_game_role": 11 }
            }))
            .is_err(),
            "a join without a game is not a room"
        );
        assert!(
            MinosMaster::parse_join(serde_json::json!({
                "game": { "id": 3 },
                "participant": { "id_game_role": 11 }
            }))
            .is_err(),
            "a join without the participant id is not a seat"
        );
        assert!(
            MinosMaster::parse_join(serde_json::json!({
                "game": { "id": 3 },
                "participant": { "id_user": 6 }
            }))
            .is_err(),
            "a seat without its role id cannot be resolved"
        );

        let bare = MinosMaster::parse_join(serde_json::json!({
            "game": { "id": 3 },
            "participant": { "id_user": 6, "id_game_role": 11 }
        }))
        .expect("display fields may be absent");
        assert!(bare.commanded_units.is_empty());
        assert!(!bare.ready);
    }
}

#[cfg(test)]
mod tree_history_tests {
    use super::MinosMaster;

    #[test]
    fn a_hierarchy_forest_keeps_nesting_and_optional_commanders() {
        let nodes = MinosMaster::parse_hierarchy_forest(serde_json::json!([
            {
                "id": 1,
                "name": "Root",
                "echelon_rank": 1,
                "id_commander": 6,
                "children": [
                    { "id": 2, "name": "Child", "parent_id": 1 }
                ]
            }
        ]))
        .expect("the forest decodes");
        assert_eq!(nodes[0].id, 1);
        assert_eq!(nodes[0].commander_id, Some(6));
        assert_eq!(nodes[0].unit_hierarchy_id, None);
        assert_eq!(nodes[0].children[0].id, 2);
        assert_eq!(nodes[0].children[0].parent_id, Some(1));
    }

    #[test]
    fn a_hierarchy_node_without_an_id_is_refused_at_any_depth() {
        assert!(
            MinosMaster::parse_hierarchy_forest(serde_json::json!([
                { "name": "No Id" }
            ]))
            .is_err(),
            "a root without an id cannot be addressed"
        );
        assert!(
            MinosMaster::parse_hierarchy_forest(serde_json::json!([
                { "id": 1, "children": [{ "name": "No Id" }] }
            ]))
            .is_err(),
            "a dropped child would silently change the tree's shape"
        );
        assert!(
            MinosMaster::parse_hierarchy_forest(serde_json::json!({ "nodes": [] })).is_err(),
            "the answer is a bare forest, not a wrapper"
        );
    }

    #[test]
    fn commander_history_requires_the_person_and_agrees_on_the_hull() {
        let rows = MinosMaster::parse_commander_history(
            serde_json::json!([
                {
                    "id_unit": 13,
                    "id_user": 6,
                    "user_name": "Budi",
                    "from_at": "2026-01-01T00:00:00Z",
                    "to_at": null,
                    "note": ""
                }
            ]),
            13,
        )
        .expect("the history decodes");
        assert_eq!(rows[0].unit_id, 13);
        assert_eq!(rows[0].user_id, 6);
        assert_eq!(rows[0].to_at, None, "the current commander has no end");

        let bare = MinosMaster::parse_commander_history(serde_json::json!([{ "id_user": 7 }]), 13)
            .expect("the route already names the hull");
        assert_eq!(bare[0].unit_id, 13);

        assert!(
            MinosMaster::parse_commander_history(serde_json::json!([{ "user_name": "No Id" }]), 13)
                .is_err(),
            "a history row without the person cannot be drawn"
        );
        assert!(
            MinosMaster::parse_commander_history(
                serde_json::json!([{ "id_unit": 12, "id_user": 6 }]),
                13
            )
            .is_err(),
            "a history for another hull is not this hull's history"
        );
        assert!(
            MinosMaster::parse_commander_history(serde_json::json!({}), 13).is_err(),
            "the answer is a bare list"
        );
    }
}

#[cfg(test)]
mod closure_assessment_tests {
    use super::MinosMaster;

    #[test]
    fn a_review_answer_requires_its_subject_and_author() {
        let review = MinosMaster::parse_review(serde_json::json!({
            "id": 7229,
            "personnel": { "id": 252, "name": "Budi" },
            "author": { "id": 4451, "name": "Juri" },
            "body": "held the line",
            "revised": true,
            "created_at": "1991-05-08T05:40:01.504Z",
            "updated_at": "1957-10-30T08:47:23.536Z"
        }))
        .expect("the review decodes");
        assert_eq!(review.id, 7229);
        assert_eq!(review.personnel_id, 252);
        assert_eq!(review.author_id, 4451);
        assert!(review.revised);

        assert!(
            MinosMaster::parse_review(serde_json::json!({
                "id": 7229,
                "author": { "id": 4451 }
            }))
            .is_err(),
            "a review without its subject cannot be filed against anybody"
        );
        assert!(
            MinosMaster::parse_review(serde_json::json!({
                "id": 7229,
                "personnel": { "id": 252 }
            }))
            .is_err(),
            "a review without its author has no one to revise it"
        );
        assert!(
            MinosMaster::parse_review(serde_json::json!({
                "personnel": { "id": 252 },
                "author": { "id": 4451 }
            }))
            .is_err(),
            "a review without its id cannot be addressed"
        );

        let rows = MinosMaster::parse_reviews(serde_json::json!([
            {
                "id": 1,
                "personnel": { "id": 2 },
                "author": { "id": 3 }
            },
            {
                "id": 4,
                "personnel": { "id": 5 },
                "author": { "id": 6 },
                "revised": true
            }
        ]))
        .expect("the review list decodes");
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].revised);
        assert!(rows[1].revised);
        assert!(
            MinosMaster::parse_reviews(serde_json::json!([
                { "id": 1, "personnel": { "id": 2 } }
            ]))
            .is_err(),
            "a listed review without its author drops out silently"
        );
    }

    #[test]
    fn judgements_require_their_people_and_keep_an_optional_citation() {
        let rows = MinosMaster::parse_judgements(serde_json::json!([
            {
                "id": 145,
                "personnel": { "id": 247, "name": "Budi" },
                "judge": { "id": 4834, "name": "Juri" },
                "assumed_at": "1953-11-01T07:25:36.610Z",
                "score": "decisive",
                "created_at": "1989-02-07T22:50:31.793Z",
                "action": { "unit_name": "KRI Alpha" }
            },
            {
                "id": 146,
                "personnel": { "id": 248 },
                "judge": { "id": 4834 },
                "score": "held"
            }
        ]))
        .expect("the judgement list decodes");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cited_unit.as_deref(), Some("KRI Alpha"));
        assert_eq!(rows[1].cited_unit, None, "no action is no citation");
        assert_eq!(rows[1].judge_id, 4834);

        let single = MinosMaster::parse_judgement(serde_json::json!({
            "id": 147,
            "personnel": { "id": 249 },
            "judge": { "id": 4835 },
            "score": "sound"
        }))
        .expect("a just-recorded judgement decodes");
        assert_eq!(single.id, 147);
        assert_eq!(single.personnel_id, 249);

        assert!(
            MinosMaster::parse_judgement(serde_json::json!({
                "id": 147,
                "personnel": { "id": 249 }
            }))
            .is_err(),
            "a judgement without its judge has no authority"
        );
        assert!(
            MinosMaster::parse_judgements(serde_json::json!([
                { "id": 147, "personnel": { "name": "No id" }, "judge": { "id": 1 } }
            ]))
            .is_err(),
            "a subject without an id cannot be scored"
        );
        assert!(
            MinosMaster::parse_judgements(serde_json::json!({})).is_err(),
            "the list answer is a bare array"
        );
    }
}

#[cfg(test)]
mod paged_list_tests {
    use super::MinosMaster;

    #[test]
    fn a_non_array_list_answer_is_an_error_not_an_empty_list() {
        let server = tiny_http::Server::http("127.0.0.1:18124").expect("bind test port");
        std::thread::spawn(move || {
            let rq = server.recv().expect("one request");
            let _ = rq.respond(tiny_http::Response::from_string(
                r#"{"status_code":200,"message":"Successfull","data":{"games":[]}}"#,
            ));
        });
        let master = MinosMaster::new("http://127.0.0.1:18124/api/v1").expect("client builds");
        assert!(
            master.games_list("AT").is_err(),
            "a wrapped list is not a game list"
        );
    }
}

#[cfg(test)]
mod timeline_page_tests {
    use super::MinosMaster;

    #[test]
    fn a_timeline_page_carries_its_events_and_cursor() {
        let page = MinosMaster::parse_timeline_page(
            serde_json::json!([
                {
                    "id": "message:2",
                    "type": "message",
                    "assumed_at": "1970-11-14T03:20:16.154Z",
                    "data": { "kind": "telegram" }
                },
                {
                    "id": "clock:1",
                    "type": "clock",
                    "assumed_at": "1970-11-14T03:25:00Z"
                }
            ]),
            serde_json::json!({ "has_more": true, "count": 2, "next_cursor": "abc" }),
        )
        .expect("the timeline page decodes");
        assert_eq!(page.events.len(), 2);
        assert_eq!(page.events[0].id, "message:2");
        assert_eq!(page.events[0].data["kind"], "telegram");
        assert_eq!(
            page.events[1].data,
            serde_json::Value::Null,
            "an absent payload reads as no payload"
        );
        assert!(page.has_more);
        assert_eq!(page.next_cursor.as_deref(), Some("abc"));
    }

    #[test]
    fn a_timeline_event_needs_its_identity_kind_and_instant() {
        let meta = serde_json::json!({ "has_more": false });
        assert!(
            MinosMaster::parse_timeline_page(
                serde_json::json!([
                    { "type": "message", "assumed_at": "1970-11-14T03:20:16.154Z" }
                ]),
                meta.clone()
            )
            .is_err(),
            "an event without its id cannot be addressed"
        );
        assert!(
            MinosMaster::parse_timeline_page(
                serde_json::json!([
                    { "id": "message:2", "assumed_at": "1970-11-14T03:20:16.154Z" }
                ]),
                meta.clone()
            )
            .is_err(),
            "an event without its kind cannot be rendered"
        );
        assert!(
            MinosMaster::parse_timeline_page(
                serde_json::json!([{ "id": "message:2", "type": "message" }]),
                meta.clone()
            )
            .is_err(),
            "an event without its instant has no place on the clock"
        );
        assert!(
            MinosMaster::parse_timeline_page(serde_json::json!({ "events": [] }), meta).is_err(),
            "the page body is a bare array, not a wrapper"
        );
    }

    #[test]
    fn a_more_page_must_name_its_cursor() {
        let last = MinosMaster::parse_timeline_page(
            serde_json::json!([]),
            serde_json::json!({ "has_more": false }),
        )
        .expect("the last page needs no cursor");
        assert!(!last.has_more);
        assert_eq!(last.next_cursor, None);

        assert!(
            MinosMaster::parse_timeline_page(
                serde_json::json!([]),
                serde_json::json!({ "has_more": true })
            )
            .is_err(),
            "more events without a cursor cannot be fetched"
        );
        assert!(
            MinosMaster::parse_timeline_page(
                serde_json::json!([]),
                serde_json::json!({ "next_cursor": "abc" })
            )
            .is_err(),
            "a missing has_more would silently end pagination"
        );
    }
}

#[cfg(test)]
mod scenario_role_tests {
    use super::MinosMaster;

    #[test]
    fn scenario_roles_require_their_id_and_name() {
        let roles = MinosMaster::parse_scenario_roles(serde_json::json!([
            { "id": 2, "name": "Panglima" },
            { "id": 3, "name": "Perwira Operasi" }
        ]))
        .expect("the role list decodes");
        assert_eq!(roles.len(), 2);
        assert_eq!(roles[0].id, 2);
        assert_eq!(roles[1].name, "Perwira Operasi");

        assert!(
            MinosMaster::parse_scenario_roles(serde_json::json!([
                { "name": "No Id" }
            ]))
            .is_err(),
            "a role without an id cannot be sent as"
        );
        assert!(
            MinosMaster::parse_scenario_roles(serde_json::json!([
                { "id": 2 }
            ]))
            .is_err(),
            "a role without a name cannot be chosen"
        );
        assert!(
            MinosMaster::parse_scenario_roles(serde_json::json!({ "roles": [] })).is_err(),
            "the list answer is a bare array"
        );
    }

    #[test]
    fn a_created_role_requires_its_identity() {
        let role = MinosMaster::parse_scenario_role(serde_json::json!({
            "id": 4,
            "name": "Hukum"
        }))
        .expect("the created role decodes");
        assert_eq!(role.id, 4);
        assert_eq!(role.name, "Hukum");

        assert!(
            MinosMaster::parse_scenario_role(serde_json::json!({ "name": "No Id" })).is_err(),
            "a created role without an id cannot be used"
        );
        assert!(
            MinosMaster::parse_scenario_role(serde_json::json!({ "id": 4 })).is_err(),
            "a created role without a name cannot be shown"
        );
    }
}

#[cfg(test)]
mod session_identity_tests {
    use super::MinosMaster;

    #[test]
    fn me_requires_its_account_id() {
        let (id, name) = MinosMaster::parse_me(serde_json::json!({
            "id": 6,
            "name": "Budi Santoso"
        }))
        .expect("the caller's identity decodes");
        assert_eq!(id, 6);
        assert_eq!(name, "Budi Santoso");

        let (id, name) = MinosMaster::parse_me(serde_json::json!({ "id": 7 }))
            .expect("the display name may be absent");
        assert_eq!(id, 7);
        assert!(name.is_empty());

        assert!(
            MinosMaster::parse_me(serde_json::json!({ "name": "No Id" })).is_err(),
            "a caller without an id cannot be seated"
        );
    }
}
