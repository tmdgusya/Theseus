#!/usr/bin/env python3
"""Imports the chat models of pi (https://github.com/badlogic/pi-mono, MIT) into the bundled catalog.

    scripts/import-pi-catalog.py            # download the pinned release, rewrite the catalog
    scripts/import-pi-catalog.py --check    # exit 1 if the committed catalog differs

To move to a newer release, change VERSION and INTEGRITY (npm view @earendil-works/pi-ai@<v>
dist.integrity) and run it again. The output is crates/theseus-ai/src/catalog/pi.json: providers,
each with its models, in the shape of the user's models.toml. Classifier and image models are left
out, because Theseus only talks to chat models.
"""

import base64
import hashlib
import io
import json
import sys
import tarfile
import urllib.request
from collections import Counter
from pathlib import Path

VERSION = "1.11.0"
INTEGRITY = "sha512-6quCF6jSNXafeD/zgE7rZR8dahTE31w+UQ4WRCzCxqi3Yuzv3dZrtDbmuwV/QfgCWxUJktvwAGWCRYfvbClyjQ=="
URL = f"https://registry.npmjs.org/@earendil-works/pi-ai/-/pi-ai-{VERSION}.tgz"
OUT = Path(__file__).resolve().parent.parent / "crates/theseus-ai/src/catalog/pi.json"
DATA = "package/dist/providers/data/"

# The levels every reasoning model takes unless its map says null, and those it must name.
DEFAULT_LEVELS = ["off", "minimal", "low", "medium", "high"]
NAMED_LEVELS = ["xhigh", "max"]

# pi's compat keys the adapters act on. The rest switch on features Theseus does not use (strict
# tools, grammars, mid-conversation tool changes, cache retention), so they are dropped by name:
# a key in neither list stops the import.
KEPT = {
    "maxTokensField": "max_tokens_field",
    "thinkingFormat": "thinking_format",
    "thinkingConfig": "thinking_format",
    "supportsReasoningEffort": "reasoning_effort",
    "thinkingTokenBudgetField": "thinking_budget_field",
    "chatTemplateArgs": "chat_template_args",
    "requiresReasoningContentOnAssistantMessages": "requires_reasoning_content",
    "requiresNonNullAssistantContent": "requires_assistant_content",
    "zaiToolStream": "zai_tool_stream",
    "allowEmptySignature": "allow_empty_signature",
    "requiresToolCallId": "requires_tool_call_id",
    "supportsReasoningReplay": "reasoning_replay",
    "supportsCacheControlOnTools": "cache_control_on_tools",
    "sendSessionAffinityHeaders": "session_headers",
    "sessionAffinityFormat": "session_format",
}
DROPPED = {
    "allowedFallbackModels", "cacheControlFormat", "forceAdaptiveThinking", "supportsAdditionalTools",
    "supportsEagerToolInputStreaming",
    "supportsExplicitPromptCacheMode", "supportsLongCacheRetention", "supportsMidConvoEffort",
    "supportsMidConvoSystemMessages", "supportsMidConvoToolAdditions",
    "supportsMidConvoToolChanges", "supportsOpenAIGrammarTools", "supportsStore",
    "supportsStrictMode", "supportsStrictTools", "supportsTemperature", "supportsToolSearch",
    "supportsUsageInStreaming",
}

# What pi's openai-completions adapter assumes of a host when the model does not say (detectCompat).
ZAI = {"max_tokens_field": "max_tokens", "reasoning_effort": False, "thinking_format": "zai"}
MOONSHOT = {"max_tokens_field": "max_tokens", "reasoning_effort": False}
HOSTS = {
    "ant-ling": {"max_tokens_field": "max_tokens", "reasoning_effort": False, "thinking_format": "deepseek"},
    "cloudflare-ai-gateway": {"max_tokens_field": "max_tokens", "reasoning_effort": False},
    "deepseek": {"max_tokens_field": "max_tokens", "thinking_format": "deepseek", "requires_reasoning_content": True},
    "moonshotai": MOONSHOT,
    "moonshotai-cn": MOONSHOT,
    "nvidia": {"max_tokens_field": "max_tokens", "reasoning_effort": False},
    "openrouter": {"thinking_format": "openrouter", "session_headers": True, "session_format": "openrouter"},
    "together": {"max_tokens_field": "max_tokens", "reasoning_effort": False, "thinking_format": "together"},
    "zai": ZAI,
    "zai-coding-cn": ZAI,
}
# OpenCode routes a conversation by a header of its own, on every api.
SESSIONS = {p: {"session_headers": True, "session_format": "opencode"} for p in ("opencode", "opencode-go")}


def download():
    with urllib.request.urlopen(URL, timeout=60) as response:
        data = response.read()
    digest = "sha512-" + base64.b64encode(hashlib.sha512(data).digest()).decode()
    if digest != INTEGRITY:
        sys.exit(f"{URL}: integrity {digest}, expected {INTEGRITY}")
    return tarfile.open(fileobj=io.BytesIO(data))


def compat(model):
    out = dict(SESSIONS.get(model["provider"], {}))
    if model["api"] == "openai-completions":
        out.update(HOSTS.get(model["provider"], {}))
    for key, value in model.get("compat", {}).items():
        if key in KEPT:
            out[KEPT[key]] = value
        elif key not in DROPPED:
            sys.exit(f"{model['provider']}/{model['id']}: unknown compat key {key}")
    if model.get("compat", {}).get("cacheControlFormat") == "anthropic":
        out["cache_control"] = True
    if model["api"] == "anthropic-messages":
        adaptive = model.get("compat", {}).get("forceAdaptiveThinking")
        out["thinking_format"] = "adaptive" if adaptive else "budget"
    return out


def thinking(model):
    """The levels the model takes, and the provider's own word for a level where it differs."""
    if not model["reasoning"]:
        return [], {}
    named = model.get("thinkingLevelMap", {})
    levels = [l for l in DEFAULT_LEVELS if named.get(l, l) is not None]
    levels += [l for l in NAMED_LEVELS if named.get(l) is not None]
    return levels, {l: named[l] for l in levels if named.get(l, l) != l}


def rates(cost):
    names = {"input": "input", "output": "output", "cacheRead": "cache_read", "cacheWrite": "cache_write"}
    return {ours: cost[theirs] for theirs, ours in names.items() if cost.get(theirs)}


def pricing(model):
    out = rates(model["cost"])
    tiers = [{"above": t["inputTokensAbove"], **rates(t)} for t in model["cost"].get("tiers", [])]
    if tiers:
        out["tiers"] = tiers
    return out


def convert(model, api, base_url):
    levels, words = thinking(model)
    out = {
        "name": model["name"],
        "context_window": model["contextWindow"],
        "max_output": model["maxTokens"],
        "input": model["input"],
        "api": model["api"] if model["api"] != api else None,
        "base_url": model["baseUrl"] if model["baseUrl"] != base_url else None,
        "headers": model.get("headers"),
        "thinking": levels,
        "thinking_words": words,
        "pricing": pricing(model),
        "compat": compat(model),
    }
    return {k: v for k, v in out.items() if v not in (None, [], {})}


def build():
    providers = {}
    with download() as tar:
        for name in sorted(n for n in tar.getnames() if n.startswith(DATA) and n.endswith(".json")):
            provider = name[len(DATA):-len(".json")]
            if provider.startswith("."):
                continue
            groups = json.load(tar.extractfile(name))
            models = [m for g in groups.values() for m in g.values() if m["type"] == "chat"]
            for m in models:
                m["baseUrl"] = m["baseUrl"].replace("{location}", "{GOOGLE_CLOUD_LOCATION}")
            if not models:
                continue
            # The most common endpoint is the provider's; a model that differs names its own.
            api, base_url = Counter((m["api"], m["baseUrl"]) for m in models).most_common(1)[0][0]
            providers[provider] = {
                "api": api,
                "base_url": base_url,
                "models": {m["id"]: convert(m, api, base_url) for m in sorted(models, key=lambda m: m["id"])},
            }
    return providers


def render(providers):
    """One model per line, so a new release reads as a diff of models."""
    dump = lambda v: json.dumps(v, ensure_ascii=False, separators=(",", ":"))
    lines = ["{", '"providers":{']
    for i, (name, p) in enumerate(providers.items()):
        lines.append(f'{dump(name)}:{{"api":{dump(p["api"])},"base_url":{dump(p["base_url"])},"models":{{')
        models = [f"{dump(k)}:{dump(v)}" for k, v in p["models"].items()]
        lines.append(",\n".join(models))
        lines.append("}}" + ("," if i + 1 < len(providers) else ""))
    return "\n".join(lines + ["}", "}"]) + "\n"


def main():
    providers = build()
    text = render(providers)
    json.loads(text)
    count = sum(len(p["models"]) for p in providers.values())
    if "--check" in sys.argv[1:]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUT} is not what pi-ai {VERSION} gives; run scripts/import-pi-catalog.py")
        print(f"ok: {count} chat models of {len(providers)} providers, pi-ai {VERSION}")
        return
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8")
    print(f"wrote {count} chat models of {len(providers)} providers from pi-ai {VERSION} to {OUT}")


if __name__ == "__main__":
    main()
