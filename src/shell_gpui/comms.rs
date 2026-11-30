//! The comms surface: mailbox, despatch sheet and dispatch form.
//!
//! The state fields still live on `IslandDemo`; this module owns the message
//! vocabulary, the chain arithmetic, the send rules and every render method
//! for the surface. It is the second feature extracted from the shell.

use super::*;

/// The capture seed's comms KIND, parsed.
///
/// `TFG_COMMS_TAB` names the strip the way the console names it: `all`,
/// `telegram`, `admin`. A seed this build does not know is NO seed — the
/// strip keeps the whole traffic — for the same reason as the mode: a
/// capture that photographed a strip the console would never draw is a
/// capture of nothing.
pub(crate) fn seeded_comms_tab() -> CommsTab {
    match std::env::var("TFG_COMMS_TAB").as_deref() {
        Ok("telegram") => CommsTab::Telegram,
        Ok("admin") => CommsTab::Admin,
        _ => CommsTab::All,
    }
}

/// The capture seed's comms SCOPE, parsed.
///
/// `TFG_COMMS_SCOPE` names the slice the way the console names it: `all`,
/// `tome`, `broadcast`. A seed this build does not know is NO seed.
pub(crate) fn seeded_comms_scope() -> CommsScope {
    match std::env::var("TFG_COMMS_SCOPE").as_deref() {
        Ok("tome") => CommsScope::ToMe,
        Ok("broadcast") => CommsScope::Broadcast,
        _ => CommsScope::All,
    }
}

/// The capture seed's composer's DISCLOSURE, parsed.
///
/// `TFG_COMMS_DISPATCH=1` opens the composer's controls, so a capture can
/// photograph the pickers — the kind, the marking, the degree, the
/// audience and the identity — without a click. A seed this build does
/// not know is NO seed, and the controls stay closed.
pub(crate) fn seeded_comms_dispatch() -> bool {
    std::env::var("TFG_COMMS_DISPATCH").as_deref() == Ok("1")
}

/// The capture seed's OPEN MEMO, by the server's id.
///
/// The surface opens on a memo (the newest, by default), so a capture of a
/// particular one — a classified telegram, a message sent under an assumed
/// role — needs a way to name it without a click. A value this build cannot
/// parse is no seed; the surface then opens on the newest.
pub(crate) fn seeded_comms_memo() -> Option<i64> {
    std::env::var("TFG_COMMS_MEMO")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|id| *id > 0)
}

/// The capture seed's DISPATCH FORM, open on the reading pane.
///
/// `TFG_COMMS_COMPOSE=1` puts the composer in the pane, the same
/// seed-the-state precedent as the other comms seeds.
pub(crate) fn seeded_comms_compose() -> bool {
    std::env::var("TFG_COMMS_COMPOSE").as_deref() == Ok("1")
}

// ---------------------------------------------------------------------------
// The despatch form's arithmetic
//
// The memo, the mailbox row, the chain and the envelope are drawn by the
// shell, but the four facts they turn on are ARITHMETIC, and arithmetic gets
// a test. The server's answer is the input; nothing here invents a field.
// ---------------------------------------------------------------------------

/// A server stamp as the despatch form prints it: `DD/MM/YYYY HH:mm:ss`.
///
/// The concept's own format ([7.9], [7.12.6]) and the one thing about the
/// memo a reader will notice if it is wrong. The TIME IS THE EXERCISE'S: the
/// stamp's own offset is kept rather than converted to this machine's, because
/// the operator is reading the scenario clock and not the wall.
///
/// A stamp the console cannot read is printed AS READ rather than dropped: a
/// date nobody can parse is still the server's statement, and a blank one
/// would be the console claiming there is no time on the message.
pub(crate) fn memo_stamp(stamp: &str) -> String {
    let stamp = stamp.trim();
    if stamp.is_empty() {
        return String::new();
    }
    let Some((date, rest)) = stamp.split_once('T').or_else(|| stamp.split_once(' ')) else {
        return stamp.to_string();
    };
    let clock = rest
        .split('+')
        .next()
        .unwrap_or(rest)
        .trim_end_matches('Z')
        .trim_end_matches('z');
    let clock = clock.split('.').next().unwrap_or(clock);
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return stamp.to_string();
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 || clock.len() < 5 {
        return stamp.to_string();
    }
    format!("{day}/{month}/{year} {clock}")
}

/// The body's lines, in order.
///
/// **GPUI honours no raw newline inside a child string**, so a body that keeps
/// its paragraphs is a body split into lines and drawn line by line. Empty
/// lines are kept: a paragraph break is the sender's, not the layout's.
pub(crate) fn memo_lines(content: &str) -> Vec<&str> {
    if content.is_empty() {
        return vec![""];
    }
    content.split('\n').collect()
}

/// One line of a message, for the mailbox row: its first line, elided.
///
/// The row is a GLANCE, and the memo is the read. A preview that re-wrapped
/// the whole body would make every row as tall as its message.
pub(crate) const COMMS_PREVIEW_CHARS: usize = 74;

pub(crate) fn comms_preview(content: &str) -> String {
    let first = content.lines().next().unwrap_or("").trim();
    let mut out: String = first.chars().take(COMMS_PREVIEW_CHARS).collect();
    if first.chars().count() > COMMS_PREVIEW_CHARS {
        out.push('\u{2026}');
    }
    if out.is_empty() {
        out.push('\u{2014}');
    }
    out
}

/// The CCs the chain obliges for a set of TO targets, in chain order.
///
/// **The send's own rule, computed before the send.** Minos refuses a telegram
/// that omits a post its chain passes through ("A Telegram message is copied
/// at every post its chain passes through"), and this is the list that refusal
/// names. The union is over `to` only — a chain is a path to a POST, so a
/// co-addressee obliges nothing — and a post already in `to` is not a CC of
/// itself.
pub(crate) fn chain_must_cc(address: &crate::backend::MsgAddressing, to: &[i64]) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    for id in to {
        let Some(person) = address.addressees.iter().find(|a| a.user_id == *id) else {
            continue;
        };
        for cc in &person.required_cc {
            if to.contains(&cc.user_id) || out.contains(&cc.user_id) {
                continue;
            }
            out.push(cc.user_id);
        }
    }
    out
}

/// The chain's route to one target, as labels: where it comes from, the posts
/// it passes through, and the target.
///
/// **One row, not a diagram.** The route is a path between POSTS, and the
/// posts the chain copies are the middle of it — so the operator reads the
/// message travel from its origin to its addressee, which is the fact the
/// picker exists to state.
pub(crate) fn chain_route(address: &crate::backend::MsgAddressing, target: i64) -> Vec<String> {
    let mut route: Vec<String> = Vec::new();
    if let Some(origin) = &address.origin {
        route.push(origin.name.clone());
    }
    let Some(person) = address.addressees.iter().find(|a| a.user_id == target) else {
        route.push(format!("user {target}"));
        return route;
    };
    for cc in &person.required_cc {
        route.push(post_label(cc));
    }
    route.push(post_label(person));
    route
}

/// One person as the chain names them: what the net calls them, and the post
/// behind it.
///
/// A call sign is the identity the exercise runs on — two people may hold the
/// same name, and only one answers to `ALPHA-1` — so it leads. A person
/// without one, or without a post, still gets a label rather than a blank.
pub(crate) fn post_label(person: &crate::backend::MsgAddressee) -> String {
    let name = if person.call_sign.trim().is_empty() {
        person
            .post
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("user {}", person.user_id))
    } else {
        person.call_sign.clone()
    };
    match &person.post {
        Some(post) if !post.name.is_empty() => format!("{name} \u{00b7} {}", post.name),
        _ => name,
    }
}

/// The receipt a row shows, if it shows one at all.
///
/// `None` means the message carries NO receipt: a broadcast, or a message
/// this caller was not addressed by. The server refuses a receipt for
/// anybody who was not addressed ("A message sent to everybody has no
/// individual receipt"), so the console does not draw one — and does not
/// offer the verb that would ask for one.
pub(crate) fn comms_receipt(m: &MessageView) -> Option<bool> {
    if m.to_me {
        Some(m.read_at.is_some())
    } else {
        None
    }
}

/// The kinds the composer offers this seat.
///
/// ADMINISTRATIVE is the Game Master's traffic and the server refuses it
/// from anybody else ("Administrative messages pass between the Judges and
/// the Game Master"), so a seat that cannot send it is never offered it.
pub(crate) fn comms_offered_kinds(judge_side: bool) -> Vec<CommsKind> {
    let mut kinds = vec![CommsKind::Telegram];
    if judge_side {
        kinds.push(CommsKind::Administrative);
    }
    kinds
}

/// The markings the composer offers for this draft.
///
/// **Only TERBUKA may be a broadcast** ("A message with no `to` and no
/// `cc` is a broadcast, and only `TERBUKA` may be a broadcast"), so with
/// nobody named the picker offers the one marking the server will take
/// rather than offering two it will refuse.
pub(crate) fn comms_offered_marks(addressed: bool) -> Vec<CommsMark> {
    let mut marks = vec![CommsMark::Open];
    if addressed {
        marks.push(CommsMark::Limited);
        marks.push(CommsMark::Classified);
    }
    marks
}

/// Whether the composer offers the ASSUMED identity at all.
///
/// Judge-side only, and only for a TELEGRAM: an administrative message
/// needs no role and no node, and a telegram from anybody else that claims
/// an identity is refused ("only the Game Master may send as a scenario
/// role").
pub(crate) fn comms_offers_identity(judge_side: bool, kind: CommsKind) -> bool {
    judge_side && kind == CommsKind::Telegram
}

/// One SEAT in the audience row: the name, and where the seat is.
///
/// **A name is not a label.** The console's tracked-caps rule is for
/// LABELS, and a person's name is neither a label nor a verb — so this
/// chip keeps the name's own case and draws it in the human face at the
/// label size. The selection is the console's ONE treatment: a cyan edge
/// and the bright ink.
pub(crate) fn comms_seat_chip(label: &str, picked: bool) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(CONTROL_RADIUS))
        .bg(rgba(BUTTON_GRAPHITE))
        .border(px(1.0))
        .border_color(rgba(if picked { RADAR_CYAN } else { HAIRLINE_SLATE }))
        .child(
            div()
                .font_family(view::FACE_HUMAN)
                .text_size(px(view::pt(view::LABEL_PT)))
                .text_color(rgba(if picked { MAP_INK } else { BUTTON_LABEL }))
                .child(label.to_string()),
        )
}

/// A chip: a tracked-caps word in its own ink, on a 1px edge of that ink.
///
/// The console had no chip before the comms surface, and it needed one for
/// the same reason the comms surface needed a type at all: a row has to
/// say what KIND of traffic it is and what MARKING it carries, and both
/// are words in a colour rather than prose. A chip is the smallest thing
/// that can carry a word in a colour — an edge in that colour and the word
/// inside it — so the edge says "this is a label" and the ink says "this
/// is what the label means".
///
/// The edge is 1px and the word is the console's own tracked-caps label,
/// so a chip reads as a label on an instrument and not as a badge from
/// somewhere else.
pub(crate) fn comms_chip(label: &str, ink: Rgba) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .px(px(4.0))
        .py(px(1.0))
        .rounded(px(2.0))
        .border(px(1.0))
        .border_color(rgba(ink))
        .child(tracked(label, view::LABEL_PT, ink))
}

/// One ruled row of a despatch sheet: the form's label on the left, its
/// value on the right.
///
/// The label column is FIXED so the values line up down the sheet — a form
/// whose values start at their own x is a form nobody can scan.
pub(crate) fn memo_row(label: &str, value: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(3.0))
        .border_b(px(1.0))
        .border_color(rgba(HAIRLINE_SLATE))
        .child(
            div()
                .w(px(58.0))
                .flex_shrink_0()
                .child(kit::mono_caps(label.to_string(), view::LABEL_PT, CUT_GREY)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(view::FACE_HUMAN)
                .text_size(px(view::pt(view::DENSE_PT)))
                .text_color(rgba(MAP_INK))
                .child(value.to_string()),
        )
}

/// A CC the CHAIN obliges, drawn as a locked fact rather than a choice.
///
/// The dashed edge is the console's own mark for a rule that is not the
/// operator's to move (`kit::tag`), and there is no press handler: a telegram
/// that drops one of these is refused at send, so offering the removal would
/// be offering a refusal.
pub(crate) fn comms_locked_chip(label: &str) -> impl IntoElement {
    kit::tag(label.to_string(), CUT_GREY, true)
}

/// A chip carrying a VALUE rather than a label.
///
/// The console's face rule sends human words to Saira Condensed and
/// machine values to PT Mono, and a chip that shouts a person's name in
/// tracked caps is neither — a name is a word, and words are set in the
/// human face. The edge still says "this is a label on an instrument",
/// so the reader knows what it is looking at.
pub(crate) fn comms_value_chip(label: &str, ink: Rgba) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .px(px(4.0))
        .py(px(1.0))
        .rounded(px(2.0))
        .border(px(1.0))
        .border_color(rgba(ink))
        .child(
            div()
                .font_family(view::FACE_HUMAN)
                .text_size(px(view::pt(view::LABEL_PT)))
                .text_color(rgba(ink))
                .child(label.to_string()),
        )
}

/// The telegram's marker: a machine-face chevron at the head of the row.
///
/// **A mark, not a word and not a value.** The console's face rule sends
/// human words to Saira Condensed and machine values to PT Mono, and this
/// is neither: it is the thing a scope draws so the eye finds the row
/// before it reads it. It is the only mark on the row, and only a telegram
/// carries one — a radio call is marked, staff correspondence is not.
pub(crate) fn comms_marker(ink: Rgba) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .font_family(view::FACE_MACHINE)
        .text_size(px(view::pt(view::MACHINE_PT)))
        .text_color(rgba(ink))
        .child("\u{00bb}")
}


/// One message in the session's inbox, as the comms surface shows it.
///
/// **Every field the server publishes is carried.** The projection that
/// used to keep six of them is what made the classification (and the
/// server's own border colour with it), the degree, the receipt and the
/// reply link invisible to the console — and the marking is the whole
/// difference between a routine telegram and a classified one.
#[derive(Clone, Debug, Default)]
pub struct MessageView {
    /// The server's own id. The identity of the message: a live arrival
    /// and a polled read are the same message when their ids agree.
    pub id: i64,
    /// `telegram` or `administrative` — the server's closed set of two.
    pub kind: String,
    /// The marking's machine code: TERBUKA, TERBATAS or RAHASIA.
    pub class_code: String,
    /// The marking's printed name ("Terbuka", "Rahasia", …).
    pub class_label: String,
    /// Who the server showed: an assumed role's name where one was
    /// claimed, else the real author's name. The list and the band read
    /// this; the memo's FROM row separates the two below.
    pub sender: String,
    /// The identity claimed, when the sender spoke as one. The memo prints
    /// it with an `ASSUMED` mark rather than passing it off as a person.
    pub assumed_role: Option<String>,
    /// The real author's id, where the caller is entitled to it. `None`
    /// for a message sent under a role — the server omits the author
    /// there, and the console must not guess it back.
    pub author_id: Option<i64>,
    /// The real author's name, on the same entitlement.
    pub author_name: Option<String>,
    /// The sender spoke AS a scenario role. The server never reveals the
    /// author in that case, so the console never shows one either.
    pub assumed: bool,
    /// No recipient list: the message went to the whole exercise.
    pub broadcast: bool,
    pub content: String,
    /// CALLSIGN, SENDING NOTE, GROUP, PER and NUMBER — the paper form's own
    /// boxes. The server stores and returns all five; a console that drops
    /// them draws a message the sender did not write.
    pub callsign: String,
    pub sending_note: String,
    pub group_name: String,
    pub per: String,
    pub registration_number: String,
    /// When the message was written, as the server stamps it (RFC3339).
    pub at: String,
    /// Where it sits on the SCENARIO clock. The two diverge while the clock
    /// is paused, and the memo prints this one as the date of the despatch.
    pub assumed_at: String,
    /// The author withdrew it: still visible to the sender, the Game Master
    /// and the Judges, and badged rather than hidden (A7).
    pub sender_deleted_at: Option<String>,
    /// The degree's name (BIASA, SEGERA, …) — the urgency the sender
    /// marked it with.
    pub degree: String,
    /// The administrative message this one answers.
    pub reply_to: Option<i64>,
    /// THIS projection came from a SOCKET EVENT, which is a reduced shape:
    /// no assumed-role id, no author name, no form boxes and no per-recipient
    /// receipts. The memo re-reads the message before it claims a header it
    /// does not have.
    pub partial: bool,
    /// THIS caller is a named recipient. The server's `only_mine` filter
    /// means exactly this, and it is computed here from the recipient
    /// list rather than paid for as another read.
    pub to_me: bool,
    /// When THIS caller read it. `None` for a broadcast: the server
    /// refuses a receipt for a message nobody was addressed by, so a
    /// broadcast has none to have.
    pub read_at: Option<String>,
    /// Who else was addressed, and whether each of them has read it.
    pub recipients: Vec<MsgRecipientView>,
}

/// One addressee, as the comms surface shows it.
#[derive(Clone, Debug, Default)]
pub struct MsgRecipientView {
    pub user_id: i64,
    /// `to` or `cc`.
    pub kind: String,
    /// The name the roster gives them, when the console knows it. Empty is a
    /// real state — a commander cannot read the roster — and the memo says
    /// `user <id>` rather than drawing a nameless row.
    pub name: String,
    pub read_at: Option<String>,
    /// This addressee hid their own copy. The sender sees the badge; nobody
    /// else does.
    pub deleted: bool,
}

/// The two kinds of message the server has, and the two markings it
/// allows.
///
/// A CLOSED SET, taken from the server's own vocabulary (probed
/// 2026-10-21): `kind` is `telegram` or `administrative` and nothing
/// else, and a request carrying a third value is refused with "This
/// field must be one of telegram administrative." The console keeps the
/// same two, so the tab strip can never offer a verb the server would
/// refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommsKind {
    /// Between the personnel: a radio message, a broadcast of orders.
    #[default]
    Telegram,
    /// Between the Judges and the Game Master: staff correspondence.
    Administrative,
}

impl CommsKind {
    /// The wire value. The server's own string, lowercase.
    pub fn wire(self) -> &'static str {
        match self {
            CommsKind::Telegram => "telegram",
            CommsKind::Administrative => "administrative",
        }
    }

    /// The console's word for it on screen.
    pub fn label(self) -> &'static str {
        match self {
            CommsKind::Telegram => "TELEGRAM",
            CommsKind::Administrative => "ADMIN",
        }
    }

    /// The kind the wire names, if it names one the console knows.
    ///
    /// An unknown wire value is `None`, not a guess: the server's set is
    /// closed today, and a value outside it means the server has grown —
    /// which the console must show honestly rather than fold into one of
    /// its own two.
    pub fn from_wire(kind: &str) -> Option<Self> {
        match kind {
            "telegram" => Some(CommsKind::Telegram),
            "administrative" => Some(CommsKind::Administrative),
            _ => None,
        }
    }

    /// The ink this kind's own chrome carries.
    ///
    /// Telegram is the LIVE accent — the console spends `RADAR_CYAN` on
    /// the one thing that is live, and a radio message is that thing.
    /// Administrative is `WARNING_SAND`: attention without fault, which
    /// is what staff correspondence is.
    pub fn ink(self) -> Rgba {
        match self {
            CommsKind::Telegram => RADAR_CYAN,
            CommsKind::Administrative => WARNING_SAND,
        }
    }
}

/// The three markings the server allows, and the ink each one is drawn in.
///
/// The server publishes a border colour with every message (`#FF0000`
/// for RAHASIA, `#000000` otherwise) and it is the SERVER's statement
/// about the message. The console does not paint with it: the palette
/// belongs to `view`, and a server hex would bypass it — and every pixel
/// assertion with it. The CODE is mapped to a console ink instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommsMark {
    /// TERBUKA — unclassified. The only marking that may be broadcast.
    #[default]
    Open,
    /// TERBATAS — restricted. Readable by the addressed only.
    Limited,
    /// RAHASIA — classified. The one the concept singles out for red.
    Classified,
}

impl CommsMark {
    /// The wire value. The server's own string, uppercase.
    pub fn wire(self) -> &'static str {
        match self {
            CommsMark::Open => "TERBUKA",
            CommsMark::Limited => "TERBATAS",
            CommsMark::Classified => "RAHASIA",
        }
    }

    /// The console's word for it on screen.
    pub fn label(self) -> &'static str {
        match self {
            CommsMark::Open => "TERBUKA",
            CommsMark::Limited => "TERBATAS",
            CommsMark::Classified => "RAHASIA",
        }
    }

    /// The marking the wire names, if it names one the console knows.
    pub fn from_wire(code: &str) -> Option<Self> {
        match code {
            "TERBUKA" => Some(CommsMark::Open),
            "TERBATAS" => Some(CommsMark::Limited),
            "RAHASIA" => Some(CommsMark::Classified),
            _ => None,
        }
    }

    /// The ink this marking is drawn in.
    pub fn ink(self) -> Rgba {
        match self {
            // Open is structure, not news: the hairline's own grey.
            CommsMark::Open => CUT_GREY,
            CommsMark::Limited => DATA_AMBER,
            CommsMark::Classified => FAULT_RED,
        }
    }
}

/// The comms surface's kind strip: what KIND of traffic is on screen.
///
/// Two kinds and an ALL, and no more — the server's set is closed, so a
/// third tab would be a tab the server cannot fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommsTab {
    /// Both kinds, in the server's own order (newest first).
    #[default]
    All,
    /// Radio traffic between the personnel.
    Telegram,
    /// Correspondence between the Judges and the Game Master.
    Admin,
}

impl CommsTab {
    /// The tab's word on screen.
    pub fn label(self) -> &'static str {
        match self {
            CommsTab::All => "ALL",
            CommsTab::Telegram => "TELEGRAM",
            CommsTab::Admin => "ADMIN",
        }
    }

    /// The kind this tab shows, if it shows one.
    pub fn kind(self) -> Option<CommsKind> {
        match self {
            CommsTab::All => None,
            CommsTab::Telegram => Some(CommsKind::Telegram),
            CommsTab::Admin => Some(CommsKind::Administrative),
        }
    }

    /// Does this tab show a message of that kind?
    pub fn shows(self, kind: &str) -> bool {
        match self.kind() {
            None => true,
            Some(k) => k.wire() == kind,
        }
    }

    /// Every tab, in the order the strip draws them.
    pub const ALL: [CommsTab; 3] = [CommsTab::All, CommsTab::Telegram, CommsTab::Admin];

    /// How many messages this tab holds, inside the given scope.
    ///
    /// **The scope narrows the COUNT as well as the list.** The strip
    /// answers "what is in this slice", and a count taken from a wider
    /// slice than the rows underneath it is a number that does not add up
    /// — three tabs whose counts sum to more than the rows on screen is
    /// the kind of arithmetic an operator stops trusting.
    pub fn count_in(self, messages: &[MessageView], scope: CommsScope) -> usize {
        messages
            .iter()
            .filter(|m| self.shows(&m.kind) && scope.shows(m))
            .count()
    }
}

/// A row's treatment: what TYPE of traffic it is, and what MARKING it
/// carries.
///
/// The two are separate axes and they were separate on the wire: the kind
/// is the server's closed set of two, the marking is the classification
/// every message carries whether it is a broadcast or a letter. A telegram
/// can be TERBATAS and an administrative message can be TERBUKA, so the
/// row's ink is the kind's and the marking's ink is the chip's — and the
/// marking never becomes a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommsTreatment {
    /// The kind, when the wire named one this build knows.
    pub kind: Option<CommsKind>,
    /// The marking, when the wire named one this build knows.
    pub mark: Option<CommsMark>,
}

impl CommsTreatment {
    /// The treatment of one message.
    pub fn of(m: &MessageView) -> Self {
        Self {
            kind: CommsKind::from_wire(&m.kind),
            mark: CommsMark::from_wire(&m.class_code),
        }
    }

    /// The type's ink — the rail's, and the type chip's.
    ///
    /// A kind this build does not know falls back to the structure grey:
    /// an unknown type is not news, and painting it in the accent would
    /// spend the console's rarest ink on a word nobody has read yet.
    pub fn kind_ink(&self) -> Rgba {
        self.kind.map(|k| k.ink()).unwrap_or(CUT_GREY)
    }

    /// The marking's ink — the classification chip's.
    pub fn mark_ink(&self) -> Rgba {
        self.mark.map(|m| m.ink()).unwrap_or(CUT_GREY)
    }
}

/// The comms surface's scope: WHICH SLICE of the tab is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommsScope {
    /// Everything the tab holds.
    #[default]
    All,
    /// Only what was addressed to THIS caller.
    ///
    /// The server's own `only_mine` filter means exactly this — the
    /// caller is a NAMED recipient, broadcasts excluded — and the console
    /// computes it from the recipient list rather than paying for another
    /// read.
    ToMe,
    /// Only the broadcasts: the messages with no recipient list at all.
    Broadcast,
}

impl CommsScope {
    /// The chip's word on screen.
    pub fn label(self) -> &'static str {
        match self {
            CommsScope::All => "ALL",
            CommsScope::ToMe => "TO ME",
            CommsScope::Broadcast => "BROADCAST",
        }
    }

    /// Does this scope show that message?
    pub fn shows(self, m: &MessageView) -> bool {
        match self {
            CommsScope::All => true,
            CommsScope::ToMe => m.to_me,
            CommsScope::Broadcast => m.broadcast,
        }
    }

    /// Every scope, in the order the row draws them.
    pub const ALL: [CommsScope; 3] = [CommsScope::All, CommsScope::ToMe, CommsScope::Broadcast];
}

/// One seat, as the audience picker offers it.
///
/// **The roster, and nothing more.** The server refuses an audience that
/// is not in the exercise ("A recipient is not a participant of this
/// game"), and for a TELEGRAM it refuses a recipient who commands nothing
/// ("A Telegram message is addressed to a command post, and `X` holds
/// none in this game"). The console cannot know which seats hold a post
/// — the roster does not say — so it offers the seats and lets the
/// server rule on the ones that would be refused. It never greys a seat
/// out on a guess.
#[derive(Clone, Debug, Default)]
pub struct AudienceSeat {
    pub user_id: i64,
    pub name: String,
    /// The role's name in the exercise.
    pub role: String,
    /// The seat is on the judge side (the Game Master, the Judges).
    pub judge: bool,
}

/// Where the audience picker's next seat lands: in `to`, or in `cc`.
///
/// The server has two lists and the console offers both, and one row per
/// seat per list is a wall. The target says which list the next pick
/// joins, and the seat's own chip says where the seat already is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AudienceTarget {
    /// The addressees: the seats the message is addressed to.
    #[default]
    To,
    /// The copied: the seats that are told without being addressed.
    Cc,
}

impl AudienceTarget {
    /// The chip's word on screen.
    pub fn label(self) -> &'static str {
        match self {
            AudienceTarget::To => "TO",
            AudienceTarget::Cc => "CC",
        }
    }
}

/// The server's answer to "where would my telegram come from, and who may it
/// reach", plus the state of the read that asked it.
///
/// **The one source the composer's audience is built from.** The roster does
/// not say who holds a command post, so a picker built from it offers
/// recipients the send refuses; this does, with the call signs the net uses
/// and the CCs the chain obliges. `node` is the key the answer was asked
/// with: the node CHOOSES the origin, so an answer that lands after the
/// operator has changed their mind is dropped rather than installed.
#[derive(Clone, Debug, Default)]
pub struct MsgAddressState {
    /// The node the draft speaks from, as the read was asked. `None` is a
    /// commander speaking from the post they hold.
    pub node: Option<i64>,
    pub data: Option<crate::backend::MsgAddressing>,
    /// The read failed, and the server's sentence. A failed read is never
    /// drawn as an empty chain — the ADR-0022 rule.
    pub error: Option<String>,
    /// A read is in the air. The composer says so rather than showing the
    /// previous answer as if it were this one's.
    pub busy: bool,
}

/// A message being composed, as the comms surface edits it.
///
/// The shell's own shape, and not the backend's: the console's composer
/// edits FIELDS a person picks, and the backend's draft carries the
/// wire's spelling of the same thing. The binary translates.
#[derive(Clone, Debug, Default)]
pub struct MsgDraftForm {
    pub kind: CommsKind,
    pub mark: CommsMark,
    /// The urgency, as the server's own degree id.
    pub degree: i64,
    pub content: String,
    /// The addressees. Empty means a broadcast — which the server only
    /// allows for TERBUKA.
    pub to: Vec<i64>,
    pub cc: Vec<i64>,
    /// The scenario role the sender speaks AS. A judge's telegram needs
    /// one; anybody else's must not have one.
    pub assumed_role: Option<i64>,
    /// The task-organisation node the sender speaks FROM. Required
    /// beside an assumed role, refused without one.
    pub hierarchy_node: Option<i64>,
    /// The administrative message this one answers.
    pub reply_to: Option<i64>,
    /// THE FORM'S OWN BOXES, as the operator typed them. The concept marks
    /// all five "?" and Minos keeps them as free text, so they are boxes on
    /// the dispatch form rather than enums — and they travel on the send, or
    /// a message sent from this console is the one record with no number on
    /// it.
    pub callsign: String,
    /// `Instr. Mengirim`: the author's own note about the dispatch.
    pub sending_note: String,
    /// The unit or group the message speaks for.
    pub group_name: String,
    /// The "per" line the paper form carries.
    pub per: String,
    /// `Nomor`: manual input, never auto-numbered — Minos has no sequence and
    /// the concept leaves the value TBD.
    pub registration_number: String,
}


impl IslandDemo {
    /// Send the comms surface's composer — the console's `send_message`,
    /// with the whole envelope.
    ///
    /// Returns false (and sends nothing) for the non-sends, and every one
    /// of them is a rule the SERVER enforces too, so the console refuses
    /// locally what the server would refuse with a 400 (the console's own
    /// law: hide a verb the backend would refuse rather than showing one
    /// that 409s):
    ///
    /// - a game that is not executing (the server takes messages only
    ///   there — a 409 naming the phase);
    /// - blank content, or content past the server's 8000 characters;
    /// - a BROADCAST with a marking other than TERBUKA ("A message with
    ///   no `to` and no `cc` is a broadcast, and only `TERBUKA` may be a
    ///   broadcast");
    /// - ADMINISTRATIVE mail from a seat the server does not count as
    ///   staff ("Administrative messages pass between the Judges and the
    ///   Game Master") — `is_judge_side || may transition`, never the
    ///   roster flag alone;
    /// - a TELEGRAM from staff with no assumed role ("A Telegram message
    ///   from the Game Master or a Judge must be sent AS a scenario role")
    ///   and, with one, no node to speak from;
    /// - a TELEGRAM addressed to a post without the chain resolved, or to a
    ///   post the chain does not reach — the picker is built from the chain
    ///   read, so this is the "the read failed" branch rather than the
    ///   ordinary one;
    /// - a form box past the length the server accepts (255, 1000, 255,
    ///   255, 255);
    /// - a reply on a telegram (only administrative mail is a
    ///   conversation).
    pub(super) fn send_message(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.session.execution {
            self.msg_status = Status::bad("messages send only in execution".to_string());
            cx.notify();
            return false;
        }
        let content = self.msg_draft.content.trim().to_string();
        if content.is_empty() {
            self.msg_status = Status::bad("write the message first".to_string());
            cx.notify();
            return false;
        }
        if content.chars().count() > 8000 {
            self.msg_status = Status::bad("a message holds 8000 characters".to_string());
            cx.notify();
            return false;
        }
        if self.msg_busy {
            return false;
        }
        // The degree is a foreign key the server validates ("That is not a
        // degree. Read the accepted values from `/helpers` under
        // `message_degrees`"), and the console takes it from the
        // catalogue — so a degree the catalogue does not hold is refused
        // HERE, in the server's words. A catalogue that was never read
        // says nothing either way, and the server rules on that one.
        if !self.session.msg_degrees.is_empty()
            && !self
                .session
                .msg_degrees
                .iter()
                .any(|d| d.id == self.msg_draft.degree)
        {
            self.msg_status = Status::bad(
                "that is not a degree \u{2014} the server accepts only the ones it published"
                    .to_string(),
            );
            cx.notify();
            return false;
        }
        let addressed = !self.msg_draft.to.is_empty() || !self.msg_draft.cc.is_empty();
        if !addressed && self.msg_draft.mark != CommsMark::Open {
            self.msg_status = Status::bad(
                "only TERBUKA may be a broadcast \u{2014} name a recipient".to_string(),
            );
            cx.notify();
            return false;
        }
        // THE FORM'S OWN LIMITS, in the server's numbers. A box past them is
        // refused with a 400 naming the field; refusing here names the box.
        for (label, value, limit) in [
            ("number", &self.msg_draft.registration_number, 255usize),
            ("call sign", &self.msg_draft.callsign, 255),
            ("sending note", &self.msg_draft.sending_note, 1000),
            ("group", &self.msg_draft.group_name, 255),
            ("per", &self.msg_draft.per, 255),
        ] {
            if value.chars().count() > limit {
                self.msg_status = Status::bad(format!(
                    "the {label} holds {limit} characters"
                ));
                cx.notify();
                return false;
            }
        }
        let judge_side = self.comms_is_staff();
        match self.msg_draft.kind {
            CommsKind::Administrative => {
                if !judge_side {
                    self.msg_status = Status::bad(
                        "administrative mail is between the Judges and the Game Master".to_string(),
                    );
                    cx.notify();
                    return false;
                }
            }
            CommsKind::Telegram => {
                if judge_side {
                    if self.msg_draft.assumed_role.is_none() {
                        self.msg_status = Status::bad(
                            "a telegram from the Game Master must be sent AS a scenario role"
                                .to_string(),
                        );
                        cx.notify();
                        return false;
                    }
                    if self.msg_draft.hierarchy_node.is_none() {
                        self.msg_status = Status::bad(
                            "name the node it speaks from \u{2014} the role says who, the node says where from"
                                .to_string(),
                        );
                        cx.notify();
                        return false;
                    }
                } else if self.msg_draft.assumed_role.is_some() {
                    self.msg_status =
                        Status::bad("only the Game Master may send as a scenario role".to_string());
                    cx.notify();
                    return false;
                }
                if self.msg_draft.reply_to.is_some() {
                    self.msg_status = Status::bad(
                        "a telegram is a broadcast of orders, not a conversation".to_string(),
                    );
                    cx.notify();
                    return false;
                }
                // A TELEGRAM'S ADDRESSES COME FROM THE CHAIN. Without the
                // read there is no way to know whether a post is reachable or
                // which copies it obliges, and a send made on a guess is the
                // 400 this read exists to prevent. A broadcast (nobody named)
                // needs no chain and is still legal.
                if !self.msg_draft.to.is_empty() && self.msg_address.data.is_none() {
                    self.msg_status = Status::bad(
                        "the chain has not been read \u{2014} a telegram is addressed through it"
                            .to_string(),
                    );
                    self.request_addressing(cx);
                    cx.notify();
                    return false;
                }
            }
        }
        self.msg_busy = true;
        self.msg_status = Status::pending("sending\u{2026}".to_string());
        let draft = MsgDraftForm {
            content,
            ..self.msg_draft.clone()
        };
        let _ = self.order_tx.send(ToBinary::SendMessage { draft });
        cx.notify();
        true
    }

    /// The composer's send, cut to the proven broadcast path: a telegram,
    /// TERBUKA, no audience, ordinary degree.
    ///
    /// Kept as its own name because it is what the composer calls when
    /// nothing was picked, and it is the shape the older tests drive.
    pub(super) fn send_telegram(&mut self, cx: &mut Context<Self>) -> bool {
        self.send_message(cx)
    }

    /// The row's Enter key: the same `send_message` the SEND button calls
    /// — never a copy.
    pub(super) fn submit_telegram(&mut self, cx: &mut Context<Self>) {
        self.send_message(cx);
    }

    /// Apply the re-read session a send answer returned: the thread arrives
    /// read back with the new message in it, the row clears, and the panel
    /// stays open — the author keeps writing, the way the book stays open
    /// across adds.
    ///
    /// **A landed send says so.** The status line used to be cleared, so
    /// the operator's own message vanished from the surface with no word
    /// that it had gone.
    pub(super) fn apply_message(&mut self, session: SessionView) {
        self.msg_busy = false;
        self.session = session;
        self.msg_draft.content.clear();
        self.msg_status = Status::good("sent".to_string());
        self.seed_msg_degree();
        self.note_seen_watermark();
    }

    /// Apply a RE-READ of the inbox: the session is installed and the
    /// operator's own draft SURVIVES it.
    ///
    /// The draft is theirs. A refresh that wiped the half-written message
    /// would be a refresh nobody would dare press.
    pub(super) fn apply_inbox(&mut self, session: SessionView) {
        self.msg_busy = false;
        self.session = session;
        self.msg_status = Status::good("refreshed".to_string());
        self.seed_msg_degree();
        self.note_seen_watermark();
    }

    /// Seed the draft's DEGREE from the server's own catalogue.
    ///
    /// The degree is a foreign key and the server refuses a message
    /// without one ("That is not a degree. Read the accepted values from
    /// `/helpers` under `message_degrees`"), so the console takes the
    /// catalogue's first entry as the draft's default rather than
    /// hard-coding a number the server may renumber.
    pub(super) fn seed_msg_degree(&mut self) {
        if self.msg_draft.degree == 0 {
            if let Some(degree) = self.session.msg_degrees.first() {
                self.msg_draft.degree = degree.id;
            }
        }
    }

    /// Merge a message that ARRIVED on the socket.
    ///
    /// **Merged by id, never appended blind.** The next re-read brings
    /// the same message again, and a list that doubles a message is a
    /// list nobody trusts. The arrival is also the moment the message
    /// becomes NEW, and the moment the console says so — in the type's
    /// own ink, in the tone that type has.
    pub(super) fn apply_live_message(&mut self, message: MessageView) {
        let id = message.id;
        let kind = CommsKind::from_wire(&message.kind);
        self.session.messages.retain(|m| m.id != id);
        self.session.messages.insert(0, message);
        if id > self.comms_seen_max {
            self.comms_unseen.insert(id);
            self.comms_latest_ink = kind.map(|k| k.ink());
            // The tone is the TYPE's, not the arrival's: a telegram ticks
            // like a radio call and an administrative message interrupts
            // like staff correspondence. One arrival, one sound.
            crate::sfx::play(match kind {
                Some(CommsKind::Administrative) => crate::sfx::Sfx::Admin,
                _ => crate::sfx::Sfx::Telegram,
            });
        }
    }

    /// The watermark of what the operator has seen.
    ///
    /// The unseen set is judged against the newest id the surface has
    /// shown: a re-read that brings the same messages must not mark them
    /// all new again, and an arrival must survive the next re-read as
    /// still-new until the operator looks.
    ///
    /// **What arrived past the watermark is NEW**, and the operator's own
    /// message is not news to them — the console knows the author only
    /// where the server gave it, so a message under an assumed role is
    /// judged by the identity the server showed.
    pub(super) fn note_seen_watermark(&mut self) {
        for m in &self.session.messages {
            if m.id > self.comms_seen_max && m.author_id != Some(self.session.me) {
                self.comms_unseen.insert(m.id);
            }
        }
        let newest = self
            .session
            .messages
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0);
        if newest > self.comms_seen_max {
            self.comms_seen_max = newest;
        }
    }

    /// The comms surface's BASELINE: the traffic the console holds when it
    /// starts.
    ///
    /// That traffic is not NEW: there was no last look to be late for, so
    /// the watermark moves to the newest id it holds and nothing is marked.
    /// The chip's ink is settled every frame instead — see
    /// `note_comms_latest`.
    pub(super) fn note_baseline(&mut self) {
        let newest = self
            .session
            .messages
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0);
        if newest > self.comms_seen_max {
            self.comms_seen_max = newest;
        }
    }

    /// The chip's ink: the newest traffic's own kind's ink.
    ///
    /// **Written every frame, like the step pointer.** The session is
    /// installed by a dozen drains and the newest message can change in
    /// any of them, so the chip's ink is settled where the frame is drawn
    /// rather than in each drain — a rule that lived in one drain would be
    /// a rule with a dozen chances to miss one.
    pub(super) fn note_comms_latest(&mut self) {
        if let Some(m) = self.session.messages.iter().max_by_key(|m| m.id) {
            self.comms_latest_ink = CommsKind::from_wire(&m.kind).map(|k| k.ink());
        }
    }

    /// THE SERVER'S STAFF RULE, as one predicate for the whole comms surface.
    ///
    /// Minos answers `participantIsStaff = is_judge_side || RunsTheExercise`
    /// (`internal/services/game_service.go:4261`), and the second half is the
    /// game role's transition grant — which is why the Game Master, seeded
    /// with `is_judge_side: false`, IS staff there. Reading the roster's flag
    /// alone hid ADMIN and the persona picker from the one seat that must use
    /// them, and then refused its telegram for claiming no identity.
    ///
    /// `runs_exercise` is the matrix read (`Some(true)` = may transition).
    /// `None` is "not knowable" — the matrix is the administrator's read — and
    /// only then does the shell fall back to its role-name reading, which is
    /// the same list `scenario_audience` uses to decide who runs the exercise.
    pub(super) fn comms_is_staff(&self) -> bool {
        let Some(seat) = self.own_seat() else {
            return false;
        };
        seat.judge
            || self.session.runs_exercise == Some(true)
            || (self.session.runs_exercise.is_none()
                && self.scenario_audience() == ScenarioAudience::Master)
    }

    /// The memo the reading pane shows, as a copy: the pane's verbs call back
    /// into `&mut self`, so a borrow of the session cannot span them.
    pub(super) fn comms_open_memo(&self) -> Option<MessageView> {
        let id = self.comms_open_id?;
        self.session.messages.iter().find(|m| m.id == id).cloned()
    }

    /// What the NET calls somebody: the chain's call sign, else the roster's
    /// name, else the id.
    ///
    /// The third fallback is a real state and not a bug: a commander's
    /// console may read no roster, so a recipient can be a number this seat
    /// cannot name. A nameless row would be worse — it would look like a
    /// person with no name rather than a read this seat may not make.
    pub(super) fn comms_name_of(&self, user_id: i64) -> String {
        if let Some(address) = self.msg_address.data.as_ref() {
            if let Some(person) = address.addressees.iter().find(|a| a.user_id == user_id) {
                if !person.call_sign.trim().is_empty() {
                    return person.call_sign.clone();
                }
            }
        }
        self.session
            .msg_audience
            .iter()
            .find(|s| s.user_id == user_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| format!("user {user_id}"))
    }

    /// Keep a memo selected: the newest one when nothing is picked, and the
    /// first VISIBLE one when the strip or the scope has hidden the pick.
    ///
    /// A reading pane with nothing in it while the list shows twenty messages
    /// is a surface that looks broken; the newest is what an operator opening
    /// comms wants, and it is what the old surface showed.
    pub(super) fn ensure_comms_selection(&mut self) {
        if !self.comms_open {
            return;
        }
        let visible: Vec<i64> = self.comms_visible().iter().map(|m| m.id).collect();
        let keep = self
            .comms_open_id
            .is_some_and(|id| visible.contains(&id));
        if !keep {
            self.comms_open_id = visible.first().copied();
        }
    }

    /// Open one memo, and complete it if the socket's reduced event is what
    /// the console holds.
    pub(super) fn select_comms_memo(&mut self, message_id: i64, cx: &mut Context<Self>) {
        self.comms_open_id = Some(message_id);
        self.comms_composing = false;
        self.comms_pane_reading = true;
        let partial = self
            .session
            .messages
            .iter()
            .find(|m| m.id == message_id)
            .is_some_and(|m| m.partial);
        // THE SOCKET EVENT IS NOT THE MESSAGE. A publication carries no
        // assumed-role id, no author name, no form boxes and no receipts, so a
        // memo made from one draws a header it does not have. One inbox
        // re-read completes it; the answer installs whole messages, which is
        // also what clears `partial`.
        if partial && !self.msg_busy {
            self.msg_busy = true;
            self.msg_status = Status::pending("reading\u{2026}".to_string());
            let _ = self.order_tx.send(ToBinary::RefreshInbox);
        }
        cx.notify();
    }

    /// Open the DISPATCH FORM in the reading pane.
    pub(super) fn open_composer(&mut self, cx: &mut Context<Self>) {
        self.comms_composing = true;
        self.comms_pane_reading = true;
        self.request_addressing(cx);
        cx.notify();
    }

    /// Answer one memo: administrative mail only, in the server's own words.
    ///
    /// A6: "Only an administrative message can be replied to. A Telegram
    /// message is a broadcast of orders rather than a conversation." The verb
    /// is therefore never drawn on a telegram; this is the half that seeds the
    /// draft when it is.
    pub(super) fn open_reply(&mut self, parent: &MessageView, cx: &mut Context<Self>) {
        if CommsKind::from_wire(&parent.kind) != Some(CommsKind::Administrative) {
            self.msg_status = Status::bad(
                "a telegram is a broadcast of orders, not a conversation".to_string(),
            );
            cx.notify();
            return;
        }
        self.msg_draft.kind = CommsKind::Administrative;
        self.msg_draft.reply_to = Some(parent.id);
        self.msg_draft.assumed_role = None;
        self.msg_draft.hierarchy_node = None;
        // The parent's author, when this seat can name them. A message sent
        // under a role hides its author from everybody, so the draft goes to
        // nobody and the operator picks — which is the honest state.
        if let Some(author) = parent.author_id {
            if author != self.session.me {
                self.msg_draft.to = vec![author];
            }
        }
        self.msg_address = MsgAddressState::default();
        self.comms_composing = true;
        self.comms_pane_reading = true;
        self.sync_draft_cc();
        self.request_addressing(cx);
        cx.notify();
    }

    /// Ask the server where the draft's message would come from and who it
    /// may reach.
    ///
    /// **Only a telegram walks a chain**, and only a persona names a node — so
    /// a staff seat that has not picked one has no question to ask yet. The
    /// answer is keyed by the node for that reason: the node CHOOSES the
    /// origin.
    pub(super) fn request_addressing(&mut self, cx: &mut Context<Self>) {
        if self.msg_draft.kind != CommsKind::Telegram {
            self.msg_address = MsgAddressState::default();
            cx.notify();
            return;
        }
        let node = if self.comms_is_staff() {
            match self.msg_draft.hierarchy_node {
                Some(node) => Some(node),
                // The server refuses a staff telegram without a node, so
                // there is nothing to read until one is named. The composer
                // says so; it does not ask a question it knows will be
                // refused.
                None => {
                    self.msg_address = MsgAddressState::default();
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        if self.msg_address.node == node
            && (self.msg_address.data.is_some() || self.msg_address.busy)
        {
            return;
        }
        self.msg_address = MsgAddressState {
            node,
            data: None,
            error: None,
            busy: true,
        };
        let _ = self.order_tx.send(ToBinary::ReadAddressing { node });
        cx.notify();
    }

    /// Apply the chain read: the answer is this composer's only when it was
    /// asked with the node the draft speaks from NOW.
    pub(super) fn apply_addressing(
        &mut self,
        node: Option<i64>,
        outcome: Result<crate::backend::MsgAddressing, String>,
    ) {
        if node != self.msg_address.node {
            return; // a stale answer: the operator has moved the origin since
        }
        self.msg_address.busy = false;
        match outcome {
            Ok(address) => {
                self.msg_address.data = Some(address);
                self.msg_address.error = None;
            }
            Err(why) => {
                self.msg_address.data = None;
                self.msg_address.error = Some(why);
            }
        }
        // The draft may name posts this origin cannot reach: a changed node
        // changes the force it may address, and a draft that kept the old
        // names would be a send the server refuses.
        self.prune_audience();
    }

    /// Drop every addressee the current chain cannot reach.
    pub(super) fn prune_audience(&mut self) {
        let Some(address) = self.msg_address.data.as_ref() else {
            return;
        };
        let reachable: std::collections::HashSet<i64> =
            address.addressees.iter().map(|a| a.user_id).collect();
        self.msg_draft.to.retain(|id| reachable.contains(id));
        self.sync_draft_cc();
    }

    /// The posts the chain obliges this draft to copy, in chain order.
    pub(super) fn required_cc(&self) -> Vec<i64> {
        match self.msg_address.data.as_ref() {
            Some(address) => chain_must_cc(address, &self.msg_draft.to),
            None => Vec::new(),
        }
    }

    /// Re-derive the draft's CC list: the chain's copies first, then the
    /// operator's own, minus anybody already addressed.
    ///
    /// **The draft carries ONE list** because the wire has one, and the
    /// required copies are not the operator's to remove: a telegram that drops
    /// one is refused at send. The manual list lives beside it so a chain
    /// change can put a required seat back without resurrecting one the
    /// operator deliberately removed.
    pub(super) fn sync_draft_cc(&mut self) {
        let mut cc = self.required_cc();
        for id in &self.msg_cc_manual {
            if !cc.contains(id) {
                cc.push(*id);
            }
        }
        cc.retain(|id| !self.msg_draft.to.contains(id));
        self.msg_draft.cc = cc;
    }

    /// Ask the chain read when the DISPATCH FORM is on screen and nothing has
    /// asked yet.
    ///
    /// The composer's own verbs ask (opening it, changing the node, changing
    /// the kind, REFRESH), but a surface can also be OPENED BY SOMETHING THAT
    /// IS NOT A VERB — the capture seed above all — and a form whose origin
    /// says "reading…" forever is a form that never asked. This is the same
    /// per-frame settlement the chip's ink gets, and it costs one request per
    /// draft: `request_addressing` leaves the state `busy` or answered, so the
    /// next frame returns here.
    pub(super) fn note_comms_chain(&mut self, cx: &mut Context<Self>) {
        if !self.comms_open || !self.comms_composing || !self.session.execution {
            return;
        }
        if self.msg_draft.kind != CommsKind::Telegram {
            return;
        }
        if self.msg_address.busy
            || self.msg_address.data.is_some()
            || self.msg_address.error.is_some()
        {
            return;
        }
        self.request_addressing(cx);
    }

    /// The comms surface's ISLAND: the mailbox, the despatch sheet and the
    /// composer — a mail window over the map.
    ///
    /// **A floating island, not a modal.** The console's own reasoning stands
    /// in the field's doc: an inbox is something you read BESIDE the map, and
    /// a dim over the map is the one thing that makes it unreadable. This is
    /// opaque, square, one 1px `CUT_GREY` edge, and the map stays legible
    /// around it.
    ///
    /// It stands BELOW the execution rail, because the rail carries the comms
    /// widget that opens this surface: an island that covered the door that
    /// opened it would be a surface the operator could only close with the ×.
    pub(super) fn comms_island(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let top = if self.session.execution {
            self.execution_rail_bottom()
        } else {
            COMMS_ISLAND_TOP
        };
        // The commander's rail is flush to the bottom of the window, so the
        // island stands ABOVE it rather than under it.
        let foot = if self.session.execution && self.is_commander() {
            self.dash_height()
        } else {
            0.0
        };
        let height = (self.last_viewport.1 - top - foot - 20.0).clamp(220.0, 620.0);
        let width = COMMS_ISLAND_W.min((self.last_viewport.0 - 24.0).max(COMMS_ISLAND_MIN_W));
        // THE PICK IS SETTLED WHERE THE FRAME IS DRAWN, like the chip's ink: a
        // dozen drains can change the traffic and none of them owns the
        // reading pane's selection.
        self.ensure_comms_selection();
        let body = if width >= COMMS_WIDE_MIN {
            self.comms_wide_body(cx)
        } else if self.comms_pane_reading {
            self.comms_pane(cx)
        } else {
            self.comms_list(cx)
        };
        div()
            .id("comms-island")
            .absolute()
            .top(px(top))
            .right(px(10.0))
            .w(px(width))
            .h(px(height))
            .bg(rgba(CONSOLE_NIGHT))
            .border(px(view::PANEL_EDGE))
            .border_color(rgba(CUT_GREY))
            .rounded(px(view::PANEL_RADIUS))
            .flex()
            .flex_col()
            .overflow_hidden()
            // The island is over the map, so a wheel over it is the
            // console's and the map's is not; and the card truncates the
            // map's press, the way the fleet picker does, so a click on a
            // row does not pan the ground behind it.
            .on_scroll_wheel(swallow_wheel)
            .block_mouse_except_scroll()
            .child(self.comms_head(cx))
            .child(self.comms_tab_strip(cx))
            .child(self.comms_scope_strip(cx))
            .child(body)
            .into_any_element()
    }

    /// Two panes: the mailbox on the left, the sheet (or the dispatch form) on
    /// the right.
    pub(super) fn comms_wide_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .w(px(COMMS_LIST_W))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.comms_list(cx)),
            )
            .child(div().w(px(1.0)).h_full().flex_shrink_0().bg(rgba(HAIRLINE_SLATE)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.comms_pane(cx)),
            )
            .into_any_element()
    }

    /// The reading pane: the dispatch form, or the sheet, or what the pane has
    /// to say when it holds neither.
    pub(super) fn comms_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .h_full();
        // The folded layout's way back. It is drawn only when both panes are
        // not on screen, because a back target beside a list is a control
        // that goes nowhere.
        if self.comms_pane_reading && (self.last_viewport.0 - 24.0) < COMMS_WIDE_MIN {
            col = col.child(
                div()
                    .id("comms-back")
                    .flex_shrink_0()
                    .px(px(view::PANEL_PAD))
                    .pt(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.comms_pane_reading = false;
                        cx.notify();
                    }))
                    .child(button("\u{2039} COMMS", true, false, false)),
            );
        }
        if self.comms_composing {
            return col.child(self.comms_composer(cx)).into_any_element();
        }
        match self.comms_open_memo() {
            Some(m) => col.child(self.comms_memo(&m, cx)).into_any_element(),
            None => col
                .child(
                    div()
                        .p(px(view::PANEL_PAD))
                        .child(note(self.comms_empty_sentence())),
                )
                .into_any_element(),
        }
    }

    /// Where the execution rail ENDS, so the comms island can stand below
    /// it.
    ///
    /// The rail's cards are content-sized, so this is an ESTIMATE and it is
    /// stated as one: the rail's own top, one card's height per widget and
    /// the rail's gaps. It only has to be wrong in the safe direction — too
    /// low and the island stands clear of the rail, too high and it would
    /// cover the door that opened it.
    pub(super) fn execution_rail_bottom(&self) -> f32 {
        const CARD_H: f32 = 68.0;
        const GAP: f32 = 6.0;
        // The scenario card carries a declaration button under its hint, so it
        // stands taller than a one-fact widget. The estimate errs HIGH: too
        // low and the comms island would cover the card that opened it.
        const SCENARIO_VERB_H: f32 = 30.0;
        let n = self.execution_widget_set().len() as f32;
        let verb = if self.asking_step().is_some() {
            SCENARIO_VERB_H
        } else {
            0.0
        };
        64.0 + n * CARD_H + (n - 1.0).max(0.0) * GAP + verb + 10.0
    }

    /// The island's header: the surface's name, what it holds, its COMPOSE
    /// verb, its REFRESH and its own CLOSE.
    ///
    /// The close is the island's own, and it exists because every other
    /// surface in the console has one: an island with no way out but the
    /// thing that opened it is a surface that can strand the operator.
    pub(super) fn comms_head(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let visible = self.comms_visible().len();
        let held = self.session.messages.len();
        let total = self.session.inbox_total;
        // The count says what is ON SCREEN, and the server's total says how
        // much the exercise holds. When they differ the surface is showing
        // a page, and a page drawn as if it were the whole traffic is a
        // lie about the exercise.
        let count = if total > held as u64 {
            format!("{} of {}", visible, plural(total as usize, "message"))
        } else {
            plural(visible, "message")
        };
        let ink = self.comms_chip_ink();
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(view::title_h()))
            .px(px(view::PANEL_PAD))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .child(panel_title("Comms", MAP_INK))
                    // The game the traffic belongs to: the inbox is one
                    // exercise's, and a surface that says "COMMS" without
                    // saying whose is a surface about an unknown room.
                    .child(
                        div()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(BODY_SILVER))
                            .child(if self.session.game.is_empty() {
                                "no session".to_string()
                            } else {
                                self.session.game.clone()
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(machine(count, ink))
                    .child(
                        div()
                            .id("comms-compose")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| {
                                if view.comms_composing {
                                    view.comms_composing = false;
                                    cx.notify();
                                } else {
                                    view.open_composer(cx);
                                }
                            }))
                            .child(button("COMPOSE", true, false, self.comms_composing)),
                    )
                    .child(
                        div()
                            .id("comms-refresh")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.refresh_inbox(cx);
                            }))
                            .child(button("REFRESH", true, false, false)),
                    )
                    .child(
                        div()
                            .id("close-comms")
                            .cursor_pointer()
                            .text_size(px(view::pt(view::BODY_PT)))
                            .text_color(rgba(BUTTON_LABEL))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_comms(cx);
                            }))
                            .child("\u{00d7}"),
                    ),
            )
            .into_any_element()
    }

    /// The KIND strip: what sort of traffic is on screen.
    ///
    /// **The assessment strip's idiom, unchanged.** Four small verbless
    /// targets became three: a segmented control is one widget with a
    /// moving part, and this is three targets — nothing to arm, nothing to
    /// get stuck in. GPUI 0.2.2 ships no Tabs and no SegmentedControl, and
    /// the console has never used one.
    ///
    /// The count on each target is the count INSIDE the current scope, so
    /// the numbers on the strip and the rows underneath them are the same
    /// arithmetic: TELEGRAM plus ADMIN is ALL, and a strip whose numbers do
    /// not add up to the list is a strip nobody trusts.
    pub(super) fn comms_tab_strip(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut strip = div()
            .flex()
            .flex_row()
            .gap(px(6.0))
            .px(px(view::PANEL_PAD))
            .pb(px(6.0))
            .flex_shrink_0();
        for (i, tab) in CommsTab::ALL.iter().enumerate() {
            let tab = *tab;
            let picked = self.comms_tab == tab;
            let count = CommsTab::count_in(tab, &self.session.messages, self.comms_scope);
            strip = strip.child(
                div()
                    .id(("comms-tab", i))
                    .cursor_pointer()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(3.0))
                    .when(picked, |d| d.bg(rgba(PANEL_SLATE)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.comms_tab = tab;
                        view.ensure_comms_selection();
                        cx.notify();
                    }))
                    // The picked tab is in the bright ink, not only on a
                    // tint: "which tab am I on" is the one question a tab
                    // strip exists to answer.
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .font_family(view::FACE_HUMAN)
                                    .text_size(px(view::pt(view::DENSE_PT)))
                                    .text_color(rgba(if picked { MAP_INK } else { BODY_SILVER }))
                                    .child(tab.label()),
                            )
                            .child(machine(
                                count.to_string(),
                                if picked { MAP_INK } else { CUT_GREY },
                            )),
                    ),
            );
        }
        strip.into_any_element()
    }

    /// The SCOPE row: which SLICE of the kind is on screen.
    ///
    /// Smaller than the kind strip, and below it, because the scope is the
    /// narrower question: the kind says what sort of traffic this is, and
    /// the scope says how much of it this operator is looking at.
    pub(super) fn comms_scope_strip(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut strip = div()
            .flex()
            .flex_row()
            .gap(px(6.0))
            .px(px(view::PANEL_PAD))
            .pb(px(6.0))
            .flex_shrink_0();
        for (i, scope) in CommsScope::ALL.iter().enumerate() {
            let scope = *scope;
            let picked = self.comms_scope == scope;
            strip = strip.child(
                div()
                    .id(("comms-scope", i))
                    .cursor_pointer()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .when(picked, |d| d.bg(rgba(PANEL_SLATE)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.comms_scope = scope;
                        view.ensure_comms_selection();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(if picked { MAP_INK } else { BODY_SILVER }))
                            .child(scope.label()),
                    ),
            );
        }
        strip.into_any_element()
    }

    /// The mailbox: the traffic the strip and the scope select, newest first.
    ///
    /// **It scrolls, and it clips.** The island has a fixed height and the
    /// list is the one thing inside it that can be longer, so the list
    /// scrolls inside the island and nothing paints outside it — the
    /// defect the old modal had, where a long thread ran out over the
    /// dimmed map.
    pub(super) fn comms_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .id("comms-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            // The scroll viewport paints its own opaque default, which no
            // ancestor's background shows through.
            .bg(rgba(CONSOLE_NIGHT))
            .flex()
            .flex_col();
        let held = self.session.messages.len();
        if self.session.inbox_total > held as u64 {
            list = list.child(
                div()
                    .px(px(view::PANEL_PAD))
                    .pb(px(4.0))
                    .child(note(format!(
                        "Showing {} of {} \u{2014} the server holds more.",
                        held, self.session.inbox_total
                    ))),
            );
        }
        if let Some(why) = self.session.inbox_error.clone() {
            // A READ THAT FAILED is not an empty inbox, and it must never
            // be drawn as one: "no messages" and "we could not ask" are
            // different facts and the operator has to be told which one
            // holds.
            list = list.child(
                div()
                    .px(px(view::PANEL_PAD))
                    .pb(px(6.0))
                    .child(note(format!("The inbox could not be read: {why}.")))
                    .child(
                        div()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(BODY_SILVER.with_alpha(178)))
                            .child("Nothing below is missing traffic \u{2014} it is unread."),
                    ),
            );
        } else {
            let visible = self
                .comms_visible()
                .into_iter()
                .cloned()
                .collect::<Vec<MessageView>>();
            if visible.is_empty() {
                list = list.child(
                    div()
                        .px(px(view::PANEL_PAD))
                        .pb(px(6.0))
                        .child(note(self.comms_empty_sentence())),
                );
            } else {
                for m in visible {
                    list = list.child(self.comms_row(&m, cx));
                }
            }
        }
        list.into_any_element()
    }

    /// What the surface says when the slice on screen holds nothing.
    ///
    /// Each state has its own sentence, because "nothing here" means three
    /// different things: the exercise holds no traffic, this KIND of
    /// traffic has none, or the traffic there is not addressed to this
    /// operator. One sentence for all three would be wrong twice out of
    /// three.
    pub(super) fn comms_empty_sentence(&self) -> String {
        if self.session.messages.is_empty() {
            return if self.session.execution {
                "No messages in this exercise.".to_string()
            } else {
                "No messages \u{2014} and none can arrive until the game is executing.".to_string()
            };
        }
        match self.comms_scope {
            CommsScope::ToMe => "Nothing in this exercise was addressed to you.".to_string(),
            CommsScope::Broadcast => "No broadcasts in this exercise.".to_string(),
            CommsScope::All => match self.comms_tab {
                CommsTab::Telegram => "No telegram traffic in this exercise.".to_string(),
                CommsTab::Admin => "No administrative traffic in this exercise.".to_string(),
                CommsTab::All => "No messages in this exercise.".to_string(),
            },
        }
    }

    /// One mailbox row: who sent it, when, what it opens with, and the two
    /// marks that change the decision to read it — the marking and NEW.
    ///
    /// **A row is a glance, and the sheet is the read.** The old row tried to
    /// be the message: chips, sender, body and verbs on one line, in 400
    /// points, which is why nobody could find the addressees.
    pub(super) fn comms_row(&mut self, m: &MessageView, cx: &mut Context<Self>) -> AnyElement {
        let treatment = CommsTreatment::of(m);
        let kind_ink = treatment.kind_ink();
        let mark_ink = treatment.mark_ink();
        let is_new = self.comms_unseen.contains(&m.id);
        let chosen = self.comms_open_id == Some(m.id);
        let id = m.id;
        let mut marks = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .flex_shrink_0();
        if let Some(mark) = treatment.mark {
            marks = marks.child(comms_chip(mark.label(), mark_ink));
        }
        if is_new {
            // NEW is a STATE, never a blink: the console's law is that
            // arrival is announced by being drawn, not by moving.
            marks = marks.child(comms_chip("NEW", RADAR_CYAN));
        }
        if comms_receipt(m) == Some(false) {
            marks = marks.child(comms_chip("UNREAD", WARNING_SAND));
        }
        let mut who = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .flex_1();
        if treatment.kind == Some(CommsKind::Telegram) {
            // The mark that says "radio traffic", and only radio traffic —
            // ADR-0022's decision, kept: a scope marks the row the eye hunts
            // for, and staff correspondence is not on the net.
            who = who.child(comms_marker(kind_ink));
        }
        who = who
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::DENSE_PT)))
                    .text_color(rgba(MAP_INK))
                    .child(m.sender.clone()),
            );
        if m.assumed {
            who = who.child(comms_chip("ASSUMED", CUT_GREY));
        }
        div()
            .id(("comms-row", id as usize))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .py(px(6.0))
            .px(px(view::PANEL_PAD))
            .flex_shrink_0()
            .cursor_pointer()
            .border_l(px(1.0))
            .border_color(rgba(kind_ink))
            .border_b(px(1.0))
            .when(chosen, |d| d.bg(rgba(PANEL_SLATE)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.select_comms_memo(id, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(who)
                    // THE EXERCISE'S CLOCK, the same one the sheet prints:
                    // two clocks on one surface is two readings of one fact.
                    .child(machine(
                        short_timestamp(if m.assumed_at.trim().is_empty() {
                            &m.at
                        } else {
                            &m.assumed_at
                        }),
                        BODY_SILVER.with_alpha(178),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(BODY_SILVER))
                            .child(comms_preview(&m.content)),
                    )
                    .child(marks),
            )
            .into_any_element()
    }

    /// The DESPATCH SHEET: one message as the paper form the server models.
    ///
    /// The classification is the sheet's own edge, the header is a ruled block
    /// of label/value rows, the body is a well that keeps its paragraphs, and
    /// the foot carries the signature, the receipts and the verbs. That is
    /// what "a formal message" looks like on this console — not a webmail card
    /// (no shadows, no fill, no avatar) and not a chat bubble.
    pub(super) fn comms_memo(&mut self, m: &MessageView, cx: &mut Context<Self>) -> AnyElement {
        let treatment = CommsTreatment::of(m);
        let mark_ink = treatment.mark_ink();
        let kind_ink = treatment.kind_ink();
        let id = m.id;
        let mine = m.author_id == Some(self.session.me);
        let addressed = m.to_me;
        let read = m.read_at.is_some();
        let kind_word = match treatment.kind {
            Some(k) => k.label().to_string(),
            None if m.kind.trim().is_empty() => "UNKNOWN".to_string(),
            None => m.kind.to_uppercase(),
        };
        let rows = self.memo_rows(m);
        let lines: Vec<String> = memo_lines(&m.content)
            .into_iter()
            .map(|l| l.to_string())
            .collect();
        let signature = m
            .assumed_role
            .clone()
            .or_else(|| m.author_name.clone())
            .unwrap_or_else(|| m.sender.clone());

        let mut sheet = div()
            .id("comms-memo")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .m(px(view::PANEL_PAD))
            .border(px(1.0))
            .border_color(rgba(mark_ink))
            .overflow_y_scroll();
        // The band: what this sheet is, in the marking's ink, on the sheet's
        // own top edge. The paper form's coloured border, translated into the
        // console's one stroke.
        sheet = sheet.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(3.0))
                .bg(rgba(PANEL_SLATE))
                .border_b(px(1.0))
                .border_color(rgba(mark_ink))
                .child(tracked(
                    m.class_label.as_str(),
                    view::LABEL_PT,
                    mark_ink,
                ))
                // The band carries the KIND and nothing else: the degree has
                // its own header row, and printing it twice on one sheet is
                // the same fact said two ways.
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(comms_chip(&kind_word, kind_ink)),
                ),
        );
        let mut header = div().flex().flex_col();
        for (label, value) in rows {
            header = header.child(memo_row(label, &value));
        }
        sheet = sheet.child(header);
        // THE BODY: its own well, and one line per line. A raw newline in a
        // child string paints as a space in this toolkit.
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .mx(px(8.0))
            .my(px(8.0))
            .p(px(8.0))
            .bg(rgba(DEEP_WELL))
            .border(px(1.0))
            .border_color(rgba(HAIRLINE_SLATE));
        for line in lines {
            body = body.child(
                div()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::BODY_PT)))
                    .text_color(rgba(MAP_INK))
                    .child(line),
            );
        }
        sheet = sheet.child(body);
        // The foot: signature, receipts and verbs.
        sheet = sheet.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(8.0))
                .pb(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(6.0))
                        .child(kit::mono_caps(
                            "signature",
                            view::LABEL_PT,
                            CUT_GREY,
                        ))
                        .child(
                            div()
                                .font_family(view::FACE_HUMAN)
                                .text_size(px(view::pt(view::BODY_PT)))
                                .text_color(rgba(MAP_INK))
                                .child(signature),
                        ),
                )
                .when(addressed && !m.recipients.is_empty(), |d| {
                    d.child(self.comms_receipts(m))
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .flex_wrap()
                        .when(
                            treatment.kind == Some(CommsKind::Administrative),
                            |d| {
                                d.child(
                                    div()
                                        .id(("comms-reply", id as usize))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            let parent = view
                                                .session
                                                .messages
                                                .iter()
                                                .find(|m| m.id == id)
                                                .cloned();
                                            if let Some(parent) = parent {
                                                view.open_reply(&parent, cx);
                                            }
                                        }))
                                        .child(button("REPLY", true, false, false)),
                                )
                            },
                        )
                        .when(addressed && !read, |d| {
                            d.child(
                                div()
                                    .id(("comms-read", id as usize))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.mark_message_read(id, cx);
                                    }))
                                    .child(button("MARK READ", true, false, false)),
                            )
                        })
                        .when(mine || addressed, |d| {
                            d.child(
                                div()
                                    .id(("comms-remove", id as usize))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.remove_message(id, cx);
                                    }))
                                    .child(button("REMOVE", true, false, false)),
                            )
                        }),
                ),
        );
        sheet.into_any_element()
    }

    /// The sheet's header rows, in the form's own order: who it is from, who
    /// it is for, when it was written, and the boxes the sender filled.
    ///
    /// **An empty field is OMITTED, never drawn as a dash.** The paper form
    /// has no such line and neither does the record: printing an em-dash for
    /// a number nobody wrote is the console claiming a field the message does
    /// not have. There is no SUBJECT row for the same reason — the concept
    /// gives the message no subject, and inventing one would put a word on the
    /// record Minos never received.
    pub(super) fn memo_rows(&self, m: &MessageView) -> Vec<(&'static str, String)> {
        let mut rows: Vec<(&'static str, String)> = Vec::new();
        let from = match (&m.assumed_role, &m.author_name) {
            (Some(role), Some(author)) => {
                format!("{role} \u{00b7} sent by {author}")
            }
            (Some(role), None) => role.clone(),
            (None, Some(author)) => author.clone(),
            (None, None) => m.sender.clone(),
        };
        rows.push(("FROM", from));
        if m.broadcast {
            rows.push(("TO", "everyone in the exercise".to_string()));
        } else {
            let names = |kind: &str| -> String {
                m.recipients
                    .iter()
                    .filter(|r| r.kind == kind || r.kind.is_empty())
                    .map(|r| self.comms_name_of(r.user_id))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            // A live arrival carries no recipient KINDS, so the two lists are
            // read off one: what the console cannot separate it names as one
            // list rather than guessing which half is which.
            let to = names("to");
            let cc = if m
                .recipients
                .iter()
                .any(|r| r.kind == "cc")
            {
                names("cc")
            } else {
                String::new()
            };
            if to.is_empty() {
                rows.push((
                    "TO",
                    m.recipients
                        .iter()
                        .map(|r| self.comms_name_of(r.user_id))
                        .collect::<Vec<_>>()
                        .join(", "),
                ));
            } else {
                rows.push(("TO", to));
                if !cc.is_empty() {
                    rows.push(("CC", cc));
                }
            }
        }
        let date = if m.assumed_at.trim().is_empty() {
            memo_stamp(&m.at)
        } else {
            memo_stamp(&m.assumed_at)
        };
        if !date.is_empty() {
            rows.push(("DATE", date));
        }
        if !m.degree.trim().is_empty() {
            rows.push(("DEGREE", m.degree.clone()));
        }
        for (label, value) in [
            ("NUMBER", &m.registration_number),
            ("CALLSIGN", &m.callsign),
            ("GROUP", &m.group_name),
            ("PER", &m.per),
            ("NOTE", &m.sending_note),
        ] {
            if !value.trim().is_empty() {
                rows.push((label, value.clone()));
            }
        }
        if m.sender_deleted_at.is_some() {
            rows.push((
                "STATE",
                "withdrawn by its author \u{2014} still on the record".to_string(),
            ));
        }
        rows
    }

    /// The receipt matrix, on the sheet's own foot: who was addressed and who
    /// has read it.
    ///
    /// The sender is the reader this is drawn FOR — a receipt is the one thing
    /// a sender cannot otherwise know. A broadcast has none: the server refuses
    /// a receipt for a message nobody was addressed by.
    pub(super) fn comms_receipts(&self, m: &MessageView) -> AnyElement {
        let mut col = div().flex().flex_col().gap(px(2.0)).child(kit::mono_caps(
            "receipts",
            view::LABEL_PT,
            CUT_GREY,
        ));
        for r in &m.recipients {
            if r.deleted {
                continue;
            }
            let state = if r.read_at.is_some() {
                ("READ", CUT_GREY)
            } else {
                ("UNREAD", WARNING_SAND)
            };
            let list = if r.kind.is_empty() { "" } else { r.kind.as_str() };
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(BODY_SILVER))
                            .child(format!(
                                "{} {}",
                                self.comms_name_of(r.user_id),
                                list.to_uppercase()
                            )),
                    )
                    .child(div().flex_1())
                    .child(machine(state.0, state.1)),
            );
        }
        col.into_any_element()
    }

    /// The messages the kind strip and the scope row select.
    pub(super) fn comms_visible(&self) -> Vec<&MessageView> {
        self.session
            .messages
            .iter()
            .filter(|m| self.comms_tab.shows(&m.kind) && self.comms_scope.shows(m))
            .collect()
    }

    /// The ink the comms chip carries: the newest traffic's own kind's ink.
    ///
    /// The console's law is that state is STATED, not animated: the chip
    /// says what kind of traffic arrived last, in that kind's colour, and
    /// the operator reads the colour instead of watching for a flash.
    pub(super) fn comms_chip_ink(&self) -> Rgba {
        self.comms_latest_ink.unwrap_or(BODY_SILVER)
    }

    /// How many of the held messages the operator has not looked at.
    pub(super) fn comms_unseen_count(&self) -> usize {
        self.session
            .messages
            .iter()
            .filter(|m| self.comms_unseen.contains(&m.id))
            .count()
    }

    /// The band's comms chip: the count, in the newest traffic's own ink,
    /// and the unseen count beside it.
    ///
    /// **The chip is the console's announcement.** There is no toast and no
    /// flash — the console's law is that a state is stated — so the band
    /// says what arrived, in the ink that kind of traffic carries, and how
    /// much of it the operator has not looked at.
    pub(super) fn comms_chip(&mut self) -> AnyElement {
        let count = self.session.messages.len();
        let ink = self.comms_chip_ink();
        let unseen = self.comms_unseen_count();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(kit::RADIUS))
            .border(px(kit::EDGE_WIDTH))
            .border_color(rgba(kit::EDGE_INK))
            .child(kit::mono_caps("comms", view::MACHINE_PT, kit::MUTED_INK))
            .child(kit::machine(count.to_string(), view::MACHINE_PT, ink))
            .when(unseen > 0, |d| {
                d.child(kit::mono_caps(
                    format!("{unseen} new"),
                    view::MACHINE_PT,
                    WARNING_SAND,
                ))
            })
            .into_any_element()
    }

    /// The DISPATCH FORM: the pickers the server honours, the form's own
    /// boxes, the one body well, and the SEND.
    ///
    /// **The envelope is a disclosure, and the line in front of it is the
    /// draft's state.** The island is short and the sheet beside it needs the
    /// room; an operator reading `TELEGRAM · TERBATAS · SEGERA · BRAVO-1` knows
    /// what SEND will send without opening anything.
    pub(super) fn comms_composer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let armed = self.session.execution;
        let status = self.msg_status.clone();
        let mut col = div()
            .id("comms-dispatch")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.0))
            .px(px(view::PANEL_PAD))
            .py(px(view::PANEL_PAD))
            .overflow_y_scroll();
        col = col.child(section("dispatch"));
        col = col.child(self.comms_origin_line(cx));
        col = col.child(self.comms_kind_picker(cx));
        col = col.child(self.comms_identity_picker(cx));
        col = col.child(self.comms_audience_picker(cx));
        col = col.child(self.comms_envelope_line(cx));
        if self.comms_pickers_open {
            col = col.child(self.comms_envelope_boxes(cx));
            col = col.child(self.comms_degree_picker(cx));
            col = col.child(self.comms_mark_picker(cx));
        }
        if self.msg_draft.reply_to.is_some() {
            col = col.child(self.comms_reply_line(cx));
        }
        col = col.child(kit::mono_caps("message", view::LABEL_PT, CUT_GREY));
        col = col.child(self.comms_body_field(cx));
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("telegram-send")
                        .cursor_pointer()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.send_telegram(cx);
                        }))
                        .child(button("SEND", false, !armed, false)),
                )
                .child(status_line(&status)),
        );
        // The phase gate is the one thing the composer has to say for
        // itself: a write the server will refuse is a write the console
        // states before it is attempted.
        if !armed {
            col = col.child(
                div()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::LABEL_PT)))
                    .text_color(rgba(BODY_SILVER.with_alpha(178)))
                    .child(
                        "Composing is a write, and the server takes messages only in execution.",
                    ),
            );
        }
        col.into_any_element()
    }

    /// The form's one-line truth about WHERE a send would speak from.
    ///
    /// The server resolves this, not the console: a persona speaks from the
    /// node the operator named, and a commander speaks from the post they
    /// hold. When the chain cannot be resolved the composer says why and the
    /// SEND is not offered — the console hides a verb the server would refuse.
    pub(super) fn comms_origin_line(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .flex_wrap();
        row = row.child(kit::mono_caps("from", view::LABEL_PT, CUT_GREY));
        if self.msg_draft.kind == CommsKind::Administrative {
            return row
                .child(comms_value_chip("the staff net", CUT_GREY))
                .into_any_element();
        }
        if self.msg_address.busy {
            return row
                .child(comms_value_chip("reading the chain\u{2026}", CUT_GREY))
                .into_any_element();
        }
        match (&self.msg_address.data, &self.msg_address.error) {
            (Some(address), _) => {
                if let Some(origin) = &address.origin {
                    row = row.child(comms_value_chip(&origin.name, MAP_INK));
                    if !origin.kind.is_empty() {
                        row = row.child(comms_chip(&origin.kind.to_uppercase(), CUT_GREY));
                    }
                    return row.into_any_element();
                }
                row.child(comms_value_chip("no origin published", CUT_GREY))
                    .into_any_element()
            }
            (None, Some(why)) => row
                .child(
                    div()
                        .font_family(view::FACE_HUMAN)
                        .text_size(px(view::pt(view::LABEL_PT)))
                        .text_color(rgba(WARNING_SAND))
                        .child(why.clone()),
                )
                .into_any_element(),
            (None, None) if self.comms_is_staff() => {
                let mut row = row.child(
                    div()
                        .font_family(view::FACE_HUMAN)
                        .text_size(px(view::pt(view::LABEL_PT)))
                        .text_color(rgba(BODY_SILVER.with_alpha(178)))
                        .child(
                            "name the node this speaks from \u{2014} the role says who, \
                             the node says where from",
                        ),
                );
                // The disclosure opens the node picker, which is where the
                // answer to this sentence lives. A note with no way to act on
                // it is a dead end.
                row = row.child(
                    div()
                        .id("comms-origin-open")
                        .cursor_pointer()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.comms_pickers_open = true;
                            cx.notify();
                        }))
                        .child(button("AS / FROM", true, false, self.comms_pickers_open)),
                );
                row.into_any_element()
            }
            (None, None) => row
                .child(comms_value_chip("reading\u{2026}", CUT_GREY))
                .into_any_element(),
        }
    }

    /// The composer's envelope, on one line: what a SEND would send, and the
    /// disclosure that opens the controls behind it.
    ///
    /// **It is the draft's state, not a caption of it.** The kind, the
    /// marking, the degree and the audience are the four things the
    /// server reads, and the operator picks them on the line BEHIND this
    /// one — so this line has to name them exactly, or it is a decoration.
    pub(super) fn comms_envelope_line(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.msg_draft.kind;
        let mark = self.msg_draft.mark;
        let degree = self
            .session
            .msg_degrees
            .iter()
            .find(|d| d.id == self.msg_draft.degree)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| format!("{}", self.msg_draft.degree));
        let audience = self.comms_audience_summary();
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        row = row.child(
            div()
                .id("comms-envelope")
                .cursor_pointer()
                .on_click(cx.listener(|view, _, _, cx| {
                    // The same verb opens and closes the controls: a
                    // disclosure that can only be opened is a drawer.
                    view.comms_pickers_open = !view.comms_pickers_open;
                    cx.notify();
                }))
                .child(button("ENVELOPE", true, false, self.comms_pickers_open)),
        );
        row = row.child(comms_chip(kind.label(), kind.ink()));
        row = row.child(comms_chip(mark.label(), mark.ink()));
        row = row.child(comms_value_chip(&degree, CUT_GREY));
        row = row.child(comms_value_chip(&audience, CUT_GREY));
        row.into_any_element()
    }

    /// Who the draft goes to, in one phrase.
    ///
    /// The names come from the chain (call signs) and fall back to the roster,
    /// and the phrase says the list as well: a message to two posts and a
    /// message to one are different dispatches, and a reader must not have to
    /// count chips.
    pub(super) fn comms_audience_summary(&self) -> String {
        let mut names: Vec<String> = self
            .msg_draft
            .to
            .iter()
            .map(|u| self.comms_name_of(*u))
            .collect();
        names.extend(self.msg_draft.cc.iter().map(|u| self.comms_name_of(*u)));
        match names.len() {
            0 => "everyone".to_string(),
            1 => names[0].clone(),
            _ => format!("{} and {}", names[0], plural(names.len() - 1, "other")),
        }
    }

    /// The KIND picker.
    ///
    /// ADMINISTRATIVE is the Game Master's traffic and the server refuses
    /// it from anybody else ("Administrative messages pass between the
    /// Judges and the Game Master"), so a seat that cannot send it is
    /// never offered it.
    pub(super) fn comms_kind_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let staff = self.comms_is_staff();
        let picked = self.msg_draft.kind;
        let kinds = comms_offered_kinds(staff);
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        row = row.child(kit::mono_caps("kind", view::LABEL_PT, CUT_GREY));
        for (i, kind) in kinds.iter().enumerate() {
            let kind = *kind;
            let on = picked == kind;
            row = row.child(
                div()
                    .id(("comms-kind", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.set_msg_kind(kind);
                        view.request_addressing(cx);
                        cx.notify();
                    }))
                    .child(button(kind.label(), true, false, on)),
            );
        }
        row.into_any_element()
    }

    /// The MARKING picker.
    ///
    /// **Only TERBUKA may be a broadcast** ("A message with no `to` and no
    /// `cc` is a broadcast, and only `TERBUKA` may be a broadcast"), so
    /// with nobody named the picker offers the one marking the server will
    /// take rather than offering two it will refuse.
    pub(super) fn comms_mark_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let addressed = !self.msg_draft.to.is_empty() || !self.msg_draft.cc.is_empty();
        let marks = comms_offered_marks(addressed);
        let picked = self.msg_draft.mark;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        row = row.child(kit::mono_caps("mark", view::LABEL_PT, CUT_GREY));
        for (i, mark) in marks.iter().enumerate() {
            let mark = *mark;
            let on = picked == mark;
            row = row.child(
                div()
                    .id(("comms-mark", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.msg_draft.mark = mark;
                        cx.notify();
                    }))
                    .child(button(mark.label(), true, false, on)),
            );
        }
        row.into_any_element()
    }

    /// The DEGREE picker: the server's own catalogue, never a guessed
    /// number.
    pub(super) fn comms_degree_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let picked = self.msg_draft.degree;
        let degrees = self.session.msg_degrees.clone();
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        row = row.child(kit::mono_caps("degree", view::LABEL_PT, CUT_GREY));
        if degrees.is_empty() {
            row = row.child(
                div()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::LABEL_PT)))
                    .text_color(rgba(BODY_SILVER.with_alpha(178)))
                    .child(
                        "no degrees published \u{2014} the server refuses a message without one",
                    ),
            );
        }
        for (i, degree) in degrees.iter().enumerate() {
            let did = degree.id;
            let name = degree.name.clone();
            let on = picked == did;
            row = row.child(
                div()
                    .id(("comms-degree", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.msg_draft.degree = did;
                        cx.notify();
                    }))
                    .child(button(&name, true, false, on)),
            );
        }
        row.into_any_element()
    }

    /// The AUDIENCE: the posts the chain says this origin can reach, as call
    /// signs and posts, with the copies the chain obliges.
    ///
    /// **It is the server's answer, not the roster.** The roster does not say
    /// who holds a command post, so a picker built from it offers recipients
    /// the send refuses ("A Telegram message is addressed to a command post,
    /// and `X` holds none in this game"). For ADMINISTRATIVE mail — which walks
    /// no chain — the roster IS the answer, and it says so.
    pub(super) fn comms_audience_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let admin = self.msg_draft.kind == CommsKind::Administrative;
        let mut col = div().flex().flex_col().gap(px(4.0));
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        row = row.child(kit::mono_caps("to", view::LABEL_PT, CUT_GREY));
        // The target: where the next pick lands.
        for (i, target) in [AudienceTarget::To, AudienceTarget::Cc].iter().enumerate() {
            let t = *target;
            let on = self.msg_audience_target == t;
            row = row.child(
                div()
                    .id(("comms-target", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.msg_audience_target = t;
                        cx.notify();
                    }))
                    .child(button(t.label(), true, false, on)),
            );
        }
        // The names already chosen, so the row is the draft and not a menu.
        let mut chosen = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        for (i, id) in self.msg_draft.to.clone().iter().enumerate() {
            let uid = *id;
            chosen = chosen.child(
                div()
                    .id(("comms-to", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.toggle_audience(uid, cx);
                    }))
                    .child(comms_seat_chip(&format!("{} \u{00b7} TO", self.comms_name_of(uid)), true)),
            );
        }
        let required = self.required_cc();
        let mut cc_index = 0usize;
        for id in self.msg_draft.cc.clone() {
            // THE CHAIN'S COPIES ARE LOCKED. They are not the operator's to
            // remove: a telegram that drops one is refused at send, so the
            // chip says so and has no press handler.
            if required.contains(&id) {
                chosen = chosen.child(comms_locked_chip(&format!(
                    "{} \u{00b7} CC",
                    self.comms_name_of(id)
                )));
                continue;
            }
            let uid = id;
            chosen = chosen.child(
                div()
                    .id(("comms-cc", cc_index))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.toggle_audience(uid, cx);
                    }))
                    .child(comms_seat_chip(&format!("{} \u{00b7} CC", self.comms_name_of(uid)), true)),
            );
            cc_index += 1;
        }
        col = col.child(row.child(chosen));
        // The pool: the posts to pick, or the server's sentence about why
        // there are none.
        let mut pool = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        if admin {
            let seats = self.session.msg_audience.clone();
            if seats.is_empty() {
                pool = pool.child(
                    div()
                        .font_family(view::FACE_HUMAN)
                        .text_size(px(view::pt(view::LABEL_PT)))
                        .text_color(rgba(BODY_SILVER.with_alpha(178)))
                        .child("no seats to address \u{2014} this goes to the whole exercise"),
                );
            }
            for (i, seat) in seats.iter().enumerate() {
                let uid = seat.user_id;
                if self.msg_draft.to.contains(&uid) || self.msg_draft.cc.contains(&uid) {
                    continue;
                }
                let name = seat.name.clone();
                pool = pool.child(
                    div()
                        .id(("comms-seat", i))
                        .cursor_pointer()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.toggle_audience(uid, cx);
                        }))
                        .child(comms_seat_chip(&name, false)),
                );
            }
        } else {
            match (self.msg_address.busy, &self.msg_address.data) {
                (true, _) => {
                    pool = pool.child(
                        div()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::LABEL_PT)))
                            .text_color(rgba(BODY_SILVER.with_alpha(178)))
                            .child("reading the chain\u{2026}"),
                    );
                }
                (false, Some(address)) => {
                    let people = address.addressees.clone();
                    for (i, person) in people.iter().enumerate() {
                        let uid = person.user_id;
                        if self.msg_draft.to.contains(&uid) || self.msg_draft.cc.contains(&uid) {
                            continue;
                        }
                        let label = post_label(person);
                        pool = pool.child(
                            div()
                                .id(("comms-post", i))
                                .cursor_pointer()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.toggle_audience(uid, cx);
                                }))
                                .child(comms_seat_chip(&label, false)),
                        );
                    }
                    if address.addressees.is_empty() && address.blocked.is_empty() {
                        pool = pool.child(
                            div()
                                .font_family(view::FACE_HUMAN)
                                .text_size(px(view::pt(view::LABEL_PT)))
                                .text_color(rgba(BODY_SILVER.with_alpha(178)))
                                .child(
                                    "the chain reaches nobody from this origin \u{2014} \
                                     a broadcast still goes to the whole exercise",
                                ),
                        );
                    }
                }
                (false, None) => {}
            }
        }
        col = col.child(pool);
        // The ladder, for the first TO target: where the message travels.
        if let (Some(address), Some(target)) = (
            self.msg_address.data.as_ref(),
            self.msg_draft.to.first().copied(),
        ) {
            let route = chain_route(address, target);
            if route.len() > 1 {
                let mut ladder = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .flex_wrap();
                for (i, hop) in route.iter().enumerate() {
                    if i > 0 {
                        ladder = ladder.child(machine("\u{2192}", CUT_GREY));
                    }
                    ladder = ladder.child(comms_value_chip(
                        hop,
                        if i == 0 || i + 1 == route.len() {
                            MAP_INK
                        } else {
                            CUT_GREY
                        },
                    ));
                }
                col = col.child(ladder);
            }
            // The posts the chain cannot reach, with the sentence to act on.
            for broken in &address.blocked {
                let name = broken
                    .post
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "a post".to_string());
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .font_family(view::FACE_HUMAN)
                                .text_size(px(view::pt(view::LABEL_PT)))
                                .text_color(rgba(BUTTON_LABEL))
                                .child(format!("{name} \u{2014} {}", broken.detail)),
                        ),
                );
            }
        }
        col.into_any_element()
    }

    /// The IDENTITY picker: the role a judge speaks AS, and the node it
    /// speaks FROM.
    ///
    /// **Judge-side only.** The server refuses a telegram from anybody
    /// else that claims an identity ("only the Game Master may send as a
    /// scenario role"), so a seat that is not on the judge side is never
    /// offered one. And a judge sending a TELEGRAM needs both halves: the
    /// role says WHO is speaking ("A Telegram message from the Game Master
    /// or a Judge must be sent AS a scenario role") and the node says WHERE
    /// FROM ("A Telegram message sent as a scenario role must name the node
    /// it speaks FROM").
    ///
    /// An ADMINISTRATIVE message needs neither, so the picker is not
    /// drawn for one — a control the server does not read is a control
    /// that lies.
    pub(super) fn comms_identity_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let staff = self.comms_is_staff();
        if !comms_offers_identity(staff, self.msg_draft.kind) {
            return div().into_any_element();
        }
        // ONE line: the role and the node, side by side. They are two
        // halves of one fact — who is speaking, and where from — so they
        // are read together.
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .flex_wrap();
        let picked_role = self.msg_draft.assumed_role;
        row = row.child(kit::mono_caps("as", view::LABEL_PT, CUT_GREY));
        for (i, role) in self.session.msg_roles.clone().iter().enumerate() {
            let rid = role.id;
            let name = role.name.clone();
            let on = picked_role == Some(rid);
            row = row.child(
                div()
                    .id(("comms-role", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.msg_draft.assumed_role = Some(rid);
                        cx.notify();
                    }))
                    .child(button(&name, true, false, on)),
            );
        }
        let picked_node = self.msg_draft.hierarchy_node;
        row = row.child(kit::mono_caps("from", view::LABEL_PT, CUT_GREY));
        for (i, group) in self.session.groups.clone().iter().enumerate() {
            let gid = group.group_id;
            let name = group.name.clone();
            let on = picked_node == Some(gid);
            row = row.child(
                div()
                    .id(("comms-node", i))
                    .cursor_pointer()
                    // THE NODE CHOOSES THE ORIGIN, so it re-asks the chain:
                    // one node's reach is not another's.
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.msg_draft.hierarchy_node = Some(gid);
                        view.request_addressing(cx);
                        cx.notify();
                    }))
                    .child(button(&name, true, false, on)),
            );
        }
        row.into_any_element()
    }

    /// The form's own five boxes, under the ENVELOPE disclosure.
    ///
    /// Concept [7] marks all five "?" — `Panggilan`, `Instr. Mengirim`,
    /// `Grup`, `Per` and the registration number — and Minos keeps them as
    /// free text with the concept's own limits. They are drawn only when the
    /// disclosure is open: the envelope line above already says what the send
    /// will carry, and five rows of empty boxes is a form nobody asked for.
    pub(super) fn comms_envelope_boxes(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(px(4.0));
        for (idx, label, hint) in [
            (26, "number", "Nomor \u{2014} as the form prints it"),
            (27, "call sign", "Panggilan"),
            (28, "sending note", "Instr. Mengirim"),
            (29, "group", "Grup"),
            (30, "per", "Per"),
        ] {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(76.0)).flex_shrink_0().child(kit::mono_caps(
                        label,
                        view::LABEL_PT,
                        CUT_GREY,
                    )))
                    .child(div().flex_1().min_w_0().child(self.compose_field(idx, cx)))
                    .when(!hint.is_empty(), |d| {
                        d.child(
                            div()
                                .w(px(94.0))
                                .flex_shrink_0()
                                .child(kit::note(hint, CUT_GREY)),
                        )
                    }),
            );
        }
        col.into_any_element()
    }

    /// The reply the draft answers, and the way to stop answering it.
    pub(super) fn comms_reply_line(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let parent = self
            .msg_draft
            .reply_to
            .and_then(|id| self.session.messages.iter().find(|m| m.id == id).cloned());
        let label = match parent {
            Some(p) => format!("RE: {} \u{00b7} {}", p.sender, memo_stamp(&p.assumed_at)),
            None => "RE: a message this console no longer holds".to_string(),
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(kit::mono_caps("reply", view::LABEL_PT, CUT_GREY))
            .child(
                div()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::LABEL_PT)))
                    .text_color(rgba(BODY_SILVER))
                    .child(label),
            )
            .child(
                div()
                    .id("comms-reply-clear")
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.msg_draft.reply_to = None;
                        cx.notify();
                    }))
                    .child(button("\u{00d7}", true, false, false)),
            )
            .into_any_element()
    }

    /// The BODY: three lines of well, because a despatch is written in
    /// paragraphs and one line of a message is a text box.
    ///
    /// `Shift+Enter` breaks the line and `Enter` sends ([`Self::compose_key`]),
    /// which is the shape every mail client uses and the shape the console's
    /// single-line field did not.
    pub(super) fn comms_body_field(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let idx = 12;
        let handle = match self.compose_handles[idx].clone() {
            Some(h) => h,
            None => {
                let h = cx.focus_handle();
                self.compose_handles[idx] = Some(h.clone());
                h
            }
        };
        let text = self.msg_draft.content.clone();
        let empty = text.is_empty();
        let lines = memo_lines(&text).len().max(1);
        let focused = self.compose_focus == idx;
        let mut col = div()
            .id("comms-body")
            .track_focus(&handle)
            .cursor(CursorStyle::IBeam)
            .h(px(view::field_h() * 3.0))
            .w_full()
            .px(px(6.0))
            .py(px(4.0))
            .rounded(px(CONTROL_RADIUS))
            .bg(rgba(DEEP_WELL))
            .border(px(1.0))
            .border_color(rgba(if focused { RADAR_CYAN } else { HAIRLINE_SLATE }))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    window.focus(&handle);
                    view.compose_focus = idx;
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                view.compose_key(idx, &ev.keystroke, window, cx);
            }));
        if empty {
            col = col.child(
                div()
                    .font_family(view::FACE_HUMAN)
                    .text_size(px(view::pt(view::BODY_PT)))
                    .text_color(rgba(IDLE_GREY))
                    .child("\u{2014}"),
            );
        } else {
            for line in memo_lines(&text) {
                col = col.child(
                    div()
                        .font_family(view::FACE_HUMAN)
                        .text_size(px(view::pt(view::BODY_PT)))
                        .text_color(rgba(MAP_INK))
                        .child(line.to_string()),
                );
            }
        }
        if focused {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(12.0))
                            .bg(rgba(RADAR_CYAN)),
                    )
                    .child(kit::mono_caps(
                        format!("{lines} line(s) \u{00b7} shift+enter breaks"),
                        view::LABEL_PT,
                        CUT_GREY,
                    )),
            );
        }
        col.into_any_element()
    }

    /// Pick the kind, and take the identity with it.
    ///
    /// An ADMINISTRATIVE message is staff correspondence and needs no
    /// assumed role and no node; a TELEGRAM from the Game Master needs
    /// both. So changing the kind drops the identity the new kind does
    /// not want — the draft never carries an identity the server refuses.
    pub(super) fn set_msg_kind(&mut self, kind: CommsKind) {
        self.msg_draft.kind = kind;
        if kind == CommsKind::Administrative {
            self.msg_draft.assumed_role = None;
            self.msg_draft.hierarchy_node = None;
            self.msg_draft.reply_to = None;
        }
        // A CHAIN IS A TELEGRAM'S. The audience a telegram may reach is not
        // the staff net an administrative message goes to, so the lists are
        // not carried across the kind: a draft that kept them would send to
        // people the new kind's picker never offered.
        self.msg_draft.to.clear();
        self.msg_cc_manual.clear();
        self.msg_draft.cc.clear();
        self.msg_address = MsgAddressState::default();
    }

    /// Put a seat in the picker's TARGET list, or take it out again.
    ///
    /// The two lists are exclusive here: the server takes a seat in `to`
    /// and the same seat in `cc`, and a draft that says both is a draft
    /// that says two things about one seat. So a pick in the target list
    /// takes the seat out of the other one.
    ///
    /// **The CC list is derived, not edited.** The chain's copies are added
    /// for the operator ([`Self::sync_draft_cc`]) and cannot be removed here,
    /// because a telegram that drops one is refused at send.
    pub(super) fn toggle_audience(&mut self, user_id: i64, cx: &mut Context<Self>) {
        let into_cc = self.msg_audience_target == AudienceTarget::Cc;
        if into_cc {
            if self.msg_cc_manual.contains(&user_id) {
                self.msg_cc_manual.retain(|id| *id != user_id);
            } else if !self.required_cc().contains(&user_id) {
                self.msg_cc_manual.push(user_id);
                self.msg_draft.to.retain(|id| *id != user_id);
            }
        } else if self.msg_draft.to.contains(&user_id) {
            self.msg_draft.to.retain(|id| *id != user_id);
        } else if self.required_cc().contains(&user_id) {
            // A POST ON THE CHAIN IS COPIED, NOT ADDRESSED. The server refuses
            // one person in `to` and `cc` at once, and the middle of a chain
            // is what the chain obliges a copy to — so the pick is refused
            // here rather than sent as a draft the server would reject.
            return;
        } else {
            self.msg_draft.to.push(user_id);
            self.msg_cc_manual.retain(|id| *id != user_id);
        }
        self.sync_draft_cc();
        // A broadcast may only be TERBUKA, so dropping the last name puts
        // the marking back where the server will take it.
        if self.msg_draft.to.is_empty() && self.msg_draft.cc.is_empty() {
            self.msg_draft.mark = CommsMark::Open;
        }
        cx.notify();
    }

    /// REFRESH: re-read the inbox.
    ///
    /// The strip filters what the console already holds, so this is not a
    /// filter request — it is a REFRESH, for the operator who suspects the
    /// list is behind. The chain is re-read with it when the dispatch form is
    /// open, because a task organisation that changed under the operator is
    /// exactly the thing this verb exists for.
    pub(super) fn refresh_inbox(&mut self, cx: &mut Context<Self>) {
        if self.msg_busy {
            return;
        }
        self.msg_busy = true;
        self.msg_status = Status::pending("refreshing\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::RefreshInbox);
        if self.comms_composing {
            // Force the read: the cached answer is what the operator has just
            // stopped trusting.
            self.msg_address.data = None;
            self.request_addressing(cx);
        }
        cx.notify();
    }

    /// MARK READ: record this caller's receipt on one addressed message.
    ///
    /// Only ever offered on a message this caller was addressed by: the
    /// server refuses a receipt for anybody else ("A message sent to
    /// everybody has no individual receipt").
    pub(super) fn mark_message_read(&mut self, message_id: i64, cx: &mut Context<Self>) {
        if self.msg_busy {
            return;
        }
        self.msg_busy = true;
        self.msg_status = Status::pending("recording\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::MarkMessageRead { message_id });
        cx.notify();
    }

    /// REMOVE: withdraw it (the author) or hide it (an addressee).
    pub(super) fn remove_message(&mut self, message_id: i64, cx: &mut Context<Self>) {
        if self.msg_busy {
            return;
        }
        self.msg_busy = true;
        self.msg_status = Status::pending("removing\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::DeleteMessage { message_id });
        cx.notify();
    }

    /// The comms island's door: it opens and it closes, and it does not
    /// touch the other surfaces.
    ///
    /// **Closing is the operator's LOOK.** The unseen set is what arrived
    /// while the surface was shut; the operator has now read the traffic,
    /// so the next arrivals start a fresh count. That is why the clear
    /// happens on the CLOSE and not on the open: opening shows the NEW
    /// chips, and clearing on the open would take them away in the same
    /// frame.
    pub(super) fn toggle_comms(&mut self, cx: &mut Context<Self>) {
        if self.comms_open {
            self.comms_open = false;
            self.comms_unseen.clear();
            let newest = self
                .session
                .messages
                .iter()
                .map(|m| m.id)
                .max()
                .unwrap_or(0);
            if newest > self.comms_seen_max {
                self.comms_seen_max = newest;
            }
        } else {
            self.comms_open = true;
            // The newest memo is what an operator opening comms wants, and a
            // pane with nothing in it while the list shows twenty reads as a
            // broken surface.
            if self.comms_open_id.is_none() {
                self.comms_open_id = self.session.messages.iter().map(|m| m.id).max();
            }
            if self.comms_composing {
                self.request_addressing(cx);
            }
        }
        cx.notify();
    }
}
