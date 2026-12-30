import argparse
import json
import os
import struct
import time
import zipfile

# Minimal valid 1x1 JPEG (ExifTool-writable)
BASE_JPEG = bytes.fromhex(
    "ffd8ffe000104a46494600010100000100010000ffdb00430003020203020203030303"
    "04030304050805050404050a070706080c0a0c0c0b0a0b0b0d0e12100d0e110e0b0b10"
    "16101113141515150c0f171816141812141514ffc0000b080001000101011100ffc400"
    "14000100000000000000000000000000000009ffc40014100100000000000000000000"
    "000000000000ffda0008010100003f00d2cf20ffd9"
)

# Minimal valid 1x1 PNG (used for wrong-extension .jpg -> .png tests)
BASE_PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000a49444154789c63000100000500010d0a2db40000000049454e44ae426082"
)

GPS_POINTS = [
    (22.5726, 88.3639),   # Kolkata (IST)
    (35.6762, 139.6503),  # Tokyo (JST)
    (40.7128, -74.0060),  # New York (EST/EDT)
    (51.5074, -0.1278),   # London (GMT/BST)
    (0.0, 0.0),           # Null Island (should be ignored)
]


def unique_jpeg(tag: int) -> bytes:
    """Injects a valid JPEG COM segment right after SOI so every photo has a unique BLAKE3 hash."""
    payload = f"TS-STRESS-{tag:08d}".encode("ascii")
    com = b"\xff\xfe" + struct.pack(">H", len(payload) + 2) + payload
    return BASE_JPEG[:2] + com + BASE_JPEG[2:]


def make_json(title: str, ts: int, lat: float, lon: float, fav: bool = False, bom: bool = False) -> bytes:
    data = {
        "title": title,
        "description": f"Synthetic test photo {title}",
        "photoTakenTime": {"timestamp": str(ts)},
        "creationTime": {"timestamp": str(ts + 5)},
        "geoData": {"latitude": lat, "longitude": lon, "altitude": 0.0},
        "favorited": fav,
        "people": [{"name": "Alice"}] if fav else [],
    }
    raw = json.dumps(data, separators=(",", ":")).encode("utf-8")
    return (b"\xef\xbb\xbf" + raw) if bom else raw


def main():
    parser = argparse.ArgumentParser(description="Generate a 200k-file synthetic Google Takeout Multi-ZIP stress set.")
    parser.add_argument("--out", default="stress-takeout", help="Output directory for generated ZIPs")
    parser.add_argument("--media", type=int, default=100_000, help="Number of media files (total files ~ 2x)")
    parser.add_argument("--parts", type=int, default=10, help="Number of ZIP parts")
    args = parser.parse_args()

    os.makedirs(args.out, exist_ok=True)
    t0 = time.time()

    zips = [
        zipfile.ZipFile(
            os.path.join(args.out, f"takeout-stress-{p + 1:03d}.zip"),
            "w",
            compression=zipfile.ZIP_STORED,  # Fast generation, low CPU
        )
        for p in range(args.parts)
    ]

    total_written = 0
    base_ts = 1704067200  # 2024-01-01 00:00:00 UTC

    try:
        for i in range(args.media):
            part_media = i % args.parts
            # 10% of JSON sidecars intentionally placed in the NEXT ZIP part (cross-ZIP test)
            part_json = (i + 1) % args.parts if (i % 10 == 0) else part_media
            year = 2018 + (i % 8)
            ts = base_ts + (i * 60)
            lat, lon = GPS_POINTS[i % len(GPS_POINTS)]
            root = f"Takeout/Google Photos/Photos from {year}"

            if i % 500 == 0:
                # 0-byte corrupted file
                name = f"CORRUPT_{i:06d}.jpg"
                zips[part_media].writestr(f"{root}/{name}", b"")
                total_written += 1
                continue

            if i % 250 == 0:
                # Wrong extension (PNG bytes saved as .jpg)
                name = f"WRONGEXT_{i:06d}.jpg"
                zips[part_media].writestr(f"{root}/{name}", BASE_PNG)
                zips[part_json].writestr(
                    f"{root}/{name}.supplemental-metadata.json",
                    make_json(name, ts, lat, lon),
                )
                total_written += 2
                continue

            if i % 200 == 0:
                # Trash item
                name = f"TRASH_{i:06d}.jpg"
                zips[part_media].writestr(f"Takeout/Google Photos/Trash/{name}", unique_jpeg(i))
                zips[part_json].writestr(
                    f"Takeout/Google Photos/Trash/{name}.json",
                    make_json(name, ts, lat, lon),
                )
                total_written += 2
                continue

            if i % 100 == 0:
                # Suspicious 1970 timestamp
                name = f"SUSPICIOUS_{i:06d}.jpg"
                zips[part_media].writestr(f"{root}/{name}", unique_jpeg(i))
                zips[part_json].writestr(
                    f"{root}/{name}.supplemental-metadata.json",
                    make_json(name, 0, lat, lon),
                )
                total_written += 2
                continue

            if i % 50 == 0:
                # Missing sidecar (tests filename date parser)
                name = f"IMG_20250602_{(i % 23):02d}1530_{i:06d}.jpg"
                zips[part_media].writestr(f"{root}/{name}", unique_jpeg(i))
                total_written += 1
                continue

            if i % 40 == 0:
                # Long 46-char truncated sidecar (.suppl.json)
                name = f"LONG_TAKEOUT_FILENAME_STRESS_TEST_PHOTO_{i:06d}.jpg"
                zips[part_media].writestr(f"{root}/{name}", unique_jpeg(i))
                zips[part_json].writestr(
                    f"{root}/{name[:46]}.json",
                    make_json(name, ts, lat, lon, bom=True),
                )
                total_written += 2
                continue

            if i % 25 == 0:
                # Exact duplicate in an Album folder (tests BLAKE3 dedup + album hardlinks)
                jpg_bytes = unique_jpeg(i)
                name = f"ALBUM_IMG_{i:06d}.jpg"
                album = f"Takeout/Google Photos/Trip Album {i % 5}"
                zips[part_media].writestr(f"{root}/{name}", jpg_bytes)
                zips[part_json].writestr(
                    f"{root}/{name}.supplemental-metadata.json",
                    make_json(name, ts, lat, lon, fav=True),
                )
                zips[part_media].writestr(f"{album}/{name}", jpg_bytes)
                zips[part_json].writestr(
                    f"{album}/{name}.supplemental-metadata.json",
                    make_json(name, ts, lat, lon, fav=True),
                )
                total_written += 4
                continue

            # Standard matched photo
            name = f"IMG_{i:06d}.jpg"
            zips[part_media].writestr(f"{root}/{name}", unique_jpeg(i))
            zips[part_json].writestr(
                f"{root}/{name}.supplemental-metadata.json",
                make_json(name, ts, lat, lon, fav=(i % 30 == 0)),
            )
            total_written += 2

            if (i + 1) % 20_000 == 0:
                print(f"Generated {i + 1:,} / {args.media:,} media items ({total_written:,} files)...")
    finally:
        for z in zips:
            z.close()

    elapsed = time.time() - t0
    print(f"Done! Wrote {total_written:,} files across {args.parts} ZIPs in {elapsed:.1f}s -> {os.path.abspath(args.out)}")


if __name__ == "__main__":
    main()
