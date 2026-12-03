import re, subprocess, sys

t = sys.argv[1]
p = subprocess.Popen(sys.argv[2:], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
buf = []
for l in p.stdout:
    sys.stdout.write(l)
    sys.stdout.flush()
    buf.append(l)
rc = p.wait()
if rc:
    full = re.sub(r"\x1b\[[0-9;]*m", "", "".join(buf))
    pat = re.compile(r"warning: whisper|whisper-rs-sys|stdbool|unknown type|clang|fatal|panicked|could not|error: failed|error\[E0(?!609)", re.I)
    hits = [l for l in full.splitlines() if pat.search(l)]
    enc = lambda s: s.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::error title={t} first errors::{enc(chr(10).join(hits[:25])[:3500])}")
    print(f"::error title={t} failed (exit {rc})::{enc(full[-3000:])}")
sys.exit(rc)
