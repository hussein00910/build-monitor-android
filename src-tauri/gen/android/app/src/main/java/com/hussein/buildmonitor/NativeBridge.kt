package com.hussein.buildmonitor

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.webkit.JavascriptInterface
import androidx.core.content.FileProvider
import java.io.File

/**
 * الجسر بين الواجهة (JavaScript) وأندرويد. يُعرَّض باسم window.AndroidBridge.
 * كل الدوال تُستدعى من خيط خلفي، لذا أي عمل على الواجهة يمرّ عبر runOnUiThread.
 */
class NativeBridge(private val activity: MainActivity) {

    private val apkDir: File get() = File(activity.cacheDir, "apk")

    @JavascriptInterface
    fun saveConfig(json: String) {
        try {
            Prefs.saveConfig(activity, json)
            BuildCheckWorker.schedule(activity)
        } catch (_: Exception) {
            // JSON غير صالح: نتجاهله ولا نعطّل التطبيق
        }
    }

    /** آخر بناء شاهده المستخدم في التطبيق؛ لا نُشعره بما هو أقدم منه. */
    @JavascriptInterface
    fun markSeen(repo: String, runId: String) {
        val id = runId.toLongOrNull() ?: return
        Prefs.markSeen(activity, repo, id)
    }

    /** مجلد تنزيل الـ APK داخل ذاكرة التطبيق المؤقتة (يغطّيه FileProvider في القالب). */
    @JavascriptInterface
    fun cacheDir(): String = apkDir.absolutePath

    @JavascriptInterface
    fun canInstall(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || activity.packageManager.canRequestPackageInstalls()

    @JavascriptInterface
    fun requestInstallPermission() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        activity.runOnUiThread {
            activity.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}"))
            )
        }
    }

    @JavascriptInterface
    fun requestNotifications() {
        activity.runOnUiThread { activity.requestNotificationPermission() }
    }

    /** يفتح مثبّت النظام للملف. يعيد نصاً فارغاً عند النجاح، أو رسالة خطأ. */
    @JavascriptInterface
    fun installApk(path: String): String {
        return try {
            val file = File(path).canonicalFile
            val dir = apkDir.canonicalFile
            if (file.parentFile != dir || !file.isFile || !file.name.endsWith(".apk")) {
                return "مسار الملف غير مسموح"
            }
            // ننظّف الإصدارات المنزَّلة سابقاً كي لا تتراكم
            dir.listFiles { f -> f.isFile && f.name.endsWith(".apk") && f != file }?.forEach { it.delete() }

            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val intent = Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            activity.runOnUiThread { activity.startActivity(intent) }
            ""
        } catch (e: Exception) {
            "تعذّر فتح المثبّت: ${e.message ?: e.javaClass.simpleName}"
        }
    }
}
