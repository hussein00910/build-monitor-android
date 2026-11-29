package com.hussein.buildmonitor

import android.content.Context
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.TimeUnit

/**
 * فحص دوري (كل 15 دقيقة، وهو أقل فاصل يسمح به أندرويد) لآخر بناء مكتمل في كل مستودع.
 * يعمل حتى والتطبيق مغلق، ويُرسل إشعاراً عند ظهور بناء جديد.
 */
class BuildCheckWorker(ctx: Context, params: WorkerParameters) : Worker(ctx, params) {

    override fun doWork(): Result {
        val ctx = applicationContext
        val cfg = Prefs.config(ctx)
        if (cfg.token.isBlank() || cfg.repos.isEmpty()) return Result.success()

        var authFailed = false
        var anyOk = false
        for (repo in cfg.repos) {
            if (!REPO_RE.matches(repo)) continue
            try {
                when (val r = latestCompleted(repo, cfg.token)) {
                    is Fetch.AuthError -> authFailed = true
                    is Fetch.NotFound, is Fetch.Failed -> Unit
                    is Fetch.Run -> {
                        anyOk = true
                        handle(ctx, repo, r)
                    }
                }
            } catch (_: Exception) {
                // انقطاع شبكة أو استجابة غير متوقعة: نتجاهل ونحاول في الدورة التالية
            }
        }

        if (anyOk) Prefs.setAuthWarned(ctx, false)
        if (authFailed && !Prefs.authWarned(ctx)) {
            Prefs.setAuthWarned(ctx, true)
            Notifier.post(ctx, AUTH_NOTIF_ID, "تعذّر فحص البناء", "رمز GitHub غير صالح أو منتهي. افتح التطبيق وحدّثه.")
        }
        return Result.success()
    }

    private fun handle(ctx: Context, repo: String, r: Fetch.Run) {
        val last = Prefs.lastSeen(ctx, repo)
        if (r.id <= last) return
        Prefs.setLastSeen(ctx, repo, r.id)
        if (last == 0L) return // أول مرة: نسجّل خط الأساس بلا إشعار

        val short = repo.substringAfter('/')
        when (r.conclusion) {
            "success" -> Notifier.post(
                ctx, repo.hashCode(), "اكتمل البناء ✅ $short",
                "${r.title} · ${r.branch}\nافتح التطبيق لتنزيل الـ APK وتثبيته.",
            )
            "failure", "timed_out" -> Notifier.post(
                ctx, repo.hashCode(), "فشل البناء ❌ $short",
                "${r.title} · ${r.branch}",
            )
            else -> Unit // ملغى أو متخطّى: لا إزعاج
        }
    }

    private sealed class Fetch {
        data class Run(val id: Long, val title: String, val branch: String, val conclusion: String) : Fetch()
        object AuthError : Fetch()
        object NotFound : Fetch()
        object Failed : Fetch()
    }

    private fun latestCompleted(repo: String, token: String): Fetch {
        val conn = URL("https://api.github.com/repos/$repo/actions/runs?per_page=10")
            .openConnection() as HttpURLConnection
        try {
            conn.connectTimeout = 15_000
            conn.readTimeout = 20_000
            conn.setRequestProperty("Accept", "application/vnd.github+json")
            conn.setRequestProperty("X-GitHub-Api-Version", "2022-11-28")
            conn.setRequestProperty("User-Agent", "build-monitor-android")
            conn.setRequestProperty("Authorization", "Bearer $token")
            return when (conn.responseCode) {
                200 -> parse(conn.inputStream.bufferedReader().use { it.readText() })
                401, 403 -> Fetch.AuthError
                404 -> Fetch.NotFound
                else -> Fetch.Failed
            }
        } finally {
            conn.disconnect()
        }
    }

    private fun parse(body: String): Fetch {
        val runs = JSONObject(body).optJSONArray("workflow_runs") ?: return Fetch.Failed
        for (i in 0 until runs.length()) {
            val o = runs.getJSONObject(i)
            if (o.optString("status") == "completed") {
                return Fetch.Run(
                    id = o.getLong("id"),
                    title = o.optString("display_title", o.optString("name", "")),
                    branch = o.optString("head_branch", ""),
                    conclusion = o.optString("conclusion", ""),
                )
            }
        }
        return Fetch.Failed
    }

    companion object {
        private const val WORK_NAME = "build-check"
        private const val AUTH_NOTIF_ID = 7001
        private val REPO_RE = Regex("^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$")

        fun schedule(ctx: Context) {
            val req = PeriodicWorkRequest.Builder(BuildCheckWorker::class.java, 15, TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            // KEEP: لا نعيد ضبط المؤقّت عند كل فتح للتطبيق
            WorkManager.getInstance(ctx)
                .enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.KEEP, req)
        }
    }
}
