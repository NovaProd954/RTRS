import subprocess, sys

t = sys.argv[1]
p = subprocess.Popen(sys.argv[2:], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
buf = []
for l in p.stdout:
    sys.stdout.write(l)
    sys.stdout.flush()
    buf.append(l)
rc = p.wait()
if rc:
    tail = "".join(buf)[-3500:]
    esc = tail.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::error title={t} failed (exit {rc})::{esc}")
sys.exit(rc)
