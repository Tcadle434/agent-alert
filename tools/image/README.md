# Image Tooling

`nano_banana_image.py` is vendored from the Nano Banana Pro image skill so Agent Alert can generate reproducible robot/cosmetic concepts inside this repo.

## Usage

```bash
python3 tools/image/nano_banana_image.py \
  --model gemini-3-pro-image-preview \
  --prompt "Playful cartoon robot mascot" \
  --aspect-ratio 1:1 \
  --image-size 2K \
  --output assets/generated/robot-test.png
```

Use `scripts/generate_robot_assets.sh` for a state-by-state batch run.
