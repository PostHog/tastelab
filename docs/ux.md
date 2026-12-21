# TasteLab UX

TasteLab is a browser tab next to a coding agent. The agent shows a sketch, the person reacts, and the agent tries again. The tab exists to turn a vague feeling about a design into feedback the agent can act on, quickly enough that the person stays in the loop.

## Personas

### Dev, the engineer without a designer

Builds a product alone or in a small team. Knows when something looks wrong but can't say why in design vocabulary. Runs Claude Code or Cursor in the terminal and switches to the TasteLab tab when it flashes.

- Wants to answer in one click and get back to the terminal.
- Picks between two options much faster than they can describe either.
- Reaches for "I don't like it, I can't say why" often. That needs to be a first-class answer, not a hidden button.
- Uses it for 5 to 15 steps, then says "build this".

### Dana, the product designer

Has strong, specific opinions. Uses TasteLab to direct the agent faster than writing a prompt.

- Wants to point at the exact element that's wrong and say what to change.
- Edits copy directly instead of describing the edit.
- Draws a rough layout when words are slower.
- Goes back to an earlier step when a direction dies, and wants to see the path taken so far.

### Priya, the founder or PM

Knows the audience and the brand, not the pixels. Joins a session to answer questions the agent asks: who is this for, which reference feels right, how dense should it be.

- Reads the question carefully, so it has to be the most visible text on screen.
- Answers in words and picks, rarely in pins.
- Wants a summary at the end to share with the team.

### The agent, the second user

Every answer becomes tool output. The agent needs a clear action (continue, pivot, branch, diagnose, finish) and specific feedback: which option won, which element, which words changed. Free text is a fallback, not the main channel.

## Principles

1. **One decision on screen.** Each step asks one thing. The question is the headline, the sketch fills the page, and everything else steps back.
2. **The answer is the action.** Picking an option is the click that moves on. No separate "submit" after the choice. When a step has several items, the screen says how many are left, and sending is only possible once they are all answered.
3. **Detail is optional and one layer down.** A note, a pin or a copy edit refine an answer. They never block it.
4. **Escape hatches are named by outcome.** "None of these", "I can't say why", "Try something different", "Go back", "Build this". Each says what the agent will do next.
5. **Always know where you are.** The step number, how you got here, and what the agent is doing right now. The history shows the real path, including branches.
6. **Honest status.** Waiting shows elapsed time, not invented progress or estimates. Failures say what to do.
7. **Keyboard first, pointer friendly.** Number keys pick, Enter sends, Esc backs out. Every target is big enough to hit without aiming.
8. **The page is quiet.** One accent, system type, no decorative labels, badges, or chrome that repeats what a button already says.

## How the rewrite applies them

- Layout: a slim top bar (session, step, history), the question as the page heading, the sketch, and one answer bar at the bottom.
- Answer bar per item kind:
  - **Pair:** two large buttons named by the options, plus "Neither". Keys 1, 2, 0.
  - **Sketch, page, animation:** "Keep going" and "Not right". Pins and the note refine it.
  - **Copy:** choose a version, edit any line in place.
  - **Question:** the input sits in the page, "Continue" sends.
- Below the main answers: "I can't say why", "Try something different", "Build this". History holds "Go back to this step".
- Multi-item steps: a small "1 of 3" progress row. Answering moves to the next unanswered item automatically. The send button appears once all are answered.
- Dropped: the warmer/colder trend row (a second decision on every step), width and theme toggles (the page follows the system theme; the sketch has its own width control), and the tag bar.
