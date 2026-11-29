mod github;

use github::RepoStatus;

/// يفحص حالة آخر بناء لمستودع واحد.
#[tauri::command]
async fn check_repo(repo: String, token: String) -> Result<RepoStatus, String> {
    github::check_repo(&repo, &token).await
}

/// ينزّل APK لآخر بناء ناجح إلى المجلد المعطى ويعيد مساره.
#[tauri::command]
async fn download_apk(repo: String, token: String, dest_dir: String) -> Result<String, String> {
    github::download_apk(&repo, &token, &dest_dir).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![check_repo, download_apk])
        .run(tauri::generate_context!())
        .expect("فشل تشغيل التطبيق");
}
