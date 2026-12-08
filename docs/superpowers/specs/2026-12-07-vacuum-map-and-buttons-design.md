# Vacuum map and buttons on the vacuum card

Card T-313 ("New crate for roborock"). The user chose option A on 2026-12-07: keep the bridge design
(the hub holds no Roborock code) and make the vacuum card show what a bridge already publishes.

## What exists

- Roborock2Mqtt publishes the S5 as a `vacuum` entity and one `button` per room
  (`payload_press: "segment_clean [N]"`) on the same device.
- The hub already keeps the latest bytes of every `image` and `camera` entity and serves them at
  `GET /api/v1/entities/{id}/picture` (`crates/nidoo/src/pictures.rs`).
- A picture message changes no entity state (`Shape::Picture` → `Update::Nothing`), so no
  WebSocket event announces a new picture.

## Design

1. **Fold.** An `image` or `camera` entity folds (`part_of`) into the vacuum of its device when
   the device holds exactly one vacuum. The map then leaves the room lists and belongs to the
   vacuum, like a cover's "Moving" sensor. Buttons do not fold: flows and the picker list only
   unfolded entities, and room buttons are used in flows.
2. **Sheet: buttons.** The vacuum's sheet shows one button per `button` entity of the same
   device (primary, enabled by default, not hidden), labelled with the button's own name
   ("Clean kitchen": `label`, or the override name when renamed). A tap sends `press`.
   Not called "rooms": a device can also have "Empty dustbin".
3. **Sheet: map.** When a picture entity is folded into the vacuum, the sheet shows its
   picture. While the vacuum is cleaning or returning the sheet reloads it every 5 s (the URL
   carries a counter); otherwise it loads once. An image that fails to load is hidden.
4. **The tile stays as it is.** The map and the buttons are one tap away, in the sheet, like
   the other actions and the fan speed.

No wire change and no history rows: polling while the sheet is open avoids a new WebSocket event
that the phone app would also have to understand, and a state revision that the history writer
would record on every map update.

## Out of scope

- Fetching the S5 map: Roborock2Mqtt's job (separate repository). The S5 uploads its map to the
  cloud (Xiaomi for Mi Home, Roborock for the Roborock app), so the bridge needs that account.
  The contract it must meet is in `docs/contributors/adding-a-device.md`.
- Live refresh of other picture cards.
