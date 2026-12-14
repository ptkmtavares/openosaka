# Interfaces and UX

## Expressive presentation, predictable interaction

Give each surface a personality appropriate to its purpose. A splash, shop, optional empty state or playful celebration
can be expressive; a setting, recovery path or frequent control should prioritize comprehension. A quiet interface can
belong to OpenOsaka without a visible brand motif. Do not use playfulness as an excuse for friction.

- Use the shipped interface as the reference for continuity. Distinguish original in-game UI from a new native or web
  surface, and match the requested fidelity. The brand's HUD sheets are concepts, not evidence of implemented behavior.
- When extending the established branded UI, use its semantic color and component roles, including the periwinkle
  companion star for appropriate section or selection cues. Do not insert the 大 logo as a decorative control.
  New surfaces may use a different visual treatment when it suits the task and does not break shared conventions.
- A catalog-like layout, familiar native controls, expressive illustrations or an unobtrusive overlay are possible
  approaches, not defaults. Select the pattern based on the task, available space, frequency and input method.
  Keep decorative type away from labels that must be scanned, compared or localized.
- Motion should clarify relationships, acknowledge an action or express an intentional moment. Frequent transitions
  should not make the user wait unnecessarily. Respect reduced-motion preferences where supported and provide
  equivalent feedback when movement is removed. Do not turn routine interactions into recurring performances.
- Keep copy specific and brief; apply `openosaka-writing` for labels, feedback and narrative UI. Humor belongs where
  it cannot obscure state, consent, data loss or recovery.

## Production and verification

1. Start with a task, not a panel. Inspect the shipped UI and trace entry, main action, feedback, and undo or exit. Include waiting, unavailable, empty and error states when the flow can reach them. Separate layout changes from behavior changes. Use a paper or clickable prototype while the question is where users look or what they expect an action to do.
2. Keep the hierarchy plain: primary action, current state and escape route should be distinguishable before decoration. Match usable components and input conventions already on the target surface. Use color, label and shape as appropriate; don't rely on color or audio alone for essential feedback. Keep a stable number column for clocks and currency when the surface uses one. Test real labels, including long strings and Japanese glyphs where used, against the real background or a legible backing plate.
3. For web targets, use WCAG 2.2 criteria for [text contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html), [non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) and [unobscured focus](https://www.w3.org/WAI/WCAG22/Understanding/focus-not-obscured-minimum.html), and use `frontend-verify` after implementation. For native game UI, use Xbox guidance on [navigation](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/112) and [additional cues](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/103) as design checks. Confirm proposed accessibility behavior in the running surface.
4. Run the task end to end on the target build at the supported size or scale most likely to break it. Check every input in scope; for keyboard interaction, watch focus order and restoration, and try cancel and recovery. Test light/dark or variable room backgrounds if supported. Test with audio muted when sound reinforces a state. A screenshot proves appearance; interaction evidence proves the flow. For a usability claim, [observe a person doing a realistic task without steering](https://www.gov.uk/service-manual/user-research/using-moderated-usability-testing). Report a self-check as a walkthrough.
