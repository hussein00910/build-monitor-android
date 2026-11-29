package com.hussein.buildmonitor

import android.content.Context
import org.json.JSONObject

/** تخزين خاص بالتطبيق: إعدادات الواجهة وآخر بناء تم إبلاغ المستخدم به لكل مستودع. */
object Prefs {
    private const val FILE = "build_monitor"
    private const val KEY_CONFIG = "config"
    private const val KEY_AUTH_WARNED = "auth_warned"

    private fun sp(ctx: Context) = ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    fun saveConfig(ctx: Context, json: String) {
        // نتأكد أنه JSON صالح قبل الحفظ حتى لا يعطّل العامل الدوري
        JSONObject(json)
        sp(ctx).edit().putString(KEY_CONFIG, json).apply()
    }

    data class Config(val token: String, val repos: List<String>)

    fun config(ctx: Context): Config {
        val raw = sp(ctx).getString(KEY_CONFIG, null) ?: return Config("", emptyList())
        return try {
            val o = JSONObject(raw)
            val arr = o.optJSONArray("repos")
            val repos = buildList {
                if (arr != null) for (i in 0 until arr.length()) add(arr.optString(i))
            }
            Config(o.optString("token", ""), repos)
        } catch (_: Exception) {
            Config("", emptyList())
        }
    }

    fun lastSeen(ctx: Context, repo: String): Long = sp(ctx).getLong("seen:$repo", 0L)

    fun setLastSeen(ctx: Context, repo: String, runId: Long) {
        sp(ctx).edit().putLong("seen:$repo", runId).apply()
    }

    /** يرفع آخر معرّف مُشاهَد فقط (المعرّفات تتزايد)، حتى لا نعيد الإشعار عن بناء قديم. */
    fun markSeen(ctx: Context, repo: String, runId: Long) {
        if (runId > lastSeen(ctx, repo)) setLastSeen(ctx, repo, runId)
    }

    fun authWarned(ctx: Context) = sp(ctx).getBoolean(KEY_AUTH_WARNED, false)

    fun setAuthWarned(ctx: Context, v: Boolean) {
        sp(ctx).edit().putBoolean(KEY_AUTH_WARNED, v).apply()
    }
}
