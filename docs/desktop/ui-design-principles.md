# SubSync Desktop UI Design Principles

Adapted from the [ui-skills](https://www.ui-skills.com/) corpus
(`baseline-ui`, `better-ui`, `fixing-accessibility`, and the ui-skills
playbook) and translated for our native **Slint** desktop app
(`apps/desktop`). The originals target web/CSS; this document keeps the
intent and gives the Slint equivalents. The skill sources are vendored at
`/skills/ui-skills/` next to this repository for reference.

A polish finding never outranks a broken interaction. Where upstream
behavior must be mirrored exactly (wording, option names, defaults), the
parity requirement wins over a style preference.

## 1. Layout & spacing

- Group content with spacing, not dividers; add space between nearby
  controls (recommended: 8px between related controls, 16-20px between
  groups — matches our current `VerticalBox` paddings).
- Nested surfaces sharing a visible inset must add radii:
  `outer_radius = inner_radius + padding + border_width`. A card with
  `border-radius: 8px` and 14px inner padding must not contain children
  with `border-radius: 8px` (use 0 or a smaller token).
- One accent color per view. Reserve the primary color for the single
  primary action (the SYNC button); everything else stays neutral.
- Full-width primary buttons stay inside page margins.
- Prevent layout shifts: reserve space for status text (a fixed-height
  status area instead of a line that appears/disappears).

## 2. Typography

- `tabular-nums` for numbers (progress percent, elapsed time): in Slint
  prefer a fixed digit width — right-align numbers or use a monospace
  font for counters so they do not jitter while updating.
- Sentence case for all UI labels ("Advanced settings", not
  "Advanced Settings").
- Truncate long file paths rather than wrapping them; show the full path
  as a tooltip. Fade or truncate overflowing text instead of clipping it
  mid-glyph.
- Keep body text lines short and readable; do not letter-space labels.

## 3. Color & surfaces

- Shadows show depth; borders show structure. Do not use a border just
  to fake depth (our cards use a 1px border for structure — keep it,
  and prefer `#00000022`/`#FFFFFF22` neutrals over tinted colors).
- Never use gradients or glow effects as affordances; the primary button
  gets weight from size and `primary: true`, not from glow.
- Muted text must still pass contrast: on dark backgrounds use ~70%
  white, not ~40%.
- Never use color alone for status: pair an error with an icon or the
  word "Error", success with a checkmark.

## 4. Interaction & feedback

- Pressed buttons get scale/press feedback (Slint's Fluent style already
  provides touch feedback; do not remove it).
- Show errors next to where the action happens: a failed sync reports
  inside the status area below the progress bar, not in a popup.
- Disabled actions must explain why: the SYNC button disabled state is
  paired with the status line telling the user to pick both files.
- Confirm destructive or irreversible actions before they run
  (overwriting an existing subtitle shows a confirmation).
- Loading states reserve real space (skeleton or the persistent
  progress area), matching the layout of the final content.
- No animation unless requested; when motion exists keep it under
  200ms and interruptible, ease-out for entrances. Respect the OS
  reduced-motion setting by keeping animation decorative-only.

## 5. Accessibility

- 44px minimum height for primary touch/click targets (SYNC, Cancel).
- Every interactive control has an accessible name; icon-only buttons
  are forbidden in this app unless they carry `accessible-label`.
- Keyboard: Tab order follows visual order, focus is visible, Escape
  closes dialogs/overlays, and Enter activates the primary action from
  the file pickers.
- Visible keyboard focus rings are never removed.
- Contrast: text and icons at least 4.5:1 (text) / 3:1 (UI boundaries).

## 6. States (checklist before shipping)

Walk every state in both themes before finishing:

| State | Requirement |
| --- | --- |
| Empty | One clear next action (pick files) — no dead end |
| Hover / pressed | Feedback only on hover-capable pointers |
| Running | Cancel visible, progress reported, inputs disabled |
| Error | Message next to the action, retry path obvious |
| Success | Output path shown, "needs review" warning surfaced |
| About / license | NOTICE + THIRD_PARTY_LICENSES references visible (ADR-005) |

## 7. Review format

When reviewing UI changes against this document, report each finding as:
the exact line/snippet, why it matters (one sentence), and a concrete
Slint-level fix. Quote rule ids from this file (e.g. `ui.one-accent`,
`ui.44px-targets`).
