#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${GEMINI_API_KEY:-}" && -z "${GOOGLE_API_KEY:-}" ]]; then
  echo "Set GEMINI_API_KEY or GOOGLE_API_KEY before running."
  exit 1
fi

mkdir -p assets/generated

run() {
  local name="$1"
  local prompt="$2"

  python3 tools/image/nano_banana_image.py \
    --model gemini-3-pro-image-preview \
    --prompt "$prompt" \
    --aspect-ratio 1:1 \
    --image-size 2K \
    --output "assets/generated/${name}.png" \
    --save-response "assets/generated/${name}.json"
}

run "robot-base-v001" "A playful cartoon helper robot mascot for a macOS developer productivity app named Agent Alert, rounded geometry, expressive eyes, clean vector-friendly shapes, coral and teal accent colors, warm off-white body, subtle face screen, friendly proportions, simple details suitable for animation rigging, isolated on plain background, high detail concept art"
run "robot-idle-v001" "Use the same robot design. Pose: relaxed idle stance, gentle smile, neutral eyes, soft ambient glow, ready but calm."
run "robot-working-v001" "Use the same robot design. Pose: focused working animation key pose, one arm typing on holographic keyboard, scanning expression, tiny spark particles around."
run "robot-approval-v001" "Use the same robot design. Pose: attentive waiting posture, raised eyebrow, subtle orange alert icon floating near robot, no panic, just waiting for developer approval."
run "robot-complete-v001" "Use the same robot design. Pose: celebratory bounce key pose, confetti sparks, happy eyes, completion badge icon."
run "robot-error-v001" "Use the same robot design. Pose: concerned but non-scary expression, small warning icon, recoverable issue vibe, still friendly."

echo "Generated robot concepts in assets/generated"
