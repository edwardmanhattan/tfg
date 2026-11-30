# ADR-0028: The comms surface is a mail window, and the chain decides who it may reach

ADR-0022 gave the console a live inbox and a real composer, and it did both against the
roster. That was the one read the console had, and it is the wrong one: a roster names
people and never the post they hold, so the picker offered recipients the send refuses,
the copies a Telegram's chain obliges were never computed, and a commander on a seat that
cannot read the roster saw an empty audience row. The messages themselves were drawn as
chip rows, so what the server models — a formal despatch with a header block, a signature
and receipts — was invisible.

This ADR amends ADR-0022 rather than replacing it. The live path, the merge by id, the
marking inks, the tab strip and the "an island, never a dim" rule all stand.

## Status

Accepted. Slices 1–6 are built and unit-tested; the surface is verified against the
deployed development API for the states that deployment can show (see Verified).

## Context

Minos's messaging contract was re-read from the server's own source and probed against the
deployed API (2026-11-08). What it says, in the console's words:

- **`GET /games/{id}/messages/addressing`** answers *where a Telegram would come from, who
  it may go to and what the chain obliges the sender to copy*. `read` on `/games/messages`,
  participants only, **execution only**.
- The answer is `{origin, addressees[], blocked[]}`: an origin post (`node` or `hull`), each
  reachable post with its commander's **call sign**, its post, and the `required_cc` its
  chain obliges, and each post the chain cannot reach with a machine reason **and a
  sentence**. Probed live: a commander's own read returns their hull as `origin`, an
  addressee list and a break list, and the same read with `id_hierarchy_node` is REFUSED for
  them ("A commander speaks from the post they hold").
- **Staff are always read as a persona**, so `id_hierarchy_node` is mandatory for them
  (`participantIsStaff = is_judge_side || RunsTheExercise` — and Minos seeds the Game Master
  with `is_judge_side: false`, so the roster flag alone is NOT the staff rule).
- The chain is *up to the lowest common ancestor and back down*; the strict interior posts
  are the required CCs, outermost of each leg first. Extra CCs are allowed; a missing
  required one is a 400 at send. A middle post with a force and no commander breaks the
  chain, and so does an unplaced hull and another tree.
- **Administrative mail walks no chain**, is staff-only, and is the only kind that can be
  replied to.
- The send also carries five free-text boxes — `callsign`, `sending_note`, `group_name`,
  `per`, `registration_number` — which the console hard-coded empty and never drew.

## Decision

### The audience comes from the chain, not the roster

The composer asks the addressing read and builds its picker from the answer: the origin it
would speak from, the posts it may reach by call sign, the copies the chain obliges, and
the posts it cannot reach with the server's sentence. The read is asked on the composer's
opening, on a changed origin or kind, and on REFRESH, and it is keyed by the node it was
asked with — the node chooses the origin, so an answer that lands after the operator has
changed their mind is dropped.

The console's staff predicate is now the server's: the game role's transition grant (read
with the role matrix, `None` when the matrix is the administrator's read) falling back to
the console's existing role-name reading *only* for the unknowable case. The roster's
`is_judge_side` alone is not it.

**The required copies are carried, locked and visible.** Picking a TO target adds the union
of its `required_cc` in chain order; those chips are drawn with `kit::tag`'s dashed edge and
have no press handler, because a Telegram that drops one is refused. Extra CCs stay the
operator's to add and remove. A post on the chain cannot be ADDRESSED as well as copied —
the server refuses one person in `to` and `cc` at once — so the middle of a chain is only
ever a copy.

### The message is drawn as the form it is

The reading pane prints a **sheet**: the marking's label in its ink on the sheet's own 1px
edge, a ruled header block (FROM with `ASSUMED` / `sent by`, TO, CC, DATE, DEGREE, NUMBER,
CALLSIGN, GROUP, PER, NOTE, and a withdrawal state), the body in a well **with its
paragraphs kept**, the signature, the receipt matrix for addressed messages, and the verbs
(REPLY on administrative mail, MARK READ, REMOVE). An absent field is omitted, not drawn as
a dash; there is **no SUBJECT**, because the form has none.

`DATE` is the **assumed** stamp in the concept's own `DD/MM/YYYY HH:mm:ss`. The exercise's
clock is deliberately offset from the wall clock (ADR-0004), so a per-message comparison of
the two would print a divergence on every sheet; the pause is stated where the clock is,
not on a message.

### The surface is a mail window

Two panes: the mailbox on the left, the sheet or the dispatch form on the right. The island
grows to 760 points and yields to the window, folding to one pane below 620 — and it stays
an island: opaque, square, one `CUT_GREY` edge, undimmed, with its own close.

A message that arrived on the socket is marked `partial`: the publication is a reduced
shape (no assumed-role id, no author name, no form boxes, no per-recipient receipts), so
opening it re-reads the inbox once and the sheet stops claiming a header it does not have.

## Consequences

- **The console can now address a chain it cannot see.** A picker no longer offers a post
  the send would refuse, and the refusals that remain are the server's own sentences.
- **A commander's composer finally has an audience.** The chain read needs no roster
  permission, so a seat that reads no roster can still be told who it may reach.
- **A Game Master can send.** The staff rule is the server's, so ADMIN and the persona
  picker are offered to the seat that Minos makes staff by grant rather than by flag.
- **Reply exists.** Administrative mail can be answered, and the verb is never drawn on a
  telegram (the server refuses a reply on one).
- **The five form boxes travel.** A message sent from this console now carries the number,
  call sign, note, group and "per" the operator typed — or none, as before, when the boxes
  are left empty.
- **The wall is untouched.** A command center's comms pane is still the compact list; the
  projection ignores the new fields.
- **A live arrival costs one inbox read** when it is opened, which the console already had.
- **Still true from ADR-0022:** a busy exercise pages at 200, `id_type` is not offered, and
  a recipient's name can be unknowable to a seat that reads no roster — the sheet then
  prints the id rather than a blank.

## Verified

- `cargo test --lib` — the new arithmetic: the sheet's date and paragraphs, the preview, the
  chain's copies (union, dedupe, order, an adjacent target, an unknown id), the route's
  order, the locked copy and the un-addressable middle, and the staff predicate (grant,
  refused grant, unknowable grant as Game Master, unknowable grant as commander).
- **Against the deployed development API** (2026-11-08): `GET /messages/addressing` on an
  execution exercise answered `origin: {kind: "hull", name: "KRI Abdul Halim Perdanakusuma"}`
  with empty addressees and no breaks for this account; the same route with
  `id_hierarchy_node` was refused in the commander's own words; the inbox read carried a
  broadcast telegram with its marking, degree, two clocks and the five empty boxes.
- **Captured** with the harness against the same exercise (`TFG_GAME=43 TFG_COMMS=1`):
  the mailbox beside a sheet (a broadcast telegram: `TERBUKA` on the sheet's edge, FROM/TO/
  DATE/DEGREE rows, the body well, the signature, `REMOVE` — and the telegram's own mark in
  the row), and the dispatch form (`TFG_COMMS_COMPOSE=1`) with `FROM KRI Abdul Halim
  Perdanakusuma · HULL` — the origin the server resolved — and the honest sentence that the
  chain reaches nobody from it. Both captures are untainted.
- **A defect the capture found, which no test would have:** a dispatch form opened by a
  SEED (not by a verb) never asked the chain read, so its origin said `reading…` forever.
  The read is now settled per frame the way the chip's ink is, and the capture proves it.
- **Not captured:** the populated picker (call signs, required copies, blocked posts) — no
  dev exercise gives this account a reachable command post — and the folded one-pane layout,
  because the tiling compositor ignored the pinned window size. Both are owed a capture; the
  arithmetic behind them is unit-tested.
- `cargo test --lib` in this tree also fails `map_render::tests::quad_bow_follows_the_compass`
  and `sim::tests::order_move_applies_then_higher_overrides_loudly`. Neither file is touched
  by this ADR's change; both assert on float tolerance and on sim authority ordering.

**2026-11-25:** both failures are fixed. See ADR-0029's closing note.
