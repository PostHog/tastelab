pub const SERVER_INSTRUCTIONS: &str = r#"TasteLab calibrates visual direction, animation feel, and UI copy with the human in a live browser before you write production framework code.

Workflow:
1. Call `get_taste_profile` before designing or rewriting a non-trivial UI or copy surface. Project rules override personal rules on conflict.
2. When visual direction, layout density, motion feel, or UI copy is underspecified, call `create_round` with 4-6 self-contained HTML/CSS/JS sketches:
   - Use CSS custom properties (`var(--background)`, `var(--foreground)`, `var(--primary)`, `var(--primary-foreground)`, `var(--border)`, `var(--card)`, `var(--muted)`, `var(--muted-foreground)`, `var(--radius)`).
   - Add `data-copy-slot="<slot_id>"` (and optional `data-copy-label="<Label>"`) on key headlines, body copy, and buttons inside `ui` sketches so the user can edit copy inline.
   - Use `kind: "copy"` with 2-3 `copy_variants` for dedicated copy tone/voice exploration, `kind: "pair"` for direct A/B comparisons, `kind: "animation"` for motion feel, or `kind: "url"` for localhost previews.
3. `create_round` blocks until the user clicks Submit in the browser and returns verdicts (`accept`, `maybe`, `reject`), quick anti-pattern tags, notes, and exact `before -> after` copy diffs. If a client timeout interrupts `create_round`, recover with `get_feedback(round_id)`.
4. Implement the winning direction in the repository's real UI framework, then call `update_taste_profile` to persist durable rules (`scope: "user"` for personal craft preferences, `scope: "project"` for brand/product rules)."#;
