//! منطق GitHub: جلب آخر تشغيلات Actions، تحديد مصدر ملف APK، وتنزيله.
//!
//! هذا الملف لا يعتمد على Tauri عمداً، ليسهل اختباره بمعزل عن بقية التطبيق.

use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;

const API: &str = "https://api.github.com";

// ───────────────────────── أنواع الإخراج (تُرسل للواجهة) ─────────────────────────

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct RunInfo {
    pub id: u64,
    pub title: String,
    pub branch: String,
    pub sha: String,
    pub conclusion: String,
    pub finished_at: String,
    pub url: String,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct ApkSource {
    /// "artifact" أو "release"
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct RepoStatus {
    pub repo: String,
    /// آخر تشغيل مكتمل
    pub run: Option<RunInfo>,
    /// هل يوجد تشغيل أحدث ما زال جارياً؟
    pub in_progress: bool,
    /// مصدر الـ APK المحتمل (إن وُجد)
    pub apk: Option<ApkSource>,
    /// سبب غياب الـ APK إن حدث خطأ أثناء البحث عنه
    pub apk_note: Option<String>,
}

// ───────────────────────── أنواع استجابة GitHub ─────────────────────────

#[derive(Deserialize)]
struct RunsResp {
    workflow_runs: Vec<RawRun>,
}

#[derive(Deserialize)]
struct RawRun {
    id: u64,
    display_title: Option<String>,
    name: Option<String>,
    head_branch: Option<String>,
    head_sha: String,
    status: Option<String>,
    conclusion: Option<String>,
    updated_at: String,
    html_url: String,
}

#[derive(Deserialize)]
struct ArtifactsResp {
    artifacts: Vec<Artifact>,
}

#[derive(Deserialize, Debug, Clone)]
struct Artifact {
    name: String,
    expired: bool,
    archive_download_url: String,
}

#[derive(Deserialize)]
struct ReleaseResp {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    /// رابط API للأصل (يعمل مع المستودعات الخاصة عند إرسال Accept: octet-stream)
    url: String,
}

// ───────────────────────── دوال مساعدة نقيّة (قابلة للاختبار) ─────────────────────────

/// يقبل `owner/repo` أو رابط GitHub كاملاً، ويعيد (owner, repo).
pub fn parse_repo(input: &str) -> Result<(String, String), String> {
    let mut s = input.trim();
    for prefix in ["https://github.com/", "http://github.com/", "github.com/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    let s = s.trim_matches('/');
    let mut parts = s.split('/');
    let owner = parts.next().unwrap_or("");
    let repo = parts.next().unwrap_or("").trim_end_matches(".git");
    let valid = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    };
    if valid(owner) && valid(repo) {
        Ok((owner.to_string(), repo.to_string()))
    } else {
        Err("اكتب المستودع بصيغة owner/repo أو الصق رابطه".to_string())
    }
}

/// يختار ملف APK من قائمة أسماء داخل ملف مضغوط: يفضّل universal ثم arm64 ثم الأول.
pub fn pick_apk_entry(names: &[String]) -> Option<usize> {
    let apks: Vec<(usize, String)> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| n.to_lowercase().ends_with(".apk"))
        .map(|(i, n)| (i, n.to_lowercase()))
        .collect();
    apks.iter()
        .find(|(_, n)| n.contains("universal"))
        .or_else(|| apks.iter().find(|(_, n)| n.contains("arm64")))
        .or_else(|| apks.first())
        .map(|(i, _)| *i)
}

/// يرتّب الـ Artifacts غير المنتهية: ما يوحي اسمه بأنه APK/أندرويد أولاً.
fn ordered_artifacts(list: &[Artifact]) -> Vec<&Artifact> {
    let hint = |a: &Artifact| {
        let n = a.name.to_lowercase();
        n.contains("apk") || n.contains("android")
    };
    let mut v: Vec<&Artifact> = list.iter().filter(|a| !a.expired).collect();
    v.sort_by_key(|a| !hint(a)); // الترتيب مستقر: false (أي المطابق) أولاً
    v
}

/// يستخرج ملف APK من بايتات ملف zip. يعيد (اسم الملف، محتواه).
fn extract_apk(bytes: &[u8]) -> Result<Option<(String, Vec<u8>)>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("الملف المنزَّل ليس zip صالحاً: {e}"))?;
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).map(|f| f.name().to_string()).unwrap_or_default())
        .collect();
    let Some(idx) = pick_apk_entry(&names) else {
        return Ok(None);
    };
    let mut file = zip.by_index(idx).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(file.size() as usize);
    file.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(Some((names[idx].clone(), out)))
}

fn to_run_info(r: &RawRun) -> RunInfo {
    RunInfo {
        id: r.id,
        title: r
            .display_title
            .clone()
            .or_else(|| r.name.clone())
            .unwrap_or_default(),
        branch: r.head_branch.clone().unwrap_or_default(),
        sha: r.head_sha.chars().take(7).collect(),
        conclusion: r.conclusion.clone().unwrap_or_default(),
        finished_at: r.updated_at.clone(),
        url: r.html_url.clone(),
    }
}

fn http_error(status: reqwest::StatusCode, what: &str) -> String {
    match status.as_u16() {
        401 => "الرمز غير صالح أو منتهي الصلاحية".to_string(),
        403 => "ممنوع الوصول: صلاحيات الرمز ناقصة أو تجاوزت حدّ الطلبات".to_string(),
        404 => "المستودع غير موجود، أو الرمز لا يملك صلاحية الوصول إليه".to_string(),
        c => format!("فشل {what} (رمز الحالة {c})"),
    }
}

/// يعرض سلسلة الأسباب كاملة (reqwest يخفي السبب الفعلي في Display الافتراضي).
fn err_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        out.push_str(" ← ");
        out.push_str(&c.to_string());
        cur = c.source();
    }
    out
}

fn safe_file_part(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect()
}

// ───────────────────────── طبقة الشبكة ─────────────────────────

fn client(token: &str, follow_redirects: bool) -> Result<reqwest::Client, String> {
    use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION};
    let mut h = HeaderMap::new();
    h.insert(ACCEPT, HeaderValue::from_static("application/vnd.github+json"));
    h.insert(
        "X-GitHub-Api-Version",
        HeaderValue::from_static("2022-11-28"),
    );
    let token = token.trim();
    if !token.is_empty() {
        let mut v = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "الرمز يحتوي على أحرف غير صالحة".to_string())?;
        v.set_sensitive(true);
        h.insert(AUTHORIZATION, v);
    }
    let mut b = reqwest::Client::builder()
        .user_agent("build-monitor-android/0.1")
        .default_headers(h)
        .timeout(Duration::from_secs(300));
    if !follow_redirects {
        b = b.redirect(reqwest::redirect::Policy::none());
    }
    b.build().map_err(|e| e.to_string())
}

async fn get_json<T: serde::de::DeserializeOwned>(
    c: &reqwest::Client,
    url: &str,
    what: &str,
) -> Result<T, String> {
    let resp = c
        .get(url)
        .send()
        .await
        .map_err(|e| format!("تعذّر الاتصال بـ GitHub: {}", err_chain(&e)))?;
    if !resp.status().is_success() {
        return Err(http_error(resp.status(), what));
    }
    resp.json::<T>()
        .await
        .map_err(|e| format!("استجابة غير متوقعة من GitHub: {}", err_chain(&e)))
}

/// ينزّل بايتات من رابط يتطلب توثيقاً ثم يعيد التوجيه لتخزين خارجي.
/// نتتبّع إعادة التوجيه يدوياً حتى لا يُرسل الرمز إلى المضيف الثاني أبداً.
async fn fetch_bytes(token: &str, url: &str, octet_stream: bool) -> Result<Vec<u8>, String> {
    let api = client(token, false)?;
    let mut req = api.get(url);
    if octet_stream {
        req = req.header(reqwest::header::ACCEPT, "application/octet-stream");
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("تعذّر الاتصال بـ GitHub: {}", err_chain(&e)))?;
    let status = resp.status();
    if status.is_redirection() {
        let loc = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or("استجابة إعادة توجيه بلا عنوان")?
            .to_string();
        let plain = reqwest::Client::builder()
            .user_agent("build-monitor-android/0.1")
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| e.to_string())?;
        let r2 = plain
            .get(&loc)
            .send()
            .await
            .map_err(|e| format!("تعذّر التنزيل: {}", err_chain(&e)))?;
        if !r2.status().is_success() {
            return Err(http_error(r2.status(), "التنزيل"));
        }
        return r2
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("انقطع التنزيل: {}", err_chain(&e)));
    }
    if !status.is_success() {
        return Err(http_error(status, "التنزيل"));
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| format!("انقطع التنزيل: {}", err_chain(&e)))
}

async fn latest_runs(
    c: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Result<Vec<RawRun>, String> {
    let url = format!("{API}/repos/{owner}/{repo}/actions/runs?per_page=10");
    let resp: RunsResp = get_json(c, &url, "جلب التشغيلات").await?;
    Ok(resp.workflow_runs)
}

fn first_completed(runs: &[RawRun]) -> Option<&RawRun> {
    runs.iter().find(|r| r.status.as_deref() == Some("completed"))
}

async fn release_apk(
    c: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Option<Asset> {
    let url = format!("{API}/repos/{owner}/{repo}/releases/latest");
    let rel: ReleaseResp = get_json(c, &url, "جلب الإصدار").await.ok()?;
    rel.assets
        .into_iter()
        .find(|a| a.name.to_lowercase().ends_with(".apk"))
}

// ───────────────────────── الواجهة العامة ─────────────────────────

pub async fn check_repo(repo: &str, token: &str) -> Result<RepoStatus, String> {
    let (owner, name) = parse_repo(repo)?;
    let c = client(token, true)?;
    let runs = latest_runs(&c, &owner, &name).await?;

    let in_progress = runs
        .first()
        .map(|r| r.status.as_deref() != Some("completed"))
        .unwrap_or(false);
    let latest = first_completed(&runs);
    let run = latest.map(to_run_info);

    let mut apk = None;
    let mut apk_note = None;
    if let Some(r) = latest {
        if r.conclusion.as_deref() == Some("success") {
            let url = format!("{API}/repos/{owner}/{name}/actions/runs/{}/artifacts", r.id);
            match get_json::<ArtifactsResp>(&c, &url, "جلب الملفات المرفقة").await {
                Ok(list) => {
                    if let Some(a) = ordered_artifacts(&list.artifacts).first() {
                        apk = Some(ApkSource { kind: "artifact".into(), name: a.name.clone() });
                    }
                }
                Err(e) => apk_note = Some(e),
            }
            if apk.is_none() {
                if let Some(a) = release_apk(&c, &owner, &name).await {
                    apk = Some(ApkSource { kind: "release".into(), name: a.name });
                    apk_note = None;
                }
            }
            if apk.is_none() && apk_note.is_none() {
                apk_note = Some("لا توجد ملفات مرفقة (Artifacts) ولا ملف APK في آخر Release".into());
            }
        }
    }

    Ok(RepoStatus {
        repo: format!("{owner}/{name}"),
        run,
        in_progress,
        apk,
        apk_note,
    })
}

/// ينزّل أحدث APK لآخر بناء ناجح إلى `dest_dir` ويعيد مساره الكامل.
pub async fn download_apk(repo: &str, token: &str, dest_dir: &str) -> Result<String, String> {
    let (owner, name) = parse_repo(repo)?;
    let c = client(token, true)?;
    let runs = latest_runs(&c, &owner, &name).await?;
    let run = first_completed(&runs)
        .filter(|r| r.conclusion.as_deref() == Some("success"))
        .ok_or("لا يوجد بناء ناجح لتنزيله")?;

    let file_name = format!(
        "{}-{}-{}.apk",
        safe_file_part(&owner),
        safe_file_part(&name),
        run.id
    );
    let dest = Path::new(dest_dir);
    std::fs::create_dir_all(dest).map_err(|e| format!("تعذّر إنشاء مجلد التنزيل: {e}"))?;
    let out_path = dest.join(file_name);

    // 1) الملفات المرفقة بالتشغيل
    let url = format!("{API}/repos/{owner}/{name}/actions/runs/{}/artifacts", run.id);
    if let Ok(list) = get_json::<ArtifactsResp>(&c, &url, "جلب الملفات المرفقة").await {
        for a in ordered_artifacts(&list.artifacts) {
            let zip_bytes = fetch_bytes(token, &a.archive_download_url, false).await?;
            if let Some((_, apk)) = extract_apk(&zip_bytes)? {
                std::fs::write(&out_path, apk).map_err(|e| format!("تعذّر حفظ الملف: {e}"))?;
                return Ok(out_path.to_string_lossy().into_owned());
            }
        }
    }

    // 2) بديل: ملف APK في آخر Release
    if let Some(asset) = release_apk(&c, &owner, &name).await {
        let bytes = fetch_bytes(token, &asset.url, true).await?;
        std::fs::write(&out_path, bytes).map_err(|e| format!("تعذّر حفظ الملف: {e}"))?;
        return Ok(out_path.to_string_lossy().into_owned());
    }

    Err("لم أجد ملف APK في آخر بناء ناجح".to_string())
}

// ───────────────────────── الاختبارات ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parse_repo_accepts_slug_and_url() {
        let ok = Ok(("hussein00910".to_string(), "build-monitor-android".to_string()));
        assert_eq!(parse_repo("hussein00910/build-monitor-android"), ok);
        assert_eq!(parse_repo("  https://github.com/hussein00910/build-monitor-android/ "), ok);
        assert_eq!(parse_repo("github.com/hussein00910/build-monitor-android.git"), ok);
        assert_eq!(
            parse_repo("https://github.com/hussein00910/build-monitor-android/actions"),
            ok
        );
    }

    #[test]
    fn parse_repo_rejects_garbage() {
        assert!(parse_repo("").is_err());
        assert!(parse_repo("onlyowner").is_err());
        assert!(parse_repo("a b/c").is_err());
        assert!(parse_repo("owner/re po").is_err());
    }

    #[test]
    fn pick_apk_prefers_universal_then_arm64() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_apk_entry(&n(&["readme.txt"])), None);
        assert_eq!(pick_apk_entry(&n(&["a/app-x86.apk", "a/app-arm64.apk"])), Some(1));
        assert_eq!(
            pick_apk_entry(&n(&["app-arm64.apk", "app-universal-debug.apk"])),
            Some(1)
        );
        assert_eq!(pick_apk_entry(&n(&["x.txt", "only.APK"])), Some(1));
    }

    #[test]
    fn artifacts_are_ordered_and_expired_dropped() {
        let a = |name: &str, expired: bool| Artifact {
            name: name.into(),
            expired,
            archive_download_url: format!("https://x/{name}"),
        };
        let list = vec![a("test-report", false), a("app-apk", false), a("old-apk", true)];
        let names: Vec<_> = ordered_artifacts(&list).iter().map(|x| x.name.clone()).collect();
        assert_eq!(names, vec!["app-apk", "test-report"]);
    }

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn extract_apk_from_zip() {
        let z = make_zip(&[("notes.txt", b"hi"), ("out/app-universal-debug.apk", b"PK-apk-bytes")]);
        let (name, data) = extract_apk(&z).unwrap().unwrap();
        assert_eq!(name, "out/app-universal-debug.apk");
        assert_eq!(data, b"PK-apk-bytes");
    }

    #[test]
    fn extract_apk_none_and_invalid() {
        assert!(extract_apk(&make_zip(&[("a.txt", b"x")])).unwrap().is_none());
        assert!(extract_apk(b"not a zip").is_err());
    }

    #[test]
    fn err_chain_includes_sources() {
        #[derive(Debug)]
        struct Inner;
        impl std::fmt::Display for Inner {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "inner cause") }
        }
        impl std::error::Error for Inner {}
        #[derive(Debug)]
        struct Outer(Inner);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "outer") }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
        }
        assert_eq!(err_chain(&Outer(Inner)), "outer ← inner cause");
    }

    #[test]
    fn runs_json_parses() {
        let j = r#"{"total_count":1,"workflow_runs":[{"id":42,"name":"Build","display_title":"Fix icon",
          "head_branch":"main","head_sha":"abcdef1234567","status":"completed","conclusion":"success",
          "updated_at":"2026-11-29T10:00:00Z","html_url":"https://github.com/o/r/actions/runs/42","extra":1}]}"#;
        let r: RunsResp = serde_json::from_str(j).unwrap();
        let info = to_run_info(first_completed(&r.workflow_runs).unwrap());
        assert_eq!(info.id, 42);
        assert_eq!(info.title, "Fix icon");
        assert_eq!(info.sha, "abcdef1");
        assert_eq!(info.conclusion, "success");
    }
}
