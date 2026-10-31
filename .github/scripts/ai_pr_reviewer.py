#!/usr/bin/env python3
"""
SpoofHound — Authentic CodeRabbit AI Pull Request Reviewer (Powered by Google Gemini)

Replicates CodeRabbit's exact two-part GitHub PR workflow:
1. Walkthrough Comment (updated in-place on the PR conversation):
   - Walkthrough summary
   - Changes table (grouped by Cohort / File(s))
   - Mermaid Sequence Diagram (`sequenceDiagram`)
   - Commit-by-Commit Audit Table & Roadmap (`todo.md`) Completeness Check
   - Estimated code review effort (`🎯 X (Level) | ⏱️ ~Y minutes`)
   - Pre-merge checks & Finishing touches
   - Collapsible Rabbit Poem (`🐇 Poem`) & Tips
2. Pull Request Review + Inline Code Comments (`Files changed` tab):
   - `**Actionable comments posted: X**`
   - Severity badges (`⚠️ Potential issue | 🟠 Major`, `🛠️ Refactor suggestion | 🟡 Minor`, etc.)
   - `📝 Committable suggestion` (`suggestion` block) & proposed code diff
   - `🤖 Prompt for AI Agents` — STRICTLY IN ENGLISH (`In @path/to/file around lines X - Y, ...`)
   - Global `🤖 Prompt for all review comments with AI agents` (in English)
   - Collapsible `🧹 Nitpick comments` & `📜 Review details`
"""

import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Dict, List, Optional, Set, Tuple

GITHUB_API_BASE = os.environ.get("GITHUB_API_URL", "https://api.github.com")
GEMINI_API_BASE = "https://generativelanguage.googleapis.com/v1beta"
WALKTHROUGH_SIGNATURE = "<!-- This is an auto-generated comment: summarize by coderabbit.ai -->"


def github_request(
    method: str,
    url: str,
    token: str,
    payload: Optional[Dict[str, Any]] = None,
    accept: str = "application/vnd.github+json",
) -> Any:
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": accept,
        "User-Agent": "SpoofHound-CodeRabbit-Engine/4.0",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"

    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=30) as resp:
        raw = resp.read().decode("utf-8", errors="replace")
        if accept == "application/vnd.github+json" and raw.strip():
            return json.loads(raw)
        return raw


def discover_gemini_models(api_key: str) -> List[str]:
    """
    Queries Google AI Studio API for models enabled on this key that support generateContent.
    """
    url = f"{GEMINI_API_BASE}/models?key={urllib.parse.quote(api_key)}"
    available: List[str] = []
    try:
        req = urllib.request.Request(url, method="GET")
        with urllib.request.urlopen(req, timeout=15) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            for m in data.get("models", []):
                methods = m.get("supportedGenerationMethods", [])
                name = m.get("name", "")
                if "generateContent" in methods and name.startswith("models/gemini-"):
                    short_name = name.replace("models/", "", 1)
                    if any(
                        skip in short_name
                        for skip in ["embedding", "imagen", "tts", "audio", "vision", "aqa"]
                    ):
                        continue
                    available.append(short_name)
    except Exception as exc:
        print(f"[WARN] Model listesi alınamadı: {exc}")

    def model_priority(name: str) -> Tuple[int, str]:
        if "flash" in name and "lite" not in name and "8b" not in name:
            return (0, name)
        if "pro" in name:
            return (1, name)
        if "flash" in name:
            return (2, name)
        return (3, name)

    tiers: Dict[int, List[str]] = {0: [], 1: [], 2: [], 3: []}
    for m in available:
        tiers[model_priority(m)[0]].append(m)
    ordered: List[str] = []
    for t in (0, 1, 2, 3):
        ordered.extend(sorted(tiers[t], reverse=True))

    return ordered


def call_gemini_generate(api_key: str, prompt: str) -> Tuple[Dict[str, Any], str]:
    models = discover_gemini_models(api_key)
    if not models:
        raise RuntimeError("API anahtarı için uygun Gemini modeli bulunamadı.")

    print(f"[INFO] Denenecek Gemini modelleri: {models[:6]}")
    last_error = ""

    for model_name in models:
        url = (
            f"{GEMINI_API_BASE}/models/{model_name}:generateContent"
            f"?key={urllib.parse.quote(api_key)}"
        )
        body = {
            "contents": [{"role": "user", "parts": [{"text": prompt}]}],
            "generationConfig": {
                "temperature": 0.2,
                "responseMimeType": "application/json",
            },
        }

        try:
            req = urllib.request.Request(
                url,
                data=json.dumps(body).encode("utf-8"),
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=90) as resp:
                resp_json = json.loads(resp.read().decode("utf-8"))
                candidates = resp_json.get("candidates", [])
                if not candidates:
                    continue
                parts = candidates[0].get("content", {}).get("parts", [])
                text = "".join(p.get("text", "") for p in parts).strip()
                if not text:
                    continue
                start_idx = text.find("{")
                end_idx = text.rfind("}")
                if start_idx == -1 or end_idx == -1 or end_idx < start_idx:
                    continue
                text = text[start_idx : end_idx + 1]
                parsed = json.loads(text)
                print(f"[INFO] CodeRabbit incelemesi başarıyla üretildi (Model: {model_name})")
                return parsed, model_name
        except urllib.error.HTTPError as http_err:
            err_body = http_err.read().decode("utf-8", errors="replace")
            last_error = f"{model_name} HTTP {http_err.code}: {err_body[:300]}"
            print(f"[WARN] {last_error} -> Sıradaki model deneniyor...")
        except Exception as exc:
            last_error = f"{model_name} Hata: {exc}"
            print(f"[WARN] {last_error} -> Sıradaki model deneniyor...")

    raise RuntimeError(f"Tüm Gemini modelleri başarısız oldu. Son hata: {last_error}")


def extract_diff_metadata(patch: str) -> Tuple[Set[int], Dict[int, str]]:
    """
    Returns:
      1. Set of valid new-file line numbers in the diff hunk.
      2. Map of {new_line_number: exact_line_content} for building exact committable suggestions.
    """
    valid_lines: Set[int] = set()
    line_contents: Dict[int, str] = {}
    current_new_line = 0
    for raw_line in patch.splitlines():
        if raw_line.startswith("@@"):
            m = re.search(r"\+(\d+)(?:,(\d+))?", raw_line)
            if m:
                current_new_line = int(m.group(1))
            continue
        if current_new_line <= 0:
            continue
        if raw_line.startswith("+") and not raw_line.startswith("+++"):
            valid_lines.add(current_new_line)
            line_contents[current_new_line] = raw_line[1:]
            current_new_line += 1
        elif raw_line.startswith("-") and not raw_line.startswith("---"):
            continue
        else:
            valid_lines.add(current_new_line)
            line_contents[current_new_line] = raw_line[1:] if raw_line.startswith(" ") else raw_line
            current_new_line += 1
    return valid_lines, line_contents


def load_repo_context() -> str:
    chunks: List[str] = []
    for fname in ("todo.md", "README.md"):
        if os.path.exists(fname):
            try:
                with open(fname, "r", encoding="utf-8", errors="replace") as f:
                    content = f.read()
                if len(content) > 5000:
                    content = content[:5000] + "\n...[kısaltıldı]"
                chunks.append(f"#### `{fname}`:\n{content}")
            except Exception:
                pass
    return "\n\n".join(chunks)


def build_prompt(
    pr_number: int,
    pr_title: str,
    pr_body: str,
    commits_data: List[Dict[str, Any]],
    files_data: List[Dict[str, Any]],
    repo_context: str,
) -> str:
    commit_lines: List[str] = []
    for c in commits_data:
        sha = (c.get("sha") or "")[:7]
        msg = (c.get("commit", {}).get("message") or "").splitlines()[0]
        author = (
            c.get("commit", {}).get("author", {}).get("name")
            or c.get("author", {}).get("login")
            or "developer"
        )
        commit_lines.append(f"- `{sha}` ({author}): {msg}")
    commits_text = "\n".join(commit_lines) if commit_lines else "- Commit bilgisi bulunamadı"

    files_prompt_parts: List[str] = []
    for f in files_data:
        filename = f.get("filename", "")
        status = f.get("status", "modified")
        additions = f.get("additions", 0)
        deletions = f.get("deletions", 0)
        patch = f.get("patch", "")
        if len(patch) > 14000:
            patch = patch[:14000] + "\n... [Diff kısaltıldı]"

        numbered_patch_lines: List[str] = []
        curr_line = 0
        for line in patch.splitlines():
            if line.startswith("@@"):
                m = re.search(r"\+(\d+)", line)
                if m:
                    curr_line = int(m.group(1))
                numbered_patch_lines.append(line)
            elif line.startswith("-") and not line.startswith("---"):
                numbered_patch_lines.append(f"      {line}")
            elif curr_line > 0:
                numbered_patch_lines.append(f"L{curr_line:<4d} {line}")
                curr_line += 1
            else:
                numbered_patch_lines.append(line)

        numbered_patch = "\n".join(numbered_patch_lines)
        files_prompt_parts.append(
            f"### Dosya: `{filename}` ({status}, +{additions}/-{deletions})\n"
            f"```diff\n{numbered_patch}\n```"
        )

    all_diffs = "\n\n".join(files_prompt_parts)

    return f"""You are **CodeRabbit AI** (`coderabbitai`), the industry-standard automated Pull Request code review system.
Your task is to analyze PR #{pr_number} with extreme technical depth across every commit and every changed file.

### CRITICAL LANGUAGE RULES (VERY IMPORTANT!):
1. **All human-facing explanations, Walkthrough, Commit Analysis, Pre-merge checks, Findings explanations, Nitpicks, and Poem MUST BE IN TURKISH (`tr-TR`).**
2. **All `ai_prompt` fields (`Prompt for AI Agents`) and `global_ai_prompt` MUST BE STRICTLY IN ENGLISH (`en-US`)** following CodeRabbit's exact syntax:
   `"In @<file_path> around lines <start_line> - <end_line>, <exact technical instruction referencing function/struct/variable names and how to fix the issue>."`

### PR Metadata
- **PR #{pr_number}:** {pr_title}
- **PR Description:** {pr_body or "(No description provided)"}

### Commits in this PR
{commits_text}

### Repository Roadmap & Context (`todo.md` & `README.md`)
{repo_context}

### Changed Files & Line-Numbered Diffs
{all_diffs}

### Required JSON Output Schema
Return ONLY a valid JSON object matching this exact structure:
{{
  "walkthrough": "PR'ın ne yaptığını, mimariye etkisini ve çözdüğü problemi anlatan 1-2 paragraflık kapsamlı Türkçe Walkthrough özeti.",
  "changes_table": [
    {{
      "cohort": "Modül / Katman Adı (örn. Borsa Ağ Katmanı)",
      "files": "`src/network.rs`",
      "summary": "Bu dosya grubunda yapılan değişikliklerin detaylı Türkçe özeti."
    }}
  ],
  "sequence_diagram": "sequenceDiagram\\n    participant Main as Ana Görev\\n    participant Net as Network (WS/REST)\\n    participant Binance as Binance Sunucusu\\n    Main->>Net: run_market_stream()\\n    Net->>Binance: WSS @depth@100ms + @aggTrade",
  "effort_score": 3,
  "effort_label": "Moderate (Orta)",
  "estimated_minutes": 15,
  "attention_areas": [
    "`src/network.rs`: Snapshot ve WebSocket delta senkronizasyonundaki `first_update_id` / `final_update_id` sıralama mantığı."
  ],
  "commit_reviews": [
    {{
      "sha": "34362f1",
      "message": "Commit başlığı",
      "what_was_done": "Bu committe yapılan işlemlerin Türkçe özeti.",
      "missing_or_bugs": "Bu committe eksik kalan nokta veya hata riski (Türkçe)."
    }}
  ],
  "pre_merge_checks": [
    {{
      "name": "PR Başlığı ve Kapsam Kontrolü",
      "status": "PASSED",
      "explanation": "PR başlığı yapılan değişiklikleri doğru yansıtıyor."
    }},
    {{
      "name": "Yol Haritası (todo.md) Uyumluluğu",
      "status": "PASSED | WARNING",
      "explanation": "Faz hedeflerinin ne kadarının tamamlandığı ve varsa eksik kalan maddeler."
    }},
    {{
      "name": "Dokümantasyon ve Birim Test Kapsamı",
      "status": "PASSED | WARNING",
      "explanation": "Fonksiyon açıklamaları ve birim testlerinin yeterliliği."
    }}
  ],
  "actionable_comments": [
    {{
      "category": "⚠️ Potential issue | 🛠️ Refactor suggestion | 🐛 Bug | 🔒 Security",
      "severity": "🔴 Critical | 🟠 Major | 🟡 Minor",
      "file": "src/network.rs",
      "start_line": 140,
      "end_line": 153,
      "title": "Kısa ve net Türkçe bulgu başlığı",
      "explanation": "Sorunun ne olduğu, neden önemli olduğu ve nasıl çözülmesi gerektiğinin detaylı Türkçe açıklaması.",
      "suggestion_code": "İlgili satırların yerine geçecek düzeltilmiş kod bloğu (sadece kod, markdown tırnağı olmadan)",
      "ai_prompt": "STRICTLY IN ENGLISH! Format: 'In @src/network.rs around lines 140 - 153, in filter_buffered_deltas(), validate that the first buffered DepthDelta event satisfies first_update_id <= snapshot_last_update_id + 1 and final_update_id >= snapshot_last_update_id + 1, and detect sequence gaps between consecutive deltas.'"
    }}
  ],
  "nitpick_comments": [
    {{
      "file": "src/network.rs",
      "line": 25,
      "title": "Küçük iyileştirme / stil önerisi başlığı (Türkçe)",
      "explanation": "Kod okunabilirliği veya küçük Rust/Python best-practice önerisi (Türkçe).",
      "ai_prompt": "STRICTLY IN ENGLISH! Format: 'In @src/network.rs around line 25, consider making SNAPSHOT_LIMIT configurable via AppConfig instead of a hardcoded constant.'"
    }}
  ],
  "additional_comments": [
    {{
      "file": "src/network.rs",
      "line": 310,
      "comment": "Bu kısımdaki tasarım/uygulama neden başarılı (Türkçe LGTM notu)."
    }}
  ],
  "global_ai_prompt": "STRICTLY IN ENGLISH! Start with: 'Verify each finding against the current code and only fix it if needed.\\n\\n' followed by each actionable finding's English `In @file around lines X - Y, ...` prompt separated by blank lines.",
  "poem": "4 satırlık kafiyeli Türkçe tavşan şiiri (CodeRabbit imzası)."
}}

Strict Rules:
1. `sequence_diagram` MUST be a valid Mermaid `sequenceDiagram` (do not wrap in ```mermaid fences, do not use special characters inside unquoted participant names).
2. Every `ai_prompt` inside `actionable_comments`, `nitpick_comments`, and `global_ai_prompt` MUST BE IN ENGLISH and MUST start with `In @<file> around lines <start> - <end>, ...`.
3. Provide 2 to 5 concrete, high-signal `actionable_comments` referencing real line numbers (`L...`) from the diff, and 1 to 3 `nitpick_comments`.
"""


def format_walkthrough_comment(
    review: Dict[str, Any],
    model_used: str,
    pr_number: int,
    head_sha: str,
) -> str:
    """
    Formats Comment #1: The CodeRabbit Walkthrough & Summary Comment.
    """
    walkthrough = review.get("walkthrough", "")
    changes_table = review.get("changes_table", [])
    seq_diagram = review.get("sequence_diagram", "").strip()
    effort_score = max(1, min(5, int(review.get("effort_score", 3))))
    effort_label = review.get("effort_label", "Moderate (Orta)")
    est_mins = review.get("estimated_minutes", 15)
    attention_areas = review.get("attention_areas", [])
    commit_reviews = review.get("commit_reviews", [])
    pre_merge_checks = review.get("pre_merge_checks", [])
    poem = review.get("poem", "").strip()

    effort_bars = "🟦" * effort_score + "⬜" * (5 - effort_score)

    lines: List[str] = [
        WALKTHROUGH_SIGNATURE,
        "<!-- walkthrough_start -->",
        "",
        "## Walkthrough",
        "",
        walkthrough,
        "",
        "## Changes",
        "",
        "| Cohort / File(s) | Summary |",
        "|---|---|",
    ]

    for row in changes_table:
        cohort = (row.get("cohort") or "Modül").replace("|", "\\|")
        files_str = (row.get("files") or "").replace("|", "\\|")
        summary = (row.get("summary") or "").replace("|", "\\|").replace("\n", " ")
        lines.append(f"| **{cohort}**<br>{files_str} | {summary} |")
    lines.append("")

    if seq_diagram:
        seq_diagram = re.sub(r"^```(?:mermaid)?\s*", "", seq_diagram)
        seq_diagram = re.sub(r"\s*```$", "", seq_diagram)
        lines.extend(
            [
                "## Sequence Diagram(s)",
                "",
                "```mermaid",
                seq_diagram,
                "```",
                "",
            ]
        )

    lines.extend(
        [
            "## Estimated code review effort",
            "",
            f"🎯 {effort_score} ({effort_label}) | ⏱️ ~{est_mins} minutes",
            "",
            f"{effort_bars}",
            "",
        ]
    )
    if attention_areas:
        lines.append("- **Areas requiring extra attention:**")
        for area in attention_areas:
            lines.append(f"  - {area}")
        lines.append("")

    if commit_reviews:
        lines.extend(
            [
                "<details open>",
                "<summary><b>📜 Commit-by-Commit Audit (Her Commit Analizi & Eksik/Hata Kontrolü)</b></summary>",
                "",
                "| Commit | Mesaj | Ne Yapıldı? | Eksik veya Hata Analizi |",
                "| :---: | :--- | :--- | :--- |",
            ]
        )
        for cr in commit_reviews:
            c_sha = (cr.get("sha") or "")[:7]
            c_msg = (cr.get("message") or "").replace("|", "\\|").replace("\n", " ")
            c_done = (cr.get("what_was_done") or "").replace("|", "\\|").replace("\n", " ")
            c_miss = (cr.get("missing_or_bugs") or "Eksik yok").replace("|", "\\|").replace("\n", " ")
            lines.append(f"| `{c_sha}` | {c_msg} | {c_done} | {c_miss} |")
        lines.extend(["", "</details>", ""])

    if pre_merge_checks:
        passed_count = sum(1 for c in pre_merge_checks if c.get("status") == "PASSED")
        lines.extend(
            [
                "<details open>",
                "<summary>✨ <b>Pre-merge checks and finishing touches</b></summary>",
                "",
                f"<details open>",
                f"<summary>✅ Passed checks ({passed_count} / {len(pre_merge_checks)})</summary>",
                "",
                "| Check name | Status | Explanation |",
                "| :--- | :---: | :--- |",
            ]
        )
        for chk in pre_merge_checks:
            c_name = (chk.get("name") or "").replace("|", "\\|")
            c_stat = "✅ Passed" if chk.get("status") == "PASSED" else "⚠️ Warning"
            c_exp = (chk.get("explanation") or "").replace("|", "\\|").replace("\n", " ")
            lines.append(f"| {c_name} | {c_stat} | {c_exp} |")
        lines.extend(["", "</details>", "</details>", ""])

    if poem:
        poem_lines = "\n".join(f"> {l}" for l in poem.splitlines() if l.strip())
        lines.extend(
            [
                "<details>",
                "<summary>🐇 <b>Poem</b></summary>",
                "",
                poem_lines,
                "> 🐇✨",
                "</details>",
                "",
            ]
        )

    lines.extend(
        [
            "<!-- walkthrough_end -->",
            "---",
            "<details>",
            "<summary>🪧 <b>Tips and Commands</b></summary>",
            "",
            f"- **Active Model:** `{model_used}` (Commit: `{head_sha[:7]}`)",
            "- **Trigger a new review:** Post `/review` in a PR comment to re-run CodeRabbit analysis.",
            "</details>",
        ]
    )
    return "\n".join(lines)


def format_inline_comment_body(item: Dict[str, Any]) -> str:
    """
    Formats an individual inline comment attached to a specific file/line in the diff,
    matching CodeRabbit's exact layout (`category | severity`, Turkish explanation,
    `📝 Committable suggestion`, and English `🤖 Prompt for AI Agents`).
    """
    category = item.get("category", "🛠️ Refactor suggestion")
    severity = item.get("severity", "🟡 Minor")
    title = item.get("title", "İnceleme Notu")
    explanation = item.get("explanation", "")
    suggestion_code = (item.get("suggestion_code") or "").strip()
    ai_prompt = (item.get("ai_prompt") or "").strip()

    parts: List[str] = [
        f"_{category}_ | _{severity}_",
        "",
        f"**{title}**",
        "",
        explanation,
    ]

    if suggestion_code:
        sug_clean = re.sub(r"^```[a-zA-Z]*\s*", "", suggestion_code)
        sug_clean = re.sub(r"\s*```$", "", sug_clean)
        parts.extend(
            [
                "",
                "<details>",
                "<summary>📝 <b>Committable suggestion / Proposed fix</b></summary>",
                "",
                "```rust",
                sug_clean,
                "```",
                "</details>",
            ]
        )

    if ai_prompt:
        parts.extend(
            [
                "",
                "<details>",
                "<summary>🤖 <b>Prompt for AI Agents</b></summary>",
                "",
                "```text",
                ai_prompt,
                "```",
                "",
                "</details>",
            ]
        )

    return "\n".join(parts)


def format_review_top_body(
    review: Dict[str, Any],
    commits_data: List[Dict[str, Any]],
    files_data: List[Dict[str, Any]],
    unmapped_actionable: List[Dict[str, Any]],
) -> str:
    """
    Formats Comment #2: The top body of the Pull Request Review (`**Actionable comments posted: X**`),
    including Nitpick comments, Review details, and the global English `Prompt for all review comments with AI agents`.
    """
    actionable = review.get("actionable_comments", [])
    nitpicks = review.get("nitpick_comments", [])
    additional = review.get("additional_comments", [])
    global_ai_prompt = (review.get("global_ai_prompt") or "").strip()

    if not global_ai_prompt and actionable:
        prompts_list = [
            (a.get("ai_prompt") or "").strip()
            for a in actionable
            if (a.get("ai_prompt") or "").strip()
        ]
        if prompts_list:
            global_ai_prompt = (
                "Verify each finding against the current code and only fix it if needed.\n\n"
                + "\n\n".join(prompts_list)
            )

    lines: List[str] = [
        f"**Actionable comments posted: {len(actionable)}**",
        "",
    ]

    # If any actionable comment couldn't be anchored to a diff hunk line, include it under Outside diff range / Actionable comments
    if unmapped_actionable:
        lines.extend(
            [
                "<details open>",
                f"<summary>⚠️ <b>Actionable comments ({len(unmapped_actionable)})</b></summary>",
                "",
                "<blockquote>",
                "",
            ]
        )
        for item in unmapped_actionable:
            f_path = item.get("file", "")
            s_line = item.get("start_line", "")
            e_line = item.get("end_line", s_line)
            lines.extend(
                [
                    f"<details open>",
                    f"<summary>📄 <code>{f_path}</code> (lines <code>{s_line}-{e_line}</code>)</summary>",
                    "",
                    format_inline_comment_body(item),
                    "",
                    "</details>",
                    "",
                ]
            )
        lines.extend(["</blockquote>", "</details>", ""])

    # Global Prompt for all review comments with AI agents (Strictly in English!)
    if global_ai_prompt:
        lines.extend(
            [
                "<details open>",
                "<summary>🤖 <b>Prompt for all review comments with AI agents</b></summary>",
                "",
                "```text",
                global_ai_prompt,
                "```",
                "",
                "</details>",
                "",
            ]
        )

    # Nitpick comments section
    if nitpicks:
        lines.extend(
            [
                "<details>",
                f"<summary>🧹 <b>Nitpick comments ({len(nitpicks)})</b></summary>",
                "",
                "<blockquote>",
                "",
            ]
        )
        for np in nitpicks:
            np_file = np.get("file", "")
            np_line = np.get("line", "")
            np_title = np.get("title", "")
            np_expl = np.get("explanation", "")
            np_prompt = (np.get("ai_prompt") or "").strip()
            lines.extend(
                [
                    "<details>",
                    f"<summary><code>{np_file}</code> (line <code>{np_line}</code>) — <b>{np_title}</b></summary>",
                    "",
                    np_expl,
                    "",
                ]
            )
            if np_prompt:
                lines.extend(
                    [
                        "<details>",
                        "<summary>🤖 <b>Prompt for AI Agents</b></summary>",
                        "",
                        "```text",
                        np_prompt,
                        "```",
                        "",
                        "</details>",
                        "",
                    ]
                )
            lines.extend(["</details>", ""])
        lines.extend(["</blockquote>", "</details>", ""])

    # Review details section
    commit_shas = ", ".join(f"`{(c.get('sha') or '')[:7]}`" for c in commits_data)
    lines.extend(
        [
            "<details>",
            "<summary>📜 <b>Review details</b></summary>",
            "",
            "**Configuration used:** `SpoofHound CodeRabbit Pro (.github/workflows/qodo-review.yml)`",
            "**Review profile:** `ASSERTIVE`",
            "",
            "<details>",
            "<summary>📥 <b>Commits</b></summary>",
            "",
            f"Reviewed commit(s): {commit_shas}",
            "",
            "</details>",
            "",
            "<details>",
            f"<summary>📒 <b>Files selected for processing ({len(files_data)})</b></summary>",
            "",
        ]
    )
    for f in files_data:
        fname = f.get("filename", "")
        add = f.get("additions", 0)
        rem = f.get("deletions", 0)
        lines.append(f"- `{fname}` (+{add}/-{rem})")
    lines.extend(["", "</details>", ""])

    if additional:
        lines.extend(
            [
                "<details>",
                f"<summary>🔇 <b>Additional comments ({len(additional)})</b></summary>",
                "",
                "<blockquote>",
                "",
            ]
        )
        for ac in additional:
            ac_file = ac.get("file", "")
            ac_line = ac.get("line", "")
            ac_text = ac.get("comment", "")
            lines.append(f"- **`{ac_file}` (line `{ac_line}`):** {ac_text}")
        lines.extend(["", "</blockquote>", "</details>", ""])

    lines.append("</details>")
    return "\n".join(lines)


def post_coderabbit_outputs(
    repo: str,
    pr_number: int,
    head_sha: str,
    token: str,
    walkthrough_md: str,
    review_json: Dict[str, Any],
    commits_data: List[Dict[str, Any]],
    files_data: List[Dict[str, Any]],
    valid_lines_by_file: Dict[str, Set[int]],
) -> None:
    # 1. Post or update the Walkthrough comment on the PR conversation
    comments_url = f"{GITHUB_API_BASE}/repos/{repo}/issues/{pr_number}/comments?per_page=100"
    existing_walkthrough_id: Optional[int] = None
    try:
        comments = github_request("GET", comments_url, token)
        for c in comments:
            body_str = c.get("body") or ""
            if WALKTHROUGH_SIGNATURE in body_str or "<!-- spoofhound-ai-coderabbit-review -->" in body_str:
                existing_walkthrough_id = c.get("id")
                break
    except Exception as exc:
        print(f"[WARN] Mevcut yorumlar okunamadı: {exc}")

    if existing_walkthrough_id:
        patch_url = f"{GITHUB_API_BASE}/repos/{repo}/issues/comments/{existing_walkthrough_id}"
        github_request("PATCH", patch_url, token, {"body": walkthrough_md})
        print(f"[INFO] Walkthrough yorumu güncellendi (id={existing_walkthrough_id}).")
    else:
        github_request("POST", comments_url, token, {"body": walkthrough_md})
        print("[INFO] Walkthrough yorumu oluşturuldu.")

    # 2. Prepare inline review comments for `Actionable comments`
    actionable = review_json.get("actionable_comments", [])
    inline_comments: List[Dict[str, Any]] = []
    unmapped_actionable: List[Dict[str, Any]] = []

    for item in actionable:
        f_path = item.get("file", "")
        end_line = item.get("end_line") or item.get("start_line")
        if not isinstance(end_line, int) or f_path not in valid_lines_by_file:
            unmapped_actionable.append(item)
            continue

        valid_set = valid_lines_by_file[f_path]
        if end_line not in valid_set:
            candidates = [c for c in valid_set if abs(c - end_line) <= 5]
            if not candidates:
                unmapped_actionable.append(item)
                continue
            end_line = min(candidates, key=lambda x: abs(x - end_line))

        inline_comments.append(
            {
                "path": f_path,
                "line": end_line,
                "side": "RIGHT",
                "body": format_inline_comment_body(item),
            }
        )

    review_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/reviews"
    top_body = format_review_top_body(
        review_json, commits_data, files_data, unmapped_actionable
    )

    review_payload: Dict[str, Any] = {
        "commit_id": head_sha,
        "body": top_body,
        "event": "COMMENT",
    }
    if inline_comments:
        review_payload["comments"] = inline_comments

    try:
        github_request("POST", review_url, token, review_payload)
        print(
            f"[INFO] CodeRabbit PR Review başarıyla gönderildi "
            f"(inline={len(inline_comments)}, unmapped={len(unmapped_actionable)})!"
        )
    except Exception as exc:
        print(f"[WARN] Inline review hatası ({exc}), tüm bulgular ana review gövdesiyle gönderiliyor...")
        fallback_body = format_review_top_body(
            review_json, commits_data, files_data, actionable
        )
        github_request(
            "POST",
            review_url,
            token,
            {"commit_id": head_sha, "body": fallback_body, "event": "COMMENT"},
        )


def main() -> int:
    github_token = os.environ.get("GITHUB_TOKEN", "").strip()
    gemini_key = os.environ.get("GEMINI_API_KEY", "").strip()
    repo = os.environ.get("GITHUB_REPOSITORY", "").strip()
    event_path = os.environ.get("GITHUB_EVENT_PATH", "").strip()

    if not github_token or not gemini_key:
        print("[ERROR] GITHUB_TOKEN veya GEMINI_API_KEY eksik!")
        return 1

    if not event_path or not os.path.exists(event_path):
        print("[ERROR] GITHUB_EVENT_PATH bulunamadı!")
        return 1

    with open(event_path, "r", encoding="utf-8") as f:
        event = json.load(f)

    pr_number: Optional[int] = None
    if "pull_request" in event:
        pr_number = event["pull_request"].get("number")
    elif "issue" in event and "pull_request" in event["issue"]:
        comment_body = (event.get("comment", {}).get("body") or "").strip().lower()
        if not any(
            cmd in comment_body
            for cmd in ["/review", "/describe", "/improve", "@ai", "@coderabbitai"]
        ):
            print("[INFO] Yorum bir inceleme komutu içermiyor, atlanıyor.")
            return 0
        pr_number = event["issue"].get("number")

    if not pr_number:
        print("[INFO] PR numarası tespit edilemedi, çıkılıyor.")
        return 0

    pr_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}"
    pr_data = github_request("GET", pr_url, github_token)
    pr_title = pr_data.get("title", "")
    pr_body = pr_data.get("body") or ""
    head_sha = pr_data.get("head", {}).get("sha", "")

    commits_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/commits?per_page=50"
    commits_data = github_request("GET", commits_url, github_token)

    files_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/files?per_page=50"
    files_data = github_request("GET", files_url, github_token)

    valid_lines_by_file: Dict[str, Set[int]] = {}
    for f in files_data:
        fname = f.get("filename", "")
        patch = f.get("patch", "")
        if fname and patch:
            valid_lines, _ = extract_diff_metadata(patch)
            valid_lines_by_file[fname] = valid_lines

    repo_context = load_repo_context()
    prompt = build_prompt(
        pr_number, pr_title, pr_body, commits_data, files_data, repo_context
    )
    review_json, model_used = call_gemini_generate(gemini_key, prompt)

    walkthrough_md = format_walkthrough_comment(
        review_json, model_used, pr_number, head_sha
    )

    post_coderabbit_outputs(
        repo=repo,
        pr_number=pr_number,
        head_sha=head_sha,
        token=github_token,
        walkthrough_md=walkthrough_md,
        review_json=review_json,
        commits_data=commits_data,
        files_data=files_data,
        valid_lines_by_file=valid_lines_by_file,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
