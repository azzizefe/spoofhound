#!/usr/bin/env python3
"""
SpoofHound CodeRabbit-Style AI PR Reviewer (Powered by Google Gemini)
Generates:
  1. Walkthrough & High-level Summary (Turkish)
  2. File-by-File Change Summary Table
  3. Mermaid Architecture / Sequence Diagram
  4. Review Effort (1-5), Quality Score, Security & Performance Audit
  5. Actionable Code Suggestions & Inline Pull Request Review Comments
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
BOT_SIGNATURE = "<!-- spoofhound-ai-coderabbit-review -->"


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
        "User-Agent": "SpoofHound-AI-Reviewer/2.0",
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
    Queries the Google AI Studio API for models enabled on this API key that support
    generateContent, sorted by preference (latest flash & pro models first).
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
                    # Skip embedding, vision-only, tts, or image-generation models
                    if any(
                        skip in short_name
                        for skip in ["embedding", "imagen", "tts", "audio", "vision", "aqa"]
                    ):
                        continue
                    available.append(short_name)
    except Exception as exc:
        print(f"[WARN] Model listesi alınamadı, varsayılan liste kullanılacak: {exc}")

    # Priority order keywords
    def model_priority(name: str) -> Tuple[int, str]:
        if "flash" in name and "lite" not in name and "8b" not in name:
            return (0, name)
        if "pro" in name:
            return (1, name)
        if "flash" in name:
            return (2, name)
        return (3, name)

    available.sort(key=model_priority)
    # Sort descending within each tier so newer versions come first
    tiers: Dict[int, List[str]] = {0: [], 1: [], 2: [], 3: []}
    for m in available:
        tiers[model_priority(m)[0]].append(m)
    ordered: List[str] = []
    for t in (0, 1, 2, 3):
        ordered.extend(sorted(tiers[t], reverse=True))

    return ordered


def call_gemini_generate(api_key: str, prompt: str) -> Tuple[Dict[str, Any], str]:
    """
    Calls Gemini generateContent across available models until one succeeds and returns
    parsed JSON along with the model name used.
    """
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
            "contents": [{" role": "user", "parts": [{"text": prompt}]}],
            "generationConfig": {
                "temperature": 0.2,
                "responseMimeType": "application/json",
            },
        }
        # Fix role key without leading space
        body["contents"][0] = {"role": "user", "parts": [{"text": prompt}]}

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
                # Strip markdown fences if model wrapped JSON
                if text.startswith("```"):
                    text = re.sub(r"^```(?:json)?\s*", "", text)
                    text = re.sub(r"\s*```$", "", text)
                parsed = json.loads(text)
                print(f"[INFO] İnceleme başarıyla üretildi (Model: {model_name})")
                return parsed, model_name
        except urllib.error.HTTPError as http_err:
            err_body = http_err.read().decode("utf-8", errors="replace")
            last_error = f"{model_name} HTTP {http_err.code}: {err_body[:300]}"
            print(f"[WARN] {last_error} -> Sıradaki model deneniyor...")
        except Exception as exc:
            last_error = f"{model_name} Hata: {exc}"
            print(f"[WARN] {last_error} -> Sıradaki model deneniyor...")

    raise RuntimeError(f"Tüm Gemini modelleri başarısız oldu. Son hata: {last_error}")


def extract_valid_diff_lines(patch: str) -> Set[int]:
    """
    Parses a unified diff patch and returns the set of valid new-file line numbers
    that GitHub allows inline PR review comments on.
    """
    valid_lines: Set[int] = set()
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
            current_new_line += 1
        elif raw_line.startswith("-") and not raw_line.startswith("---"):
            # Deleted line in old file; does not advance new line counter
            continue
        else:
            valid_lines.add(current_new_line)
            current_new_line += 1
    return valid_lines


def build_prompt(
    pr_number: int,
    pr_title: str,
    pr_body: str,
    files_data: List[Dict[str, Any]],
) -> str:
    files_prompt_parts: List[str] = []
    for f in files_data:
        filename = f.get("filename", "")
        status = f.get("status", "modified")
        additions = f.get("additions", 0)
        deletions = f.get("deletions", 0)
        patch = f.get("patch", "")
        if len(patch) > 12000:
            patch = patch[:12000] + "\n... [Diff kısaltıldı]"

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

    return f"""Sen **CodeRabbit Pro** seviyesinde çalışan, kıdemli bir Rust, Yüksek Frekanslı Finansal Sistemler (L2 Orderbook, WebSocket, Piyasa Mikroyapısı) ve Yazılım Mimarisi Kod İnceleme Uzmanısın.
Aşağıdaki Pull Request'i **tamamen Türkçe** olarak, çok detaylı, yapıcı ve profesyonel şekilde incele.

### PR Bilgileri
- **PR #{pr_number}:** {pr_title}
- **PR Açıklaması:** {pr_body or "(Açıklama girilmemiş)"}

### Değişen Dosyalar ve Satır Numaralı Diff'ler
{all_diffs}

### Görevin
Lütfen yanıtını **yalnızca geçerli bir JSON nesnesi** olarak döndür. Şema tam olarak şöyle olmalıdır:
{{
  "walkthrough": "PR'ın ne yaptığını, mimariye etkisini ve çözdüğü problemi anlatan 1-2 paragraflık kapsamlı Türkçe özet.",
  "effort_score": 2,
  "quality_score": 92,
  "security_summary": "Güvenlik analizi özeti (örn. Bellek güvenliği, API/TLS kullanımı, DoS/bellek şişmesi riskleri).",
  "performance_summary": "Performans ve gecikme (latency) analizi özeti (örn. 100ms WebSocket işleme, asenkron görev yönetimi, tahsisatlar).",
  "file_summaries": [
    {{
      "file": "dosya/yolu.rs",
      "change_type": "Eklendi | Güncellendi | Yapılandırma",
      "summary": "Bu dosyada yapılan değişikliklerin net ve teknik özeti."
    }}
  ],
  "mermaid_diagram": "flowchart LR\\n  A[\\"Borsa WebSocket\\"] --> B[\\"SpoofHound\\"]",
  "findings": [
    {{
      "severity": "Kritik | Uyarı | Öneri | İyileştirme",
      "file": "src/network.rs",
      "line": 42,
      "title": "Bulgu başlığı",
      "explanation": "Neden önemli olduğu ve nasıl iyileştirilebileceğinin detaylı açıklaması.",
      "suggestion_code": "Varsa önerilen düzeltilmiş Rust/YAML kod bloğu, yoksa boş string"
    }}
  ],
  "positive_highlights": [
    "Kodda çok iyi uygulanmış mimari veya Rust pratiklerinden 2-4 maddelik övgü/artı yönler."
  ],
  "poem": "Değişiklikleri anlatan 4 satırlık esprili, kafiyeli Türkçe PR şiiri (CodeRabbit tarzı)."
}}

Kurallar:
1. `mermaid_diagram` alanında yalnızca `flowchart TD`, `flowchart LR` veya `sequenceDiagram` kullan ve düğüm etiketlerini çift tırnak içine al (örn. `A["WebSocket Akışı"] --> B["Emir Defteri"]`). Başında ```mermaid yazma, sadece diyagram kodunu yaz.
2. `findings` dizisinde en az 2, en fazla 6 adet somut, teknik ve gerçek satır numaralarına (`L...` ile gösterilen yeni dosya satırlarına) dayanan inceleme noktası üret.
3. Tüm metinler akıcı ve teknik Türkçe olmalıdır.
"""


def format_coderabbit_markdown(
    review: Dict[str, Any],
    model_used: str,
    pr_number: int,
    head_sha: str,
) -> str:
    walkthrough = review.get("walkthrough", "Değişiklik özeti oluşturuldu.")
    effort = int(review.get("effort_score", 2))
    effort = max(1, min(5, effort))
    effort_bars = "🟦" * effort + "⬜" * (5 - effort)
    quality = review.get("quality_score", 90)
    sec_summary = review.get("security_summary", "Herhangi bir güvenlik açığı tespit edilmedi.")
    perf_summary = review.get("performance_summary", "Düşük gecikmeli asenkron yapı uygun.")
    file_summaries = review.get("file_summaries", [])
    mermaid_code = review.get("mermaid_diagram", "").strip()
    findings = review.get("findings", [])
    highlights = review.get("positive_highlights", [])
    poem = review.get("poem", "").strip()

    lines: List[str] = [
        BOT_SIGNATURE,
        "## 🐰 SpoofHound AI — CodeRabbit Pro Kod İncelemesi",
        "",
        f"> **İncelenen PR:** `#{pr_number}` (`{head_sha[:7]}`) &nbsp;|&nbsp; "
        f"**Model:** `{model_used}` &nbsp;|&nbsp; "
        f"**Kod Kalite Puanı:** **{quality}/100** 🏆",
        "",
        "### 📋 Walkthrough (Değişiklik Özeti)",
        walkthrough,
        "",
    ]

    if file_summaries:
        lines.extend(
            [
                "### 🗂️ Değişen Dosyalar Tablosu",
                "| Dosya | Tür | Değişiklik Özeti |",
                "| :--- | :---: | :--- |",
            ]
        )
        for fs in file_summaries:
            f_path = fs.get("file", "")
            c_type = fs.get("change_type", "Güncellendi")
            f_sum = fs.get("summary", "").replace("\n", " ")
            lines.append(f"| `{f_path}` | `{c_type}` | {f_sum} |")
        lines.append("")

    if mermaid_code:
        # Clean any accidental markdown fences
        mermaid_code = re.sub(r"^```(?:mermaid)?\s*", "", mermaid_code)
        mermaid_code = re.sub(r"\s*```$", "", mermaid_code)
        lines.extend(
            [
                "<details open>",
                "<summary><b>📐 Mimari ve Veri Akışı Diyagramı (Mermaid)</b></summary>",
                "",
                "```mermaid",
                mermaid_code,
                "```",
                "</details>",
                "",
            ]
        )

    lines.extend(
        [
            "### 🛡️ Güvenlik, Performans ve İnceleme Karnesi",
            "| Kategori | Durum / Değerlendirme |",
            "| :--- | :--- |",
            f"| 🎯 **İnceleme Eforu** | {effort_bars} (`{effort}/5`) |",
            f"| 🔒 **Güvenlik Analizi** | {sec_summary} |",
            f"| ⚡ **Performans & Gecikme** | {perf_summary} |",
            "",
        ]
    )

    if highlights:
        lines.append("### ✨ Öne Çıkan Güçlü Yönler")
        for h in highlights:
            lines.append(f"- ✅ {h}")
        lines.append("")

    if findings:
        lines.append(f"### 🔍 Detaylı Kod İnceleme Bulguları ({len(findings)} Bulgu)")
        lines.append("")
        severity_icons = {
            "Kritik": "🚨",
            "Uyarı": "⚠️",
            "Öneri": "💡",
            "İyileştirme": "🛠️",
        }
        for idx, item in enumerate(findings, start=1):
            sev = item.get("severity", "Öneri")
            icon = severity_icons.get(sev, "💡")
            f_name = item.get("file", "")
            f_line = item.get("line", "")
            title = item.get("title", "İnceleme Notu")
            expl = item.get("explanation", "")
            sug = item.get("suggestion_code", "").strip()

            loc = f"`{f_name}:{f_line}`" if f_line else f"`{f_name}`"
            lines.extend(
                [
                    f"<details open>",
                    f"<summary>{icon} <b>[{idx}] [{sev}] {title}</b> ({loc})</summary>",
                    "",
                    expl,
                    "",
                ]
            )
            if sug:
                sug = re.sub(r"^```[a-zA-Z]*\s*", "", sug)
                sug = re.sub(r"\s*```$", "", sug)
                lines.extend(
                    [
                        "**Önerilen Kod / İyileştirme:**",
                        "```rust",
                        sug,
                        "```",
                    ]
                )
            lines.extend(["</details>", ""])

    if poem:
        poem_formatted = "\n".join(f"> *{l}*" for l in poem.splitlines() if l.strip())
        lines.extend(
            [
                "<details>",
                "<summary><b>📜 PR Şiiri (CodeRabbit İmzası)</b></summary>",
                "",
                poem_formatted,
                "</details>",
                "",
            ]
        )

    lines.extend(
        [
            "---",
            "<sub>💡 **İpucu:** PR altında `/review` yorumu yazarak istediğiniz zaman "
            "yeniden detaylı yapay zeka incelemesi tetikleyebilirsiniz.</sub>",
        ]
    )
    return "\n".join(lines)


def post_review_to_github(
    repo: str,
    pr_number: int,
    head_sha: str,
    token: str,
    summary_markdown: str,
    findings: List[Dict[str, Any]],
    valid_lines_by_file: Dict[str, Set[int]],
) -> None:
    """
    1. Posts/Updates the main CodeRabbit summary comment on the PR conversation.
    2. Posts inline review comments on specific changed lines in the 'Files changed' tab!
    """
    # 1. Check existing issue comments to update or create
    comments_url = f"{GITHUB_API_BASE}/repos/{repo}/issues/{pr_number}/comments?per_page=100"
    existing_comment_id: Optional[int] = None
    try:
        comments = github_request("GET", comments_url, token)
        for c in comments:
            if BOT_SIGNATURE in (c.get("body") or ""):
                existing_comment_id = c.get("id")
                break
    except Exception as exc:
        print(f"[WARN] Mevcut yorumlar okunamadı: {exc}")

    if existing_comment_id:
        patch_url = f"{GITHUB_API_BASE}/repos/{repo}/issues/comments/{existing_comment_id}"
        github_request("PATCH", patch_url, token, {"body": summary_markdown})
        print(f"[INFO] Ana PR inceleme yorumu güncellendi (comment_id={existing_comment_id}).")
    else:
        github_request("POST", comments_url, token, {"body": summary_markdown})
        print("[INFO] Ana PR inceleme yorumu oluşturuldu.")

    # 2. Build inline review comments for lines that exist in the diff
    inline_comments: List[Dict[str, Any]] = []
    for item in findings:
        f_path = item.get("file", "")
        line_no = item.get("line")
        if not isinstance(line_no, int) or f_path not in valid_lines_by_file:
            continue
        if line_no not in valid_lines_by_file[f_path]:
            # Try nearest valid line within +/- 3 lines
            candidates = [
                 candidate
                for candidate in valid_lines_by_file[f_path]
                if abs(candidate - line_no) <= 3
            ]
            if not candidates:
                continue
            line_no = min(candidates, key=lambda x: abs(x - line_no))

        sev = item.get("severity", "Öneri")
        title = item.get("title", "İnceleme Notu")
        expl = item.get("explanation", "")
        sug = item.get("suggestion_code", "").strip()

        inline_body = f"**[{sev}] {title}**\n\n{expl}"
        if sug:
            sug_clean = re.sub(r"^```[a-zA-Z]*\s*", "", sug)
            sug_clean = re.sub(r"\s*```$", "", sug_clean)
            inline_body += f"\n\n```rust\n{sug_clean}\n```"

        inline_comments.append(
            {
                "path": f_path,
                "line": line_no,
                "side": "RIGHT",
                "body": inline_body,
            }
        )

    if inline_comments:
        review_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/reviews"
        review_payload = {
            "commit_id": head_sha,
            "body": f"🔎 **SpoofHound AI** tarafından kod satırlarına **{len(inline_comments)} adet satır içi (inline) inceleme notu** eklendi.",
            "event": "COMMENT",
            "comments": inline_comments,
        }
        try:
            github_request("POST", review_url, token, review_payload)
            print(f"[INFO] {len(inline_comments)} adet satır içi (inline) PR review yorumu eklendi!")
        except Exception as exc:
            print(f"[WARN] Satır içi review gönderilemedi (ana yorum zaten paylaşıldı): {exc}")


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

    # Determine PR number from pull_request event or issue_comment event
    pr_number: Optional[int] = None
    if "pull_request" in event:
        pr_number = event["pull_request"].get("number")
    elif "issue" in event and "pull_request" in event["issue"]:
        comment_body = (event.get("comment", {}).get("body") or "").strip().lower()
        if not any(cmd in comment_body for cmd in ["/review", "/describe", "/improve", "@ai"]):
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

    files_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/files?per_page=50"
    files_data = github_request("GET", files_url, github_token)

    valid_lines_by_file: Dict[str, Set[int]] = {}
    for f in files_data:
        fname = f.get("filename", "")
        patch = f.get("patch", "")
        if fname and patch:
            valid_lines_by_file[fname] = extract_valid_diff_lines(patch)

    prompt = build_prompt(pr_number, pr_title, pr_body, files_data)
    review_json, model_used = call_gemini_generate(gemini_key, prompt)

    summary_md = format_coderabbit_markdown(review_json, model_used, pr_number, head_sha)
    findings = review_json.get("findings", [])

    post_review_to_github(
        repo=repo,
        pr_number=pr_number,
        head_sha=head_sha,
        token=github_token,
        summary_markdown=summary_md,
        findings=findings,
        valid_lines_by_file=valid_lines_by_file,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
