#!/usr/bin/env python3
"""Watcher silencioso para GitHub Actions / GitHub Releases.

Consulta la API pública de GitHub usando cabeceras ETag (`If-None-Match`) para no
consumir cuota cuando no hay cambios (HTTP 304 no cuenta en el rate limit).
Permanece en silencio mientras el run está en curso y termina en cuanto pasa a
`completed` (exit 0 si `success`, exit 1 en cualquier otro caso).
"""

import argparse
import json
import sys
import time
import urllib.error
import urllib.request

API = "https://api.github.com"


def fetch_json(url: str, etag: str | None = None) -> tuple[dict | None, str | None, int]:
    headers = {
        "User-Agent": "horizon-mca-ci-watcher",
        "Accept": "application/vnd.github+json",
    }
    if etag:
        headers["If-None-Match"] = etag
    req = urllib.request.Request(url, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            return json.loads(resp.read().decode("utf-8")), resp.headers.get("ETag"), resp.status
    except urllib.error.HTTPError as err:
        if err.code == 304:
            return None, etag, 304
        if err.code == 404:
            return None, etag, 404
        raise


def find_run_id(repo: str, branch: str | None, tag: str | None, timeout: int, interval: int) -> int:
    target_ref = tag or branch
    deadline = time.monotonic() + timeout
    url = f"{API}/repos/{repo}/actions/runs?per_page=10"
    etag: str | None = None
    while True:
        data, etag, status = fetch_json(url, etag)
        if status == 200 and data:
            for run in data.get("workflow_runs", []):
                if target_ref is None or run.get("head_branch") == target_ref:
                    return int(run["id"])
        if time.monotonic() >= deadline:
            raise TimeoutError(f"No se encontró ningún workflow run para {target_ref or 'cualquier ref'} en {timeout}s")
        time.sleep(interval)


def watch_run(repo: str, run_id: int, tag: str | None, interval: int, timeout: int) -> int:
    run_url = f"{API}/repos/{repo}/actions/runs/{run_id}"
    jobs_url = f"{API}/repos/{repo}/actions/runs/{run_id}/jobs"
    deadline = time.monotonic() + timeout
    etag: str | None = None
    last_run: dict | None = None

    while True:
        try:
            data, etag, status = fetch_json(run_url, etag)
        except urllib.error.URLError:
            if time.monotonic() >= deadline:
                print(json.dumps({"error": "network timeout watching run", "run_id": run_id}))
                return 2
            time.sleep(interval)
            continue

        if status == 200 and data:
            last_run = data
            if data.get("status") == "completed":
                break

        if time.monotonic() >= deadline:
            print(json.dumps({"error": "timeout", "run_id": run_id, "last_status": (last_run or {}).get("status")}))
            return 2

        time.sleep(interval)

    jobs_data, _, _ = fetch_json(jobs_url)
    jobs_summary = []
    for j in (jobs_data or {}).get("jobs", []):
        failed_steps = [s["name"] for s in j.get("steps", []) if s.get("conclusion") == "failure"]
        jobs_summary.append(
            {
                "name": j.get("name"),
                "status": j.get("status"),
                "conclusion": j.get("conclusion"),
                "failed_steps": failed_steps,
            }
        )

    release_info = None
    if tag:
        rel_data, _, rel_status = fetch_json(f"{API}/repos/{repo}/releases/tags/{tag}")
        if rel_status == 200 and rel_data:
            release_info = {
                "url": rel_data.get("html_url"),
                "assets": [
                    {
                        "name": a.get("name"),
                        "size": a.get("size"),
                        "url": a.get("browser_download_url"),
                    }
                    for a in rel_data.get("assets", [])
                ],
            }

    conclusion = (last_run or {}).get("conclusion")
    summary = {
        "run_id": run_id,
        "url": (last_run or {}).get("html_url"),
        "branch": (last_run or {}).get("head_branch"),
        "status": (last_run or {}).get("status"),
        "conclusion": conclusion,
        "jobs": jobs_summary,
        "release": release_info,
    }
    print(json.dumps(summary, indent=2, ensure_ascii=False))
    return 0 if conclusion == "success" else 1


def main() -> int:
    parser = argparse.ArgumentParser(description="Watcher silencioso para GitHub Actions")
    parser.add_argument("--repo", default="Alejo343/horizon-mca")
    parser.add_argument("--run-id", type=int, default=None)
    parser.add_argument("--branch", default=None)
    parser.add_argument("--tag", default=None)
    parser.add_argument("--interval", type=int, default=30, help="Segundos entre consultas con ETag (default: 30)")
    parser.add_argument("--timeout", type=int, default=3600, help="Timeout total en segundos (default: 3600)")
    args = parser.parse_args()

    run_id = args.run_id or find_run_id(args.repo, args.branch, args.tag, timeout=180, interval=5)
    return watch_run(args.repo, run_id, args.tag, interval=args.interval, timeout=args.timeout)


if __name__ == "__main__":
    sys.exit(main())
