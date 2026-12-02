import json, os, subprocess, sys
import numpy as np
import onnxruntime as ort
import sentencepiece as spm
from huggingface_hub import snapshot_download
from onnxruntime.quantization import QuantType, quantize_dynamic

NAME = os.environ.get("MT_MODEL", "Helsinki-NLP/opus-mt-en-tl")
PREFIX = os.environ.get("MT_PREFIX", "")
OUT = "models"
os.makedirs(OUT, exist_ok=True)

def export(extra):
    r = subprocess.run(["optimum-cli", "export", "onnx", "--model", NAME, "--task", "text2text-generation", *extra, "onnx_tmp"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    print(r.stdout[-6000:])
    ok = os.path.exists("onnx_tmp/encoder_model.onnx") and os.path.exists("onnx_tmp/decoder_model.onnx")
    print(f"optimum exit={r.returncode} files_present={ok} extra={extra}")
    return r.returncode == 0 or ok


if not (export(["--atol", "0.05"]) or export(["--opset", "14", "--no-post-process", "--atol", "0.05"])):
    sys.exit("OPTIMUM EXPORT FAILED (see the log above for the underlying error)")
for src, dst in [("encoder_model.onnx", "mt_encoder_int8.onnx"), ("decoder_model.onnx", "mt_decoder_int8.onnx")]:
    quantize_dynamic(f"onnx_tmp/{src}", f"{OUT}/{dst}", weight_type=QuantType.QInt8)

d = snapshot_download(NAME, allow_patterns=["vocab.json", "source.spm", "target.spm", "config.json"])
vocab = json.load(open(f"{d}/vocab.json"))
cfg = json.load(open(f"{d}/config.json"))
sp = spm.SentencePieceProcessor()
sp.load(f"{d}/source.spm")
n = max(vocab.values()) + 1
pieces = [""] * n
scores = [-100.0] * n
for p, i in vocab.items():
    pieces[i] = p
special = {"</s>", "<pad>", "<unk>"}
for i, p in enumerate(pieces):
    if not p or p in special:
        continue
    sid = sp.piece_to_id(p)
    if sid != sp.unk_id():
        scores[i] = float(sp.get_score(sid))
meta = {
    "pieces": pieces,
    "scores": scores,
    "unk": vocab["<unk>"],
    "eos": vocab["</s>"],
    "pad": int(cfg["pad_token_id"]),
    "start": int(cfg["decoder_start_token_id"]),
    "prefix": PREFIX,
}
json.dump(meta, open(f"{OUT}/mt_vocab.json", "w"), ensure_ascii=False)
print("special ids:", {k: meta[k] for k in ("unk", "eos", "pad", "start")}, "prefix:", repr(PREFIX), "vocab:", n)

pm = {p: (i, scores[i]) for i, p in enumerate(pieces) if p and scores[i] > -99.0}
mx = max(len(p) for p in pm)


def encode(text):
    norm = "▁" + "▁".join(text.split())
    L = len(norm)
    best = [float("-inf")] * (L + 1)
    back = [(0, 0)] * (L + 1)
    best[0] = 0.0
    for i in range(L):
        if best[i] == float("-inf"):
            continue
        for j in range(i + 1, min(L, i + mx) + 1):
            t = pm.get(norm[i:j])
            if t and best[i] + t[1] > best[j]:
                best[j] = best[i] + t[1]
                back[j] = (i, t[0])
        if best[i] - 20.0 > best[i + 1]:
            best[i + 1] = best[i] - 20.0
            back[i + 1] = (i, meta["unk"])
    ids, k = [], L
    while k > 0:
        ids.append(back[k][1])
        k = back[k][0]
    ids.reverse()
    if PREFIX and PREFIX in pm:
        ids.insert(0, pm[PREFIX][0])
    return ids + [meta["eos"]]


def decode(ids):
    return "".join(pieces[i] for i in ids if i not in (meta["eos"], meta["pad"], meta["unk"])).replace("▁", " ").strip()


enc = ort.InferenceSession(f"{OUT}/mt_encoder_int8.onnx")
dec = ort.InferenceSession(f"{OUT}/mt_decoder_int8.onnx")
print("enc inputs:", [i.name for i in enc.get_inputs()], "dec inputs:", [i.name for i in dec.get_inputs()])
assert {i.name for i in enc.get_inputs()} == {"input_ids", "attention_mask"}
assert {i.name for i in dec.get_inputs()} == {"input_ids", "encoder_attention_mask", "encoder_hidden_states"}


def translate(text):
    ids = np.array([encode(text)], dtype=np.int64)
    m = np.ones_like(ids)
    h = enc.run(None, {"input_ids": ids, "attention_mask": m})[0]
    out = [meta["start"]]
    for _ in range(min(ids.shape[1] * 2 + 10, 128)):
        lg = dec.run(None, {"input_ids": np.array([out], dtype=np.int64), "encoder_hidden_states": h, "encoder_attention_mask": m})[0][0, -1]
        lg[meta["pad"]] = -1e9
        t = int(lg.argmax())
        if t == meta["eos"]:
            break
        out.append(t)
    return decode(out[1:])


try:
    from transformers import MarianTokenizer
    tok = MarianTokenizer.from_pretrained(NAME)
except Exception as e:
    tok = None
    print("HF tokenizer unavailable:", e)

bad = 0
for s in ["Hello, how are you?", "Where is the nearest hospital?", "I will see you tomorrow at school."]:
    if tok is not None:
        ref = tok((PREFIX + " " + s).strip())["input_ids"]
        mine = encode(s)
        if ref != mine:
            bad += 1
            print("TOKEN MISMATCH", s, ref, mine)
    print(s, "->", translate(s))

res = translate("Hello, how are you?")
assert res and res.lower() != "hello, how are you?", "translation looks broken"
print("token mismatches:", bad)
