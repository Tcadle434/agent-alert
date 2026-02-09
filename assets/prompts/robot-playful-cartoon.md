# Agent Alert Character Prompt Pack

Use these prompts with `tools/image/nano_banana_image.py` for high-quality concept and variant generation.

## Art Direction
- Style: playful-cartoon, clean outlines, bright warm colors, no photorealism.
- Character: small helper robot for developer command center.
- Tone: energetic but calm; trustworthy sidekick.
- Background: transparent or simple studio background.

## Base Character Prompt
"A playful cartoon helper robot mascot for a macOS developer productivity app named Agent Alert, rounded geometry, expressive eyes, clean vector-friendly shapes, coral and teal accent colors, warm off-white body, subtle face screen, friendly proportions, simple details suitable for animation rigging, isolated on plain background, high detail concept art"

## State Variant Prompts
### Idle
"Use the same robot design. Pose: relaxed idle stance, gentle smile, neutral eyes, soft ambient glow, ready but calm."

### Working
"Use the same robot design. Pose: focused working animation key pose, one arm typing on holographic keyboard, scanning expression, tiny spark particles around."

### Waiting Approval
"Use the same robot design. Pose: attentive waiting posture, raised eyebrow, subtle orange alert icon floating near robot, no panic, just waiting for developer approval."

### Turn Complete
"Use the same robot design. Pose: celebratory bounce key pose, confetti sparks, happy eyes, completion badge icon."

### Error
"Use the same robot design. Pose: concerned but non-scary expression, small warning icon, recoverable issue vibe, still friendly."

## Cosmetic Prompts
### Skin: Coral Runner
"Same robot silhouette, alternate coral racing stripe skin, sporty decals, playful style."

### Skin: Spark Captain
"Same robot silhouette, heroic cartoon captain skin, small badge and shoulder accents, premium style."

### Room Theme: Sunrise Arcade
"A cozy playful cartoon command center room for developers, sunrise gradients, playful consoles, warm wood desk, rounded furniture, decorative lights."

## Recommended Command Pattern
```bash
python3 tools/image/nano_banana_image.py \
  --model gemini-3-pro-image-preview \
  --prompt "<PROMPT>" \
  --aspect-ratio 1:1 \
  --image-size 2K \
  --output assets/generated/<name>.png \
  --save-response assets/generated/<name>.json
```
