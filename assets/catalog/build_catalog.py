"""Build Palm's provider catalog from models.dev (the same open catalog OpenCode uses).

    curl -sS https://models.dev/api.json -o api.json
    python3 build_catalog.py api.json [logos_dir]

Writes catalog.json (providers, endpoints, auth, chat models) and, when a
logos directory is given (one <provider-id>.svg per provider, from
https://models.dev/logos/<id>.svg), logos.json.

Palm speaks four wire protocols: OpenAI chat completions ("chat"), OpenAI
Responses ("responses"), Anthropic Messages ("anthropic") and Google Gemini
("google"). Every models.dev provider is mapped onto one of them; the few
that need a cloud sign-in Palm does not implement are kept in the list and
marked unsupported, with the reason.
"""
import json
import os
import re
import sys

src = sys.argv[1]
logos_dir = sys.argv[2] if len(sys.argv) > 2 else None
here = os.path.dirname(os.path.abspath(__file__))
data = json.load(open(src))

# AI SDK package -> Palm protocol.
PROTOCOL = {
    "@ai-sdk/openai-compatible": "chat",
    "@ai-sdk/openai": "responses",
    "@ai-sdk/azure": "responses",
    "@ai-sdk/anthropic": "anthropic",
    "@ai-sdk/google": "google",
    "@ai-sdk/xai": "chat",
    "@ai-sdk/groq": "chat",
    "@ai-sdk/mistral": "chat",
    "@ai-sdk/cerebras": "chat",
    "@ai-sdk/togetherai": "chat",
    "@ai-sdk/deepinfra": "chat",
    "@ai-sdk/perplexity": "chat",
    "@ai-sdk/cohere": "chat",
    "@ai-sdk/gateway": "chat",
    "@openrouter/ai-sdk-provider": "chat",
    "venice-ai-sdk-provider": "chat",
    "@aihubmix/ai-sdk-provider": "chat",
    "ai-gateway-provider": "chat",
}

# Providers whose SDK package carries the endpoint instead of models.dev.
BASE_URL = {
    "openai": "https://api.openai.com/v1",
    "anthropic": "https://api.anthropic.com/v1",
    "google": "https://generativelanguage.googleapis.com/v1beta",
    "xai": "https://api.x.ai/v1",
    "groq": "https://api.groq.com/openai/v1",
    "mistral": "https://api.mistral.ai/v1",
    "cerebras": "https://api.cerebras.ai/v1",
    "togetherai": "https://api.together.xyz/v1",
    "deepinfra": "https://api.deepinfra.com/v1/openai",
    "perplexity": "https://api.perplexity.ai",
    "cohere": "https://api.cohere.ai/compatibility/v1",
    "venice": "https://api.venice.ai/api/v1",
    "aihubmix": "https://aihubmix.com/v1",
    "vercel": "https://ai-gateway.vercel.sh/v1",
    "azure": "https://${AZURE_RESOURCE_NAME}.openai.azure.com/openai/v1",
    "azure-cognitive-services": "https://${AZURE_COGNITIVE_SERVICES_RESOURCE_NAME}.cognitiveservices.azure.com/openai/v1",
    "cloudflare-ai-gateway": "https://gateway.ai.cloudflare.com/v1/${CLOUDFLARE_ACCOUNT_ID}/${CLOUDFLARE_GATEWAY_ID}/compat",
}

# How the key is sent, when it is not the protocol's usual header:
# "<header>" sends the bare key, "<header> Bearer" prefixes it.
AUTH = {
    "azure": "api-key",
    "azure-cognitive-services": "api-key",
    "cloudflare-ai-gateway": "cf-aig-authorization Bearer",
}

# Sign-ins Palm does not implement. Listed, never offered as working.
UNSUPPORTED = {
    "amazon-bedrock": "Needs AWS request signing, which Palm does not do yet.",
    "google-vertex": "Needs Google Cloud application credentials, which Palm does not handle yet.",
    "google-vertex-anthropic": "Needs Google Cloud application credentials, which Palm does not handle yet.",
    "github-copilot": "Needs GitHub's Copilot sign-in, which is only open to approved apps.",
    "gitlab": "Needs GitLab Duo's own sign-in, which Palm does not implement yet.",
    "sap-ai-core": "Needs an SAP service-key sign-in, which Palm does not implement yet.",
    "watsonx": "Needs IBM Cloud token exchange, which Palm does not implement yet.",
    "qvac": "Uses a private protocol Palm does not speak.",
    "salad-cloud": "Uses a private protocol Palm does not speak.",
    "merge-gateway": "Uses a private protocol Palm does not speak.",
}

# Shown first, in this order.
POPULAR = [
    "openai", "anthropic", "google", "moonshotai", "alibaba", "minimax", "deepseek",
    "xai", "zai", "openrouter", "opencode", "opencode-go", "vercel",
]

SECRET = re.compile(r"(KEY|TOKEN|SECRET|PAT|APIKEY)$")


def labelise(env, pid):
    """AZURE_RESOURCE_NAME -> Resource name."""
    words = env.lower().split("_")
    prefix = re.sub(r"[^a-z0-9]", "", pid.split("-")[0])
    while words and (words[0] == prefix or words[0] in ("ai", "cognitive", "services", "azure", "cloudflare", "neon", "snowflake", "databricks", "infomaniak")):
        words.pop(0)
    text = " ".join(words) or env.lower()
    text = text.replace(" id", " ID").replace("url", "URL").replace("pat", "PAT")
    return text[:1].upper() + text[1:]


def protocol_of(npm, shape=None):
    if shape == "responses":
        return "responses"
    return PROTOCOL.get(npm)


def efforts(model):
    for option in model.get("reasoning_options") or []:
        if option.get("type") == "effort" and option.get("values"):
            return [v for v in option["values"] if v != "none"]
    return []


def reasoning_style(model, protocol):
    if not model.get("reasoning"):
        return ""
    kinds = {o.get("type") for o in model.get("reasoning_options") or []}
    if protocol == "anthropic":
        return "anthropic"
    if protocol == "google":
        return "google"
    if "effort" in kinds:
        return "effort"
    return "native"


providers = []
# Models released before this are the previous generations. They are dropped
# when the provider has enough newer ones; any model can still be added by id
# or found with "Fetch models".
CURRENT_SINCE = "2025-11-01"
KEEP_AT_LEAST = 3
DATED = re.compile(r"^(.*?)-(?:\d{8}|\d{4}-\d{2}-\d{2})$")
retired_models = 0


def current_only(models):
    """Drop dated snapshots that duplicate an undated id, and older generations."""
    global retired_models
    ids = {e["id"] for e in models}
    kept = []
    for e in models:
        base = DATED.match(e["id"])
        if base and base.group(1) in ids:
            retired_models += 1
            continue
        kept.append(e)
    # An undated alias no longer needs "(latest)" once its snapshot is gone.
    for e in kept:
        e["name"] = re.sub(r"\s*\((?:latest|Latest)\)$", "", e["name"])
    recent = [e for e in kept if e["_d"] and e["_d"] >= CURRENT_SINCE]
    if len(recent) >= KEEP_AT_LEAST:
        retired_models += len(kept) - len(recent)
        kept = recent
    return kept


skipped_models = 0
for pid, p in sorted(data.items()):
    npm = p.get("npm") or ""
    protocol = protocol_of(npm)
    base = p.get("api") or BASE_URL.get(pid) or ""
    unsupported = UNSUPPORTED.get(pid)
    if protocol is None or not base:
        unsupported = unsupported or "Uses a protocol Palm does not speak yet."
        protocol = protocol or "chat"
    envs = p.get("env") or []
    # Values the endpoint needs that are not the key itself.
    params = [e for e in envs if not SECRET.search(e) and ("${" + e + "}") in base]
    secrets = [e for e in envs if e not in params]
    fields = [{"env": e, "label": labelise(e, pid)} for e in params]

    models = []
    for mid, m in p.get("models", {}).items():
        if m.get("type") not in (None, "chat"):
            skipped_models += 1
            continue
        if m.get("status") == "deprecated" or "text" not in m.get("modalities", {}).get("output", []):
            skipped_models += 1
            continue
        over = m.get("provider") or {}
        m_protocol = protocol_of(over.get("npm"), over.get("shape")) if (over.get("npm") or over.get("shape")) else None
        m_url = over.get("api")
        if m_url and not m_url.startswith("http") and "${" not in m_url:
            skipped_models += 1
            continue
        if over.get("npm") and m_protocol is None:
            skipped_models += 1
            continue
        cost = m.get("cost") or {}
        free = cost.get("input") == 0 and cost.get("output") == 0
        # OpenCode's free models only answer OpenCode itself, not other
        # clients; Palm reaches them through the OpenCode CLI instead.
        if pid in ("opencode", "opencode-go") and (free or mid.endswith("-free")):
            skipped_models += 1
            continue
        entry = {"id": mid, "name": m.get("name") or mid}
        limit = m.get("limit") or {}
        if limit.get("context"):
            entry["ctx"] = limit["context"]
        if limit.get("output"):
            entry["out"] = limit["output"]
        if "input" in cost:
            entry["i"] = cost["input"]
        if "output" in cost:
            entry["o"] = cost["output"]
        style = reasoning_style(m, m_protocol or protocol)
        if style:
            entry["r"] = style
            e = efforts(m)
            if e:
                entry["e"] = e
        if m.get("tool_call"):
            entry["t"] = 1
        if "image" in m.get("modalities", {}).get("input", []):
            entry["v"] = 1
        if m_protocol and m_protocol != protocol:
            entry["p"] = m_protocol
        if m_url and m_url != base:
            entry["u"] = m_url
        entry["_d"] = m.get("release_date") or ""
        models.append(entry)
    models = current_only(models)
    # Newest first; tool-capable models ahead of the rest on a tie.
    models.sort(key=lambda e: (e["_d"], e.get("t", 0)), reverse=True)
    for e in models:
        del e["_d"]

    out = {"id": pid, "name": p.get("name") or pid, "p": protocol, "url": base, "env": secrets[:1] and secrets[0] or "", "models": models}
    if pid in AUTH:
        out["auth"] = AUTH[pid]
    if fields:
        out["fields"] = fields
    if p.get("doc"):
        out["doc"] = p["doc"]
    if unsupported:
        out["unsupported"] = unsupported
    if pid in POPULAR:
        out["popular"] = POPULAR.index(pid) + 1
    providers.append(out)

catalog = {"source": "https://models.dev/api.json", "providers": providers}
with open(os.path.join(here, "catalog.json"), "w") as f:
    json.dump(catalog, f, separators=(",", ":"), ensure_ascii=False)

total = sum(len(p["models"]) for p in providers)
print(f"{len(providers)} providers, {total} chat models ({skipped_models} non-chat or retired models left out, {retired_models} older or duplicate models dropped)")
print("unsupported:", [p["id"] for p in providers if p.get("unsupported")])

if logos_dir:
    logos = {}
    for p in providers:
        path = os.path.join(logos_dir, p["id"] + ".svg")
        if os.path.exists(path):
            svg = open(path).read().strip()
            if svg.startswith("<svg") or svg.startswith("<?xml"):
                logos[p["id"]] = svg
    with open(os.path.join(here, "logos.json"), "w") as f:
        json.dump(logos, f, separators=(",", ":"), ensure_ascii=False)
    print(f"{len(logos)} logos")
