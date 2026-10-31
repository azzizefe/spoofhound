#!/usr/bin/env python3
"""
SpoofHound CodeRabbit Pro AI PR Reviewer (Powered by Google Gemini)
Features:
  1. Commit-by-Commit Analysis (inspects every commit in the PR)
  2. Roadmap / Todo Verification (what was done, what is missing, where bugs are)
  3. Walkthrough & File-by-File Summary Table + Mermaid Architecture Diagram
  4. Effort (1-5), Quality Score (0-100), Security & Performance Audit
  5. Per-Finding "🤖 Prompt for AI Agents" (copy-pasteable prompt for AI coding assistants)
  6. Master "🤖 All-in-One Prompt for AI Agents" to fix all issues in a single prompt
  7. Inline Pull Request Review Comments on specific diff lines with `🤖 Prompt for AI Agents`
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
        "User-Agent": "SpoofHound-CodeRabbit-Reviewer/3.0",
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
            continue
        else:
            valid_lines.add(current_new_line)
            current_new_line += 1
    return valid_lines


def load_repo_context() -> str:
    """
    Reads README.md and todo.md from the workspace so the AI reviewer can check
    if anything in the roadmap/phase was missed or partially implemented.
    """
    chunks: List[str] = []
    for fname in ("todo.md", "README.md"):
        if os.path.exists(fname):
            try:
                with open(fname, "r", encoding="utf-8", errors="replace") as f:
                    content = f.read()
                if len(content) > 5000:
                    content = content[:5000] + "\n...[kısaltıldı]"
                chunks.append(f"#### `{fname}` İçeriği:\n{content}")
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
    # Format commits list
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

    # Format file diffs with exact line numbers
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
Aşağıdaki Pull Request'i, içindeki **her bir commit'i**, **değişen her satırı** ve projenin `todo.md` hedeflerini karşılaştırarak **tamamen Türkçe** olarak incele.

### PR Bilgileri
- **PR #{pr_number}:** {pr_title}
- **PR Açıklaması:** {pr_body or "(Açıklama girilmemiş)"}

### PR İçindeki Commit'ler (Tek Tek İncelenecek)
{commits_text}

### Proje Bağlamı (`todo.md` ve `README.md`)
{repo_context}

### Değişen Dosyalar ve Satır Numaralı Diff'ler
{all_diffs}

### Görevin
Lütfen yanıtını **yalnızca geçerli bir JSON nesnesi** olarak döndür. Şema tam olarak şöyle olmalıdır:
{{
  "walkthrough": "PR'ın ne yaptığını, mimariye etkisini ve çözdüğü problemi anlatan kapsamlı Türkçe özet.",
  "effort_score": 2,
  "quality_score": 92,
  "security_summary": "Güvenlik analizi özeti (Bellek güvenliği, TLS/WSS, hata yönetimi, DoS/bellek şişmesi riskleri).",
  "performance_summary": "Performans ve gecikme (latency) analizi özeti (100ms WebSocket işleme, asenkron görev yönetimi, tahsisatlar).",
  "commit_reviews": [
    {{
      "sha": "34362f1",
      "message": "Commit başlığı",
      "what_was_done": "Bu committe tam olarak ne yapıldı?",
      "missing_or_bugs": "Bu committe eksik kalan bir şey veya hata riski var mı?"
    }}
  ],
  "completeness_check": {{
    "completed_items": [
      "Bu PR'da başarıyla tamamlanan özellik veya görev maddeleri"
    ],
    "missing_or_incomplete": [
      "Hedeflenen fazda veya kodda eksik kalan, unutulan ya da dikkat edilmesi gereken noktalar (yoksa bir sonraki faz için hazırlık notları)"
    ],
    "potential_bugs": [
      "Kodda çalışma zamanında hata üretebilecek edge-case veya bug noktaları"
    ]
  }},
  "file_summaries": [
    {{
      "file": "src/network.rs",
      "change_type": "Eklendi | Güncellendi | Yapılandırma",
      "summary": "Bu dosyada yapılan değişikliklerin net ve teknik özeti."
    }}
  ],
  "mermaid_diagram": "flowchart LR\\n  A[\\"Borsa WebSocket\\"] --> B[\\"SpoofHound\\"]",
  "findings": [
    {{
      "severity": "Kritik | Uyarı | Öneri | İyileştirme",
      "file": "src/network.rs",
      "line": 142,
      "title": "Bulgu başlığı (nerede hata/eksik var)",
      "explanation": "Neden önemli olduğu, hangi satırda ne sorun olduğu ve nasıl düzeltilmesi gerektiğinin detaylı açıklaması.",
      "suggestion_code": "Önerilen düzeltilmiş Rust/YAML/Python kod bloğu",
      "ai_prompt": "Bu sorunu bir AI kodlama ajanına (Antigravity / Cursor / Claude) tek seferde çözdürmek için kopyalanıp yapıştırılacak net Türkçe talimat. Örn: '@[src/network.rs] 140-155. satırlar arasındaki filter_buffered_deltas fonksiyonunda Binance protokolüne göre ilk paketin first_update_id <= last_update_id + 1 kontrolünü ekle ve birim testini güncelle.'"
    }}
  ],
  "master_ai_prompt": "Bu PR'daki TÜM eksikleri ve iyileştirmeleri bir AI kodlama asistanına (Antigravity / Cursor) tek seferde yaptırmak için kopyalanıp yapıştırılabilecek kapsamlı, dosya ve satır numaralı Türkçe Master Prompt.",
  "positive_highlights": [
    "Kodda çok iyi uygulanmış mimari veya Rust pratiklerinden 2-4 maddelik artı yönler."
  ],
  "poem": "Değişiklikleri anlatan 4 satırlık esprili, kafiyeli Türkçe PR şiiri (CodeRabbit imzası)."
}}

Kurallar:
1. `mermaid_diagram` alanında yalnızca `flowchart TD`, `flowchart LR` veya `sequenceDiagram` kullan ve düğüm etiketlerini çift tırnak içine al (örn. `A["WebSocket Akışı"] --> B["Emir Defteri"]`). Başında ```mermaid yazma.
2. `findings` dizisinde en az 2, en fazla 6 adet somut, teknik ve gerçek satır numaralarına (`L...` ile gösterilen yeni dosya satırlarına) dayanan inceleme noktası üret. Her birinin içinde mutlaka kopyalanabilir `ai_prompt` olsun!
3. `commit_reviews` içinde PR'daki her commit'i tek tek değerlendir.
4. `master_ai_prompt` alanı doğrudan kullanıcının kopyalayıp AI asistana yapıştırabileceği netlikte ve dosya/satır referanslı olsun.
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
    commit_reviews = review.get("commit_reviews", [])
    completeness = review.get("completeness_check", {})
    file_summaries = review.get("file_summaries", [])
    mermaid_code = review.get("mermaid_diagram", "").strip()
    findings = review.get("findings", [])
    master_ai_prompt = review.get("master_ai_prompt", "").strip()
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

    # 1. Commit-by-Commit Review Table
    if commit_reviews:
        lines.extend(
            [
                "### 📜 Commit Bazlı Analiz (Her Commit'te Ne Yapıldı & Eksik/Hata Kontrolü)",
                "| Commit | Mesaj | Ne Yapıldı? | Eksik veya Hata Riski |",
                "| :---: | :--- | :--- | :--- |",
            ]
        )
        for cr in commit_reviews:
            c_sha = cr.get("sha", "")[:7]
            c_msg = (cr.get("message") or "").replace("|", "\\|").replace("\n", " ")
            c_done = (cr.get("what_was_done") or "").replace("|", "\\|").replace("\n", " ")
            c_miss = (cr.get("missing_or_bugs") or "Eksik yok").replace("|", "\\|").replace("\n", " ")
            lines.append(f"| `{c_sha}` | {c_msg} | {c_done} | {c_miss} |")
        lines.append("")

    # 2. Completeness & Bug Check (Ne Yapılmış / Eksik Var mı / Nerede Hata Var?)
    completed_items = completeness.get("completed_items", [])
    missing_items = completeness.get("missing_or_incomplete", [])
    potential_bugs = completeness.get("potential_bugs", [])
    if completed_items or missing_items or potential_bugs:
        lines.extend(
            [
                "### 🎯 Yol Haritası (`todo.md`) & Eksik / Hata Doğrulaması",
                "",
            ]
        )
        if completed_items:
            lines.append("**✅ Tamamlananlar (Ne Yapılmış?):**")
            for item in completed_items:
                lines.append(f"- ✔️ {item}")
            lines.append("")
        if missing_items:
            lines.append("**⚠️ Eksik Kalanlar / Dikkat Edilmesi Gerekenler (Eksik Var mı?):**")
            for item in missing_items:
                lines.append(f"- ⚠️ {item}")
            lines.append("")
        if potential_bugs:
            lines.append("**🐛 Potansiyel Hata Noktaları / Edge-Case'ler (Nerede Hata Var?):**")
            for item in potential_bugs:
                lines.append(f"- 🐛 {item}")
            lines.append("")

    # 3. Changed Files Table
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
            f_sum = fs.get("summary", "").replace("|", "\\|").replace("\n", " ")
            lines.append(f"| `{f_path}` | `{c_type}` | {f_sum} |")
        lines.append("")

    # 4. Mermaid Diagram
    if mermaid_code:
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

    # 5. Security, Performance & Effort Table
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

    # 6. Actionable Findings + Per-Finding AI Agent Prompts
    if findings:
        lines.append(
            f"### 🔍 Detaylı Kod İnceleme Bulguları & AI Agent Promptları ({len(findings)} Bulgu)"
        )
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
            ai_prompt = item.get("ai_prompt", "").strip()

            loc = f"`{f_name}:{f_line}`" if f_line else f"`{f_name}`"
            lines.extend(
                [
                    "<details open>",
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
                        "**🛠️ Önerilen Kod Düzeltmesi:**",
                        "```rust",
                        sug,
                        "```",
                        "",
                    ]
                )
            if ai_prompt:
                lines.extend(
                    [
                        "<details open>",
                        "<summary>🤖 <b>Prompt for AI Agents (Kopyala & AI Asistana Yapıştır)</b></summary>",
                        "",
                        "```text",
                        ai_prompt,
                        "```",
                        "</details>",
                        "",
                    ]
                )
            lines.extend(["</details>", ""])

    # 7. Master All-in-One AI Prompt
    if master_ai_prompt:
        lines.extend(
            [
                "### 🤖 Tüm Bulguları Tek Seferde Çözen Master AI Agent Promptu",
                "> Aşağıdaki kutunun sağ üstündeki **Copy** butonuna tıklayıp doğrudan AI kodlama asistanına (Antigravity / Cursor / Claude) yapıştırarak tüm iyileştirmeleri tek seferde uygulatabilirsin:",
                "",
                "```text",
                master_ai_prompt,
                "```",
                "",
            ]
        )

    # 8. Poem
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
    2. Posts inline review comments on specific changed lines in the 'Files changed' tab,
       each including a collapsible '🤖 Prompt for AI Agents' block!
    """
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

    inline_comments: List[Dict[str, Any]] = []
    for item in findings:
        f_path = item.get("file", "")
        line_no = item.get("line")
        if not isinstance(line_no, int) or f_path not in valid_lines_by_file:
            continue
        if line_no not in valid_lines_by_file[f_path]:
            candidates = [
                candidate
                for candidate in valid_lines_by_file[f_path]
                if abs(candidate - line_no) <= 5
            ]
            if not candidates:
                continue
            line_no = min(candidates, key=lambda x: abs(x - line_no))

        sev = item.get("severity", "Öneri")
        title = item.get("title", "İnceleme Notu")
        expl = item.get("explanation", "")
        sug = item.get("suggestion_code", "").strip()
        ai_prompt = item.get("ai_prompt", "").strip()

        inline_body = f"### 🐰 [{sev}] {title}\n\n{expl}"
        if sug:
            sug_clean = re.sub(r"^```[a-zA-Z]*\s*", "", sug)
            sug_clean = re.sub(r"\s*```$", "", sug_clean)
            inline_body += f"\n\n**🛠️ Önerilen Kod:**\n```rust\n{sug_clean}\n```"
        if ai_prompt:
            inline_body += (
                "\n\n<details open>\n"
                "<summary>🤖 <b>Prompt for AI Agents (Kopyala & AI Asistana Yapıştır)</b></summary>\n\n"
                f"```text\n{ai_prompt}\n```\n"
                "</details>"
            )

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
            "body": (
                f"🔎 **SpoofHound AI (CodeRabbit Pro Modu)** tarafından kod satırlarına "
                f"**{len(inline_comments)} adet satır içi (inline) inceleme notu ve AI Agent Promptu** eklendi."
            ),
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

    commits_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/commits?per_page=50"
    commits_data = github_request("GET", commits_url, github_token)

    files_url = f"{GITHUB_API_BASE}/repos/{repo}/pulls/{pr_number}/files?per_page=50"
    files_data = github_request("GET", files_url, github_token)

    valid_lines_by_file: Dict[str, Set[int]] = {}
    for f in files_data:
        fname = f.get("filename", "")
        patch = f.get("patch", "")
        if fname and patch:
            valid_lines_by_file[fname] = extract_valid_diff_lines(patch)

    repo_context = load_repo_context()
    prompt = build_prompt(pr_number, pr_title, pr_body, commits_data, files_data, repo_context)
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
