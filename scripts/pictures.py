#!/usr/bin/env python3
"""Makes the pictures of the README again: the real `theseus` in a real terminal (foot).

    cargo build --release && scripts/pictures.py target/release/theseus

It plays one session in a project made up for it, in the dark and in the light palette, and a short
one in Korean. The person's keys and what the model says are the script's; everything else on the
screens is what the program does with them. The model is a server in this script, so nothing
is sent anywhere, and neither your ship, your keys nor your settings are read. `theseus fonts install`
fetches the two fonts.

Needs Linux with sway, foot, grim, tmux, git, ffmpeg and ImageMagick (`magick`). With `--keep` the folder
it worked in stays; with `--text` it prints each screen as text as well.
"""
import http.server, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/images"
COLS, ROWS, FONT = 100, 30, 22  # pixels
APPLE = """Apple cake (Gran)

4 good apples, 2 eggs, a cup of sugar,
butter the size of an egg, flour until it feels right.
Hot oven. Done when the house smells of it.
"""
CAKE = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 34 640 168">
<rect y="34" width="640" height="168" fill="#f3e6d0"/><ellipse cx="320" cy="180" rx="250" ry="16" fill="#d9c3a0"/>
<path d="M110 100v52c0 24 420 24 420 0v-52z" fill="#c98a46"/><ellipse cx="320" cy="100" rx="210" ry="38" fill="#e7b56b"/>
<g fill="#f6dfa4" stroke="#b8453a" stroke-width="7"><path d="M170 100a34 17 0 0 1 68 0z"/><path d="M250 86a34 17 0 0 1 68 0z"/>
<path d="M330 86a34 17 0 0 1 68 0z"/><path d="M410 100a34 17 0 0 1 68 0z"/><path d="M250 122a34 17 0 0 1 68 0z"/><path d="M330 122a34 17 0 0 1 68 0z"/></g>
<g stroke="#a99" stroke-width="5" fill="none" stroke-linecap="round"><path d="M285 60q-8-8 0-16"/><path d="M320 58q-8-8 0-16"/><path d="M355 60q-8-8 0-16"/></g></svg>
"""
PAGES = {
    "apple-cake": "# Apple cake\n\n![Apple cake](apple-cake.svg)\n\n4 good apples, 2 eggs, a cup of sugar *(150 ml, her teacup)*\n",
    "plum-dumplings": "# Plum dumplings\n\nPotatoes from yesterday, a plum for each *(12)*\n",
    "sunday-soup": "# Sunday soup\n\nStart before church *(3 hours)*\n",
}
CUP = """---
type: Concept
title: Cup
description: A cup on her cards is her teacup, 150 ml.
status: draft
theseus:
  relations:
    - {rel: part_of, to: ../world.md}
---

When a card says "a cup", it means her teacup: 150 ml.
You decided this for the apple cake. It holds for every card.
"""


def js(value):
    return json.dumps(value, ensure_ascii=False)


WRITE = f"""await sh('mkdir -p book');
await fs.write('book/apple-cake.svg', {js(CAKE)});
for (const [page, text] of Object.entries({js(PAGES)})) await fs.write(`book/${{page}}.md`, text);"""

# What the model says, by who is asked: words, a script to run, or both, one turn after the other.
CREW = [
    {"run": "const cards = await fs.list('cards/*.txt');\nawait log.write({ kind: 'event', text: `Read ${cards.length} of her cards.`, cites: ['exec/1'] });\nreturn cards;"},
    {"run": "await sleep(9000);\nreturn await fs.read('cards/apple-cake.txt');"},
    {"run": "return await petition.ask(" + js({
        "question": "Her apple cake says “a cup of sugar”. Which cup did she mean?",
        "options": ["Her teacup, 150 ml", "A measuring cup, 240 ml"]}) + ");"},
    {"run": WRITE + "\nawait canon.propose({ op: 'create', id: 'ontology/cup.md', text: "
            + js(CUP) + " }, " + js("You chose her teacup for the cake. Other cards say “a cup” too.") + ");"},
    {"run": "report({ status: 'done', summary: " + js("Three recipes are in book/, with her words kept and our measures beside them.") + " });"},
]
VOICE = [
    {"text": "Here is the first page.\n\n![Apple cake](book/apple-cake.svg)\n\n| Her card | For you |\n|---|---|\n| a cup of sugar | 150 ml, her teacup |\n| butter the size of an egg | 50 g |\n| hot oven | 200 °C, about 40 minutes |"},
    {"run": "await bridge.offer([{ do: 'autonomy.ask' }, { do: 'autonomy.pilot' }, { do: 'autonomy.auto' }, { do: 'autonomy.yolo' }]);"},
    {"text": "As much as you like. Pick one; you can change it at any time."},
]
GOAL = "Turn my grandmother's recipe cards into a little cookbook"
ANSWERS = ["My cousins, who never learned to cook", "Her food stays in the family"]
KOREAN_GOAL = "할머니의 요리 카드를 작은 요리책으로 만들어 줘"
KOREAN_ANSWERS = ["요리를 배운 적 없는 사촌들", "할머니의 손맛이 집안에 남는다"]
KOREAN_CREW = [{"run": WRITE + "\nreport({ status: 'done', summary: '요리법 세 가지를 book/ 폴더에 정리했습니다. 할머니의 말은 그대로 두었습니다.' });"}]
KOREAN_VOICE = [{"text": "사과 케이크입니다. 할머니의 말 옆에 저희가 잰 양을 적었습니다.\n\n| 할머니의 카드 | 풀어 쓴 양 |\n|---|---|\n| 설탕 한 컵 | 찻잔으로 150 ml |\n| 달걀만 한 버터 | 50 g |\n| 뜨거운 오븐 | 200 °C, 약 40분 |"}]


class Model(http.server.BaseHTTPRequestHandler):
    """An OpenAI-style endpoint that says the next turn."""
    protocol_version = "HTTP/1.1"
    turns = {}

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        who = "voice" if "You are Theseus, talking" in json.dumps(body["messages"][0]) else "crew"
        left = self.turns[who]
        turn = left.pop(0) if left else {"text": "That is all I was given to say."}
        events = []
        if "text" in turn:
            events.append({"delta": {"content": turn["text"]}, "finish_reason": None})
        if "run" in turn:
            call = {"index": 0, "id": f"c{time.time_ns()}", "function": {"name": "run", "arguments": js({"code": turn["run"]})}}
            events.append({"delta": {"tool_calls": [call]}, "finish_reason": None})
        events.append({"delta": {}, "finish_reason": "tool_calls" if "run" in turn else "stop"})
        chunks = [{"id": "x", "choices": [{"index": 0, **e}]} for e in events]
        chunks[-1]["usage"] = {"prompt_tokens": 2400, "completion_tokens": 180}
        data = "".join(f"data: {js(c)}\n\n" for c in chunks) + "data: [DONE]\n\n"
        data = data.encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def clean(home, **more):
    """An environment with nothing of the caller's in it."""
    return {"PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": f"{home}/.config", "XDG_DATA_HOME": f"{home}/.local/share",
            "XDG_CACHE_HOME": f"{home}/.cache", "THESEUS_HOME": f"{home}/ship", "GIT_CONFIG_NOSYSTEM": "1", "LANG": "C.UTF-8", "TZ": "UTC",
            "COLORTERM": "truecolor", "DEMO_KEY": "none", **more}


class Stage:
    """A screen nobody sees (sway without a monitor), with one terminal on it at a time."""

    def __init__(self, room, binary, text):
        self.room, self.binary, self.text = room, binary, text
        self.run_dir = room / "run"
        self.run_dir.mkdir(mode=0o700)
        self.home = room / "home"
        (self.home / ".config/theseus").mkdir(parents=True)
        (self.home / ".config/fontconfig").mkdir()
        (self.home / ".gitconfig").write_text("[user]\nname = You\nemail = you@example.invalid\n[init]\ndefaultBranch = main\n")
        subprocess.run([binary, "fonts", "install"], env=clean(self.home), cwd=self.home, check=True, stdout=subprocess.DEVNULL)
        # these two fonts and no others, whatever this computer has
        fonts = room / "fonts.conf"
        fonts.write_text(f"<fontconfig><dir>{self.home}/.local/share/fonts</dir><cachedir>{room}/cache</cachedir></fontconfig>")
        conf = room / "sway.conf"
        conf.write_text("output HEADLESS-1 resolution 2400x1600 position 0 0\ndefault_border none\nfor_window [app_id=foot] floating enable\nseat seat0 hide_cursor 1\n")
        self.wayland = clean(self.home, XDG_RUNTIME_DIR=str(self.run_dir), FONTCONFIG_FILE=str(fonts), SWAYSOCK=str(self.run_dir / "sway"))
        self.sway = subprocess.Popen(["sway", "-c", conf], env=self.wayland | {"WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1"},
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(100):
            found = [p.name for p in self.run_dir.glob("wayland-*") if p.suffix != ".lock"]
            if found and (self.run_dir / "sway").exists():
                break
            time.sleep(0.1)
        self.wayland["WAYLAND_DISPLAY"] = found[0]
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        (self.home / ".config/theseus/models.toml").write_text(f"""
[providers.demo]
api = "openai-completions"
base_url = "http://127.0.0.1:{self.server.server_port}/v1"
api_key_env = "DEMO_KEY"
[providers.demo.models.scripted]
context_window = 200000
max_output = 10000
pricing = {{ input = 3.0, output = 15.0 }}
[aliases]
deep = "demo/scripted"
fast = "demo/scripted"
""")
        self.foot = None

    def tmux(self, *args, **more):
        return subprocess.run(["tmux", "-L", "p", "-f", "/dev/null", *args], env=self.env, check=True, capture_output=True, text=True, **more).stdout

    def open(self, project, *args):
        self.close()
        light = "ariadne" in args
        self.env = clean(self.home, TMUX_TMPDIR=str(self.run_dir), TERM="xterm-256color")
        self.tmux("new-session", "-d", "-x", str(COLS), "-y", str(ROWS), "-c", str(project), "sleep 600", ";",
                  "set", "-g", "status", "off", ";", "set", "-g", "allow-passthrough", "on", ";", "set", "-g", "default-terminal", "tmux-256color", ";",
                  "set", "-ga", "terminal-features", ",foot:RGB:sixel", ";", "set", "-sg", "escape-time", "0")
        ground = "f4efe6" if light else "05070c"
        self.ground = int(ground[:2], 16)
        self.foot = subprocess.Popen(["foot", "-c", "/dev/null", "-W", f"{COLS}x{ROWS}", "-f", f"Cascadia Mono:pixelsize={FONT},D2Coding:pixelsize={FONT}", "-o", "pad=14x14",
                                      "-o", f"colors-dark.background={ground}", "-o", "cursor.blink=no", "tmux", "-L", "p", "attach"],
                                     env=self.wayland | {"TMUX_TMPDIR": str(self.run_dir)}, stderr=subprocess.DEVNULL)
        time.sleep(1.5)
        self.tmux("respawn-pane", "-k", "-c", str(project), self.binary, "tui", *args)

    def close(self):
        if self.foot:
            subprocess.run(["tmux", "-L", "p", "kill-server"], env=self.env, capture_output=True)
            self.foot.wait()
            self.foot = None

    def key(self, *names):
        for name in names:
            self.tmux("send-keys", name)
            time.sleep(0.25)

    def type(self, words):
        self.tmux("send-keys", "-l", "--", words)
        time.sleep(0.3)

    def say(self, words):
        self.type(words)
        self.key("Enter")

    def screen(self):
        return self.tmux("capture-pane", "-p")

    def see(self, what, most=25):
        end = time.time() + most
        while not re.search(what, self.screen()):
            if time.time() > end:
                raise SystemExit(f"never on screen: {what}\n{self.screen()}")
            time.sleep(0.1)

    def chosen(self, label):
        """Whether the cursor is on `label`: then its ground is far from the ground of the terminal."""
        ground = None
        for piece in re.split(r"(\x1b\[[0-9;]*m)", self.tmux("capture-pane", "-e", "-p")):
            if not piece.startswith("\x1b["):
                if piece.strip() == label and ground is not None:
                    return abs(ground - self.ground) > 128
                continue
            codes = [int(c or 0) for c in piece[2:-1].split(";")]
            while codes:
                code = codes.pop(0)
                if code in (0, 49):
                    ground = None
                elif code in (38, 48):
                    n = 4 if codes[0] == 2 else 2
                    if code == 48:
                        ground = max(codes[1:n]) if n == 4 else None
                    codes = codes[n:]
        return False

    def pick(self, label, key="Right"):
        """Moves the cursor onto a choice by its words, so that a new choice beside it does no harm."""
        self.see(re.escape(label))
        for _ in range(20):
            if self.chosen(label):
                return
            self.key(key)
        raise SystemExit(f"cannot be picked: {label}\n{self.screen()}")

    def film(self, name, seconds=4.0):
        """What moves in the first seconds, once; it stops at the last picture, as the ship rests."""
        frames, start = [], time.time()
        while time.time() - start < seconds:
            at = self.room / f"{name}-{len(frames):03}.ppm"
            self.shoot(at)
            frames.append((at, time.time()))
            time.sleep(max(0, 0.1 - (time.time() - (frames[-2][1] if len(frames) > 1 else start))))
        reel = self.room / f"{name}.txt"
        ends = [t for _, t in frames[1:]] + [frames[-1][1] + 0.1]
        reel.write_text("".join(f"file '{at}'\nduration {end - t:.3f}\n" for (at, t), end in zip(frames, ends)))
        look = "mpdecimate=hi=1:lo=1:frac=0,split[a][b];[a]palettegen=max_colors=255:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", reel, "-vf", look, "-fps_mode", "vfr", "-loop", "-1", OUT / f"{name}.gif"], check=True)
        print(f"{name}.gif", len(frames), "frames", (OUT / f"{name}.gif").stat().st_size // 1024, "KB", flush=True)

    def shoot(self, path):
        tree = json.loads(subprocess.run(["swaymsg", "-t", "get_tree"], env=self.wayland, check=True, capture_output=True).stdout)
        nodes = [tree]
        for n in nodes:
            nodes += n["nodes"] + n["floating_nodes"]
        r = next(n["rect"] for n in nodes if n.get("app_id") == "foot")
        subprocess.run(["grim", "-t", pathlib.Path(path).suffix[1:], "-g", f"{r['x']},{r['y']} {r['width']}x{r['height']}", path], env=self.wayland, check=True)

    def picture(self, name, rest=1.6):
        """After `rest` seconds, in which what arrived settles."""
        time.sleep(rest)
        raw = self.room / f"{name}.png"
        self.shoot(raw)
        subprocess.run(["magick", raw, "-strip", "-dither", "None", "-colors", "96", f"PNG8:{OUT / name}.png"], check=True)
        print(f"{name}.png", (OUT / f"{name}.png").stat().st_size // 1024, "KB", flush=True)
        if self.text:
            print(self.screen(), flush=True)

    def end(self):
        self.close()
        self.sway.terminate()
        self.sway.wait()
        self.server.shutdown()


def project(stage, name, files):
    at = stage.room / name
    shutil.rmtree(at, ignore_errors=True)
    for path, text in files.items():
        (at / path).parent.mkdir(parents=True, exist_ok=True)
        (at / path).write_text(text)
    for args in (["init", "-q"], ["add", "."], ["commit", "-qm", "Her cards, typed up"]):
        subprocess.run(["git", *args], cwd=at, env=clean(stage.home), check=True)
    return at


CARDS = {"cards/apple-cake.txt": APPLE, "cards/plum-dumplings.txt": "Plum dumplings (Gran)\n", "cards/sunday-soup.txt": "Sunday soup (Gran)\n"}


# What stands on the screen of each language: the bridge speaks as the person writes.
ENGLISH = {"yes": "Yes, start with this", "who": "Who is it for", "why": "What gets better", "rule": "Keep it short and simple", "agree": "Looks right, start"}
KOREAN = {"yes": "네, 이걸로 시작하기", "who": "누구를 위한 건가요", "why": "무엇이 좋아지나요", "rule": "짧고 단순하게 하기", "agree": "맞아요, 시작하기"}


def begin(stage, goal, answers, words=ENGLISH, shot=lambda *_: None):
    """From the first goal to work under way."""
    stage.see("Talk to Theseus")
    stage.say(goal)
    stage.pick(words["yes"], "Down")
    stage.key("Enter")
    stage.see(words["who"])
    stage.say(answers[0])
    stage.see(words["why"])
    shot("goal")
    stage.say(answers[1])
    stage.pick(words["rule"], "Down")
    stage.key("Enter")
    stage.pick(words["agree"], "Down")
    shot("card")
    stage.key("Enter")


def session(stage, look, args):
    Model.turns = {"crew": list(CREW), "voice": list(VOICE)}
    stage.open(project(stage, "cookbook", CARDS), *args)
    stage.film(f"opening-{look}")

    def shot(name, rest=1.6):
        stage.picture(f"{name}-{look}", rest)

    begin(stage, GOAL, ANSWERS, shot=shot)
    stage.see("· working")
    stage.see("Waiting a moment")
    shot("work")
    stage.key("F2", "Enter")
    stage.see("Esc back")
    shot("opened")
    stage.key("Escape", "F1")
    stage.pick("Her teacup, 150 ml")
    shot("question")
    stage.key("Enter")
    stage.see("Three recipes are in")
    stage.say("Show me the first page")
    stage.see("about 40 minutes")
    shot("answer", 3)
    stage.pick("Read it")
    stage.key("Enter")
    stage.see("What changes")
    stage.pick("Approve")
    shot("change")
    stage.pick("Why", "Left")
    stage.key("Enter")
    stage.see("You asked for it yourself")
    shot("why")
    stage.key("Escape")
    stage.pick("Approve")
    stage.key("Enter")
    stage.see("✓ in the World")
    stage.key("Escape", "F1")
    stage.say("Can you ask me less?")
    stage.pick("Switch to yolo")
    shot("ask-less")


def korean(stage):
    Model.turns = {"crew": list(KOREAN_CREW), "voice": list(KOREAN_VOICE)}
    stage.open(project(stage, "cookbook", CARDS), "--no-splash")
    begin(stage, KOREAN_GOAL, KOREAN_ANSWERS, KOREAN)
    stage.see("그대로 두었습니다")
    stage.say("사과 케이크를 보여 줘")
    stage.see("40분")
    stage.picture("korean")


def main():
    names = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(names) != 1 or "--help" in sys.argv:
        raise SystemExit(__doc__)
    OUT.mkdir(exist_ok=True)
    room = pathlib.Path(tempfile.mkdtemp(prefix="theseus-pictures-"))
    stage = None
    try:
        stage = Stage(room, str(pathlib.Path(names[0]).resolve()), "--text" in sys.argv)
        session(stage, "dark", ["--palette", "aegean"])
        session(stage, "light", ["--palette", "ariadne"])
        korean(stage)
    finally:
        if stage:
            stage.end()
        if "--keep" in sys.argv:
            print(room)
        else:
            shutil.rmtree(room)


if __name__ == "__main__":
    main()
