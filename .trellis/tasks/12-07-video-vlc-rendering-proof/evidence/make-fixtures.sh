#!/usr/bin/env bash
# Generates the rendering-proof / player-integration fixture set with ffmpeg.
# Output goes OUTSIDE the repository (default: %LOCALAPPDATA%\Temp\arke-vlc-lab\media).
# Numbered M01 clips measure content cadence; av_sync_5994.mp4 pairs flashes with beeps.
set -euo pipefail
FF=${FF:-ffmpeg}
FP=${FP:-ffprobe}
OUT=${OUT:-"$LOCALAPPDATA/Temp/arke-vlc-lab/media"}
mkdir -p "$OUT"

# 4K SDR test source: moving pattern + big frame counter and timecode.
SRC4K="testsrc2=size=3840x2160:rate=60000/1001,format=yuv420p"
SRCFHD="testsrc2=size=1920x1080:rate=60,format=yuv420p"
FONT="fontfile=C\\\\:/Windows/Fonts/arial.ttf"

label() { # $1 = extra drawtext chain
  echo "drawtext=${FONT}:text='frame %{frame_num} t=%{pts\\:hms}':fontsize=90:fontcolor=white:box=1:boxcolor=black@0.6:x=40:y=40"
}

gen() { # name, ffmpeg args...
  local name=$1; shift
  if [ -f "$OUT/$name" ]; then echo "skip $name"; return; fi
  echo "== $name"
  "$@"
  test -s "$OUT/$name"
}

# ---- M01: MP4 H.264 / MKV HEVC, 4K 59.94, 135 s (>= 120 s measured window + warm-up) ----
gen uhd_h264_5994.mp4 "$FF" -y -v error \
  -f lavfi -i "$SRC4K" -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=140" \
  -vf "$(label)" -t 135 -c:v h264_nvenc -preset p5 -rc cbr -b:v 60M -maxrate 80M -bufsize 120M \
  -pix_fmt yuv420p -r 60000/1001 -c:a aac -b:a 128k -ac 2 -movflags +faststart "$OUT/uhd_h264_5994.mp4"

gen uhd_hevc8_5994.mkv "$FF" -y -v error \
  -f lavfi -i "$SRC4K" -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=140" \
  -vf "$(label)" -t 135 -c:v hevc_nvenc -preset p5 -rc cbr -b:v 40M -maxrate 60M -bufsize 90M \
  -pix_fmt yuv420p -r 60000/1001 -c:a aac -b:a 128k -ac 2 "$OUT/uhd_hevc8_5994.mkv"

gen uhd_hevc10_5994.mkv "$FF" -y -v error \
  -f lavfi -i "$SRC4K" -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=140" \
  -vf "$(label),format=yuv420p10le" -t 135 -c:v hevc_nvenc -preset p5 -profile:v main10 \
  -rc cbr -b:v 45M -maxrate 70M -bufsize 100M -pix_fmt yuv420p10le -r 60000/1001 \
  -c:a aac -b:a 128k -ac 2 "$OUT/uhd_hevc10_5994.mkv"

gen fhd_h264_60.mp4 "$FF" -y -v error \
  -f lavfi -i "$SRCFHD" -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=140" \
  -vf "$(label)" -t 135 -c:v libx264 -preset veryfast -crf 20 \
  -pix_fmt yuv420p -c:a aac -b:a 128k -ac 2 -movflags +faststart "$OUT/fhd_h264_60.mp4"

gen fhd_h264_24.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1920x1080:rate=24,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=30" \
  -vf "$(label)" \
  -t 30 -c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/fhd_h264_24.mp4"

# ---- M02: codec/container spread at 1080p ----
gen vp9_opus.webm "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1920x1080:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -c:v libvpx-vp9 -b:v 4M -cpu-used 8 -row-mt 1 -c:a libopus -b:a 96k "$OUT/vp9_opus.webm"

gen av1_aac.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1920x1080:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -c:v libsvtav1 -preset 12 -b:v 4M -c:a aac -b:a 128k "$OUT/av1_aac.mp4"

gen av1_aac.mkv "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1920x1080:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -c:v libsvtav1 -preset 12 -b:v 4M -c:a aac -b:a 128k "$OUT/av1_aac.mkv"

gen legacy_mpeg4.avi "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=15" \
  -t 15 -c:v mpeg4 -b:v 3M -c:a libmp3lame -b:a 128k "$OUT/legacy_mpeg4.avi"

gen legacy_h264.mov "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=15" \
  -t 15 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/legacy_h264.mov"

gen legacy_wmv2.wmv "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=15" \
  -t 15 -c:v wmv2 -b:v 3M -c:a wmav2 -b:a 128k "$OUT/legacy_wmv2.wmv"

gen legacy_flv1.flv "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=15" \
  -t 15 -c:v flv -b:v 2M -c:a libmp3lame -b:a 128k "$OUT/legacy_flv1.flv"

gen legacy_h264.m4v "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=15" \
  -t 15 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/legacy_h264.m4v"

gen legacy_mpeg2.mpg "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=25,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=15" \
  -t 15 -c:v mpeg2video -b:v 8M -c:a mp2 -b:a 192k "$OUT/legacy_mpeg2.mpg"

# ---- M03: multi-track / subtitles ----
cat > "$OUT/track-en.srt" <<'EOF'
1
00:00:01,000 --> 00:00:04,000
English embedded subtitle line one

2
00:00:05,000 --> 00:00:09,000
English embedded subtitle line two
EOF
cat > "$OUT/track-zh.ass" <<'EOF'
[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,72,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3,1,2,40,40,60,1
Style: Top,Arial,64,&H0000FFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3,1,8,40,40,40,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.50,0:00:05.00,Default,,0,0,0,,{\pos(960,900)}中文字幕 ASS 样式测试
Dialogue: 0,0:00:05.50,0:00:09.00,Top,,0,0,0,,{\an8}Top-positioned styled line
Dialogue: 0,0:00:09.50,0:00:13.00,Default,,0,0,0,,{\i1}Italic{\i0} and {\b1}bold{\b0} inline tags
EOF

gen multi.mkv "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1920x1080:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=120" \
  -f lavfi -i "sine=frequency=1320:sample_rate=48000:duration=120" \
  -f lavfi -i "sine=frequency=220:sample_rate=48000:duration=120" \
  -i "$OUT/track-en.srt" -i "$OUT/track-zh.ass" \
  -map 0:v -map 1:a -map 2:a -map 3:a -map 4:s -map 5:s \
  -t 120 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p \
  -c:a:0 aac -b:a:0 128k -ac:a:0 1 \
  -c:a:1 ac3 -b:a:1 192k -ac:a:1 1 \
  -c:a:2 libopus -b:a:2 96k -ac:a:2 1 \
  -metadata:s:a:0 language=eng -metadata:s:a:0 title="English stereo" \
  -metadata:s:a:1 language=eng -metadata:s:a:1 title="AC-3 commentary" \
  -metadata:s:a:2 language=zho -metadata:s:a:2 title="国语 单声道" \
  -metadata:s:s:0 language=eng -metadata:s:s:0 title="Embedded SRT" \
  -metadata:s:s:1 language=zho -metadata:s:s:1 title="内嵌 ASS 字幕" \
  "$OUT/multi.mkv"

cat > "$OUT/fhd_h264_60.srt" <<'EOF'
1
00:00:02,000 --> 00:00:06,000
同名自动加载：中文 SRT 字幕
EOF
cat > "$OUT/fhd_h264_60.ass" <<'EOF'
[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,64,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3,1,2,40,40,60,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:02.00,0:00:06.00,Default,,0,0,0,,同名自动加载 ASS 字幕
EOF

# Encoding variants of one SRT (UTF-8, BOM'd UTF-16LE, legacy GBK)
printf '1\n00:00:01,000 --> 00:00:04,000\nGBK 编码字幕测试\n' | iconv -f UTF-8 -t GBK > "$OUT/cjk_gbk.srt"
printf '1\n00:00:01,000 --> 00:00:04,000\nUTF-16LE BOM 字幕测试\n' | iconv -f UTF-8 -t UTF-16LE > "$OUT/cjk_utf16le_body.tmp"
printf '\xff\xfe' > "$OUT/cjk_utf16le.srt"
cat "$OUT/cjk_utf16le_body.tmp" >> "$OUT/cjk_utf16le.srt"
rm -f "$OUT/cjk_utf16le_body.tmp"
printf '1\n00:00:01,000 --> not a timestamp\nbroken\n' > "$OUT/corrupt.srt"
printf '\x00\x01\x02not a subtitle at all' > "$OUT/binary.srt"

# ---- M04: shapes / rates ----
gen portrait_1080x1920.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1080x1920:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/portrait_1080x1920.mp4"

gen odd_641x481.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc=size=641x481:rate=30,format=yuv444p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=10" \
  -t 10 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv444p -c:a aac -b:a 128k "$OUT/odd_641x481.mp4"

gen noaudio.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -t 10 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -an "$OUT/noaudio.mp4"

gen audioonly.mp4 "$FF" -y -v error \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=10" \
  -c:a aac -b:a 128k "$OUT/audioonly.mp4"

gen short_2s.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=2" \
  -t 2 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/short_2s.mp4"

gen lowfps_5.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=5,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/lowfps_5.mp4"

# Variable frame rate: drop every third frame from a 30 fps source (timestamps kept)
gen vfr.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30,format=yuv420p" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=20" \
  -t 20 -vf "select='not(eq(mod(n,3),2))'" \
  -fps_mode vfr -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k "$OUT/vfr.mp4"

gen portrait_2160x3840.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=2160x3840:rate=30,format=yuv420p" \
  -t 10 -vf "$(label)" -c:v h264_nvenc -preset p5 -b:v 35M -an "$OUT/portrait_2160x3840.mp4"

gen sar_720x576.mp4 "$FF" -y -v error \
  -f lavfi -i "testsrc2=size=720x576:rate=25,format=yuv420p" \
  -t 10 -vf "setsar=64/45" -c:v libx264 -preset veryfast -crf 18 -an "$OUT/sar_720x576.mp4"

gen rotated_90.mp4 "$FF" -y -v error -display_rotation:v:0 90 -i "$OUT/noaudio.mp4" \
  -map 0:v:0 -c copy "$OUT/rotated_90.mp4"

gen av_sync_5994.mp4 "$FF" -y -v error \
  -f lavfi -i "$SRC4K" \
  -f lavfi -i "aevalsrc=if(lt(mod(t\,1)\,0.05)\,0.5*sin(2*PI*1000*t)\,0):s=48000" \
  -t 135 -vf "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='lt(mod(t,1),0.05)',$(label)" \
  -c:v h264_nvenc -preset p5 -b:v 60M -pix_fmt yuv420p -c:a aac -b:a 192k "$OUT/av_sync_5994.mp4"

# ---- M05: unusable / awkward ----
python - "$OUT" <<'PY'
import pathlib, sys
root = pathlib.Path(sys.argv[1])
source = root / 'fhd_h264_24.mp4'
size = source.stat().st_size
assert size > 400_000, f'truncation source is invalid: {size} bytes'
with source.open('rb') as reader:
    (root / 'truncated.mp4').write_bytes(reader.read(200_000))
PY
: > "$OUT/empty.mp4"
head -c 500000 /dev/urandom > "$OUT/garbage.mp4"
cp "$OUT/fhd_h264_24.mp4" "$OUT/中文 视频 #1 100%.mp4"
LONGDIR="$OUT/$(printf 'd%.0s' {1..60})/$(printf 'e%.0s' {1..60})"
mkdir -p "$LONGDIR"
cp "$OUT/fhd_h264_24.mp4" "$LONGDIR/long_$(printf 'f%.0s' {1..80}).mp4"

python - "$OUT" "$FP" <<'PY'
import hashlib, json, pathlib, subprocess, sys
root, probe = pathlib.Path(sys.argv[1]), sys.argv[2]
def inspect(name, *args):
    result = subprocess.run([probe, '-v', 'error', *args, '-of', 'json', str(root / name)],
                            capture_output=True, text=True, encoding='utf-8', check=True)
    return json.loads(result.stdout)
observed = {}
for name, size in {
    'uhd_h264_5994.mp4': (3840, 2160),
    'uhd_hevc8_5994.mkv': (3840, 2160),
    'uhd_hevc10_5994.mkv': (3840, 2160),
    'fhd_h264_24.mp4': (1920, 1080),
    'odd_641x481.mp4': (641, 481),
    'portrait_2160x3840.mp4': (2160, 3840),
    'sar_720x576.mp4': (720, 576),
    'rotated_90.mp4': (1280, 720),
    'av_sync_5994.mp4': (3840, 2160),
}.items():
    stream = inspect(name, '-select_streams', 'v:0', '-show_streams')['streams'][0]
    assert (stream['width'], stream['height']) == size, (name, stream)
    observed[name] = stream
assert observed['sar_720x576.mp4']['sample_aspect_ratio'] == '64:45'
assert any(abs(item.get('rotation', 0)) == 90
           for item in observed['rotated_90.mp4'].get('side_data_list', []))
for name in ('uhd_h264_5994.mp4', 'uhd_hevc8_5994.mkv', 'uhd_hevc10_5994.mkv', 'av_sync_5994.mp4'):
    numerator, denominator = map(int, observed[name]['r_frame_rate'].split('/'))
    assert abs(numerator / denominator - 60000 / 1001) < 0.001, name
frames = inspect('vfr.mp4', '-select_streams', 'v:0', '-show_frames',
                 '-show_entries', 'frame=best_effort_timestamp_time')['frames']
times = [float(frame['best_effort_timestamp_time']) for frame in frames]
intervals = sorted({round((b - a) * 1000, 2) for a, b in zip(times, times[1:])})
assert len(times) > 100 and len(intervals) >= 2, f'not VFR: {intervals}'
assert max(intervals) - min(intervals) > 20, f'nearly constant cadence: {intervals}'
assert 0 < (root / 'truncated.mp4').stat().st_size < (root / 'fhd_h264_24.mp4').stat().st_size
files = []
for path in sorted(root.rglob('*')):
    if not path.is_file() or path.name == 'fixture-manifest.json' or path.suffix == '.log':
        continue
    with path.open('rb') as reader:
        digest = hashlib.file_digest(reader, 'sha256').hexdigest()
    files.append({'path': path.relative_to(root).as_posix(), 'size': path.stat().st_size,
                  'sha256': digest})
version = subprocess.run([probe, '-version'], capture_output=True, text=True, check=True).stdout.splitlines()[0]
manifest = {'ffprobe': version, 'streams': observed, 'vfr_intervals_ms': intervals, 'files': files}
(root / 'fixture-manifest.json').write_text(json.dumps(manifest, indent=2), encoding='utf-8')
print(f'Validated {len(files)} fixture files; VFR intervals {intervals} ms')
PY
