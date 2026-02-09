# Animation Pipeline

Agent Alert uses two animation layers:

1. **Runtime CSS animation** in `/apps/desktop/src/style.css`
- Robot idle bob + blink
- Working pulse
- Approval urgency glow
- Completion celebration bounce
- Error warning glow

2. **Production animation assets** (optional upgrade)
- Generate state concept frames with `scripts/generate_robot_assets.sh`
- Refine into layered vectors
- Rig in Rive and export runtime states (`idle`, `working`, `approval`, `complete`, `error`)

This allows shipping immediately with in-house animation while leaving a clean path to premium rigged animations.
