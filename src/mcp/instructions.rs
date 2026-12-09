pub const SERVER_INSTRUCTIONS: &str = r#"TasteLab calibrates visual direction, animation feel, UI copy, and product framing with the human in a live browser before you write production framework code.

Workflow:
1. Choose the right mix of items in `create_round` (1-12 items; 4-6 recommended):
   - Use `kind: "question"` to build a shared language before or alongside sketches:
     - `response.kind: "text"` — ask for product references, URLs, anti-references, or what a flow should feel like.
     - `response.kind: "single_select"` or `"multi_select"` — ask opinions or trade-off choices with `response.options` (the UI always lets the user write a custom answer too).
     - `response.kind: "spectrum"` — calibrate a 1-5 axis with `response.spectrum` (`left_label` <-> `right_label`, e.g. "Dense & technical" <-> "Airy & editorial").
     - `response.kind: "sketch"` — give the user a drawing canvas (with optional image paste/upload to annotate screenshots) to sketch a rough wireframe, layout, or flow; the PNG is returned directly as an image in the tool result so you can read it visually.
   - Use `kind: "ui"` / `"animation"` for self-contained HTML/CSS/JS sketches using CSS custom properties (`var(--background)`, `var(--foreground)`, `var(--primary)`, `var(--primary-foreground)`, `var(--border)`, `var(--card)`, `var(--muted)`, `var(--muted-foreground)`, `var(--radius)`). Add `data-copy-slot="<slot_id>"` (and optional `data-copy-label="<Label>"`) on key headlines, body copy, and buttons so the user can edit copy inline.
   - Use `kind: "copy"` with 2-3 `copy_variants` for copy tone/voice exploration, `kind: "pair"` for direct A/B comparisons, or `kind: "url"` for localhost previews.
2. Avoid local minima:
   - On open-ended surfaces (onboarding, landing pages, new workflows), diverge first: combine 1-2 `question` items (references, trade-offs, spectrums, or a sketch canvas) with 3-4 *structurally different* paradigms — not 5 minor tweaks of the same layout or card.
   - If a round returns `direction: "rethink"`, or most items are `reject`/`maybe`, DO NOT iterate on the same layout. Step back: either run a `question`-heavy round asking for references, a rough sketch, and what felt off, or pitch genuinely orthogonal concepts.
3. `create_round` blocks until the user clicks Submit in the browser and returns `direction` (`on_track`, `refine`, `rethink`), verdicts, tags, notes, `answer`/`selected_options`/`spectrum_value`, any drawn PNG sketch images, and exact `before -> after` copy diffs. If a client timeout interrupts `create_round`, recover with `get_feedback(round_id)`.
4. Implement the winning direction in the repository's real UI framework."#;
