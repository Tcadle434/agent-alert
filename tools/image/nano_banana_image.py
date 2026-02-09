#!/usr/bin/env python3
"""Generate or edit images with Gemini Nano Banana models via REST."""

from __future__ import annotations

import argparse
import base64
import json
import mimetypes
import os
import sys
import urllib.error
import urllib.request
from pathlib import Path

DEFAULT_MODEL = "gemini-3-pro-image-preview"
DEFAULT_OUTPUT = "nano-banana-output.png"
VALID_ASPECT_RATIOS = {"1:1", "3:4", "4:3", "9:16", "16:9"}
VALID_IMAGE_SIZES = {"1K", "2K", "4K"}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate or edit images with Gemini Nano Banana models.",
    )
    parser.add_argument("--prompt", required=True, help="Text prompt for generation or editing.")
    parser.add_argument(
        "--model",
        default=DEFAULT_MODEL,
        help=(
            "Gemini model ID. Defaults to gemini-3-pro-image-preview "
            "(Nano Banana Pro)."
        ),
    )
    parser.add_argument(
        "--input-image",
        help="Optional input image path to edit. If omitted, run text-to-image.",
    )
    parser.add_argument(
        "--mime-type",
        help="Optional MIME type override for --input-image (example: image/png).",
    )
    parser.add_argument(
        "--aspect-ratio",
        choices=sorted(VALID_ASPECT_RATIOS),
        help="Optional output aspect ratio.",
    )
    parser.add_argument(
        "--image-size",
        choices=sorted(VALID_IMAGE_SIZES),
        help="Optional output size for Nano Banana Pro (1K, 2K, 4K).",
    )
    parser.add_argument(
        "--search-grounding",
        action="store_true",
        help="Add Google Search grounding tool support.",
    )
    parser.add_argument(
        "--output",
        default=DEFAULT_OUTPUT,
        help=(
            "Output image path. If multiple images are returned, numbered files "
            "are created."
        ),
    )
    parser.add_argument(
        "--save-response",
        help="Optional path to save the raw JSON response.",
    )
    parser.add_argument(
        "--print-text",
        action="store_true",
        help="Print text parts from the response.",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=120.0,
        help="HTTP timeout in seconds.",
    )
    return parser.parse_args()


def get_api_key() -> str:
    api_key = os.getenv("GEMINI_API_KEY") or os.getenv("GOOGLE_API_KEY")
    if api_key:
        return api_key
    raise ValueError("Set GEMINI_API_KEY or GOOGLE_API_KEY before running this script.")


def detect_mime_type(image_path: Path, mime_override: str | None) -> str:
    if mime_override:
        return mime_override
    mime_type, _ = mimetypes.guess_type(image_path.name)
    if mime_type and mime_type.startswith("image/"):
        return mime_type
    return "image/png"


def build_payload(args: argparse.Namespace) -> dict:
    parts: list[dict] = [{"text": args.prompt}]

    if args.input_image:
        image_path = Path(args.input_image).expanduser()
        if not image_path.exists() or not image_path.is_file():
            raise FileNotFoundError(f"Input image not found: {image_path}")

        image_b64 = base64.b64encode(image_path.read_bytes()).decode("ascii")
        parts.append(
            {
                "inline_data": {
                    "mime_type": detect_mime_type(image_path, args.mime_type),
                    "data": image_b64,
                }
            }
        )

    payload: dict = {"contents": [{"parts": parts}]}

    generation_config: dict = {}
    if args.aspect_ratio:
        generation_config["aspect_ratio"] = args.aspect_ratio
    if args.image_size:
        generation_config["image_size"] = args.image_size
    if generation_config:
        payload["generationConfig"] = generation_config

    if args.search_grounding:
        payload["tools"] = [{"google_search": {}}]

    return payload


def call_gemini_api(model: str, api_key: str, payload: dict, timeout: float) -> dict:
    url = f"https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
    request_body = json.dumps(payload).encode("utf-8")
    request = urllib.request.Request(
        url,
        data=request_body,
        headers={
            "Content-Type": "application/json",
            "x-goog-api-key": api_key,
        },
        method="POST",
    )

    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        body = exc.read().decode("utf-8", errors="replace")
        try:
            error_json = json.loads(body)
            message = error_json.get("error", {}).get("message", body)
        except json.JSONDecodeError:
            message = body
        raise RuntimeError(f"Gemini API request failed ({exc.code}): {message}") from exc
    except urllib.error.URLError as exc:
        raise RuntimeError(f"Gemini API connection failed: {exc.reason}") from exc


def extract_response_parts(response: dict) -> tuple[list[str], list[tuple[str, str]]]:
    text_parts: list[str] = []
    image_parts: list[tuple[str, str]] = []

    for candidate in response.get("candidates", []):
        content = candidate.get("content", {})
        for part in content.get("parts", []):
            text = part.get("text")
            if text:
                text_parts.append(text)

            inline_data = part.get("inline_data") or part.get("inlineData")
            if inline_data and inline_data.get("data"):
                mime_type = inline_data.get("mime_type") or inline_data.get("mimeType") or "image/png"
                image_parts.append((mime_type, inline_data["data"]))

    return text_parts, image_parts


def extension_for_mime(mime_type: str) -> str:
    explicit = {
        "image/png": ".png",
        "image/jpeg": ".jpg",
        "image/webp": ".webp",
        "image/gif": ".gif",
    }
    if mime_type in explicit:
        return explicit[mime_type]

    guessed = mimetypes.guess_extension(mime_type)
    if guessed:
        return guessed
    return ".bin"


def numbered_path(path: Path, index: int, total: int, mime_type: str) -> Path:
    if total == 1:
        if path.suffix:
            return path
        return path.with_suffix(extension_for_mime(mime_type))

    if path.suffix:
        base = path.with_suffix("")
        return base.parent / f"{base.name}-{index}{path.suffix}"

    return path.parent / f"{path.name}-{index}{extension_for_mime(mime_type)}"


def write_images(output_path: str, image_parts: list[tuple[str, str]]) -> list[Path]:
    output = Path(output_path).expanduser()
    output.parent.mkdir(parents=True, exist_ok=True)

    written_paths: list[Path] = []
    total = len(image_parts)
    for idx, (mime_type, data_b64) in enumerate(image_parts, start=1):
        image_bytes = base64.b64decode(data_b64)
        final_path = numbered_path(output, idx, total, mime_type)
        final_path.write_bytes(image_bytes)
        written_paths.append(final_path)

    return written_paths


def main() -> int:
    args = parse_args()

    try:
        api_key = get_api_key()
        payload = build_payload(args)
        response = call_gemini_api(args.model, api_key, payload, args.timeout)
    except Exception as exc:  # pragma: no cover - CLI entrypoint safety
        print(f"Error: {exc}", file=sys.stderr)
        return 1

    if args.save_response:
        response_path = Path(args.save_response).expanduser()
        response_path.parent.mkdir(parents=True, exist_ok=True)
        response_path.write_text(json.dumps(response, indent=2), encoding="utf-8")
        print(f"Saved response JSON to: {response_path}")

    text_parts, image_parts = extract_response_parts(response)

    if args.print_text and text_parts:
        print("\n--- Text output ---")
        for idx, text in enumerate(text_parts, start=1):
            print(f"[{idx}] {text}")

    if not image_parts:
        print("No image data returned in response.", file=sys.stderr)
        if not args.print_text and text_parts:
            print("Use --print-text to view text parts.", file=sys.stderr)
        return 2

    written_paths = write_images(args.output, image_parts)
    for path in written_paths:
        print(f"Wrote image: {path}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
