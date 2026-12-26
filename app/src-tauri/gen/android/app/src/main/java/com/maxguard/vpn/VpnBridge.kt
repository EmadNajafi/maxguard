package com.maxguard.vpn

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.os.Build
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Called straight from Rust (src/android.rs) through JNI. Tauri's own plugin
 * calls need an open screen; these also work after the app was swiped away
 * from the recent apps while the VPN goes on.
 */
object VpnBridge {
    private lateinit var app: Context

    /** The screen the user sees now, if any. */
    @Volatile private var shown: Activity? = null

    /** [a] is on screen now; its onResume may have come before this. */
    fun init(a: Activity) {
        app = a.applicationContext
        shown = a
        register()
    }

    /** Hands this class to Rust. */
    @JvmStatic external fun register()

    fun onShown(a: Activity) { shown = a }
    fun onHidden(a: Activity) { if (shown === a) shown = null }

    /** Starts the VPN and waits for it. Returns "" or what went wrong. Not for
     *  the main thread, which the service itself needs to start. */
    @JvmStatic fun start(socksPort: Int, title: String, text: String, stopLabel: String): String {
        MaxGuardVpnService.lastError = null
        MaxGuardVpnService.wanted = true
        val i = Intent(app, MaxGuardVpnService::class.java)
            .setAction(MaxGuardVpnService.ACTION_START)
            .putExtra("socksPort", socksPort)
            .putExtra("title", title)
            .putExtra("text", text)
            .putExtra("stopLabel", stopLabel)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) app.startForegroundService(i) else app.startService(i)
        } catch (e: Exception) {
            return e.message ?: e.toString()
        }
        var waited = 0
        while (!MaxGuardVpnService.running && MaxGuardVpnService.wanted && MaxGuardVpnService.lastError == null && waited < 8000) {
            Thread.sleep(100); waited += 100
        }
        return if (MaxGuardVpnService.running) "" else MaxGuardVpnService.lastError ?: "VPN did not start"
    }

    @JvmStatic fun stop() {
        // Also stops a start that is still on its way: the service handles
        // both in order, and checks `wanted` itself.
        val started = MaxGuardVpnService.wanted || MaxGuardVpnService.running
        MaxGuardVpnService.wanted = false
        if (!started) return
        try {
            app.startService(Intent(app, MaxGuardVpnService::class.java).setAction(MaxGuardVpnService.ACTION_STOP))
        } catch (_: IllegalStateException) {
            // In the background with no service running: nothing to stop.
        }
    }

    /** JSON: is the VPN up, is the app on screen, and the current network's
     *  DNS servers. This app is outside its own VPN, so those are the Wi-Fi's
     *  or mobile network's even while connected. Also which network that is
     *  (0: none) and how many packets apps sent into the tunnel. */
    @JvmStatic fun status(): String {
        val dns = JSONArray()
        var net = 0L
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            val cm = app.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            net = try { cm.activeNetwork?.networkHandle ?: 0L } catch (_: Throwable) { 0L }
            cm.getLinkProperties(cm.activeNetwork)?.dnsServers?.forEach { dns.put(it.hostAddress) }
        }
        // Never fails: without an answer the app would take the VPN for stopped.
        val packets = try {
            if (MaxGuardVpnService.running) TProxyService.TProxyGetStats()?.getOrNull(0) ?: 0L else 0L
        } catch (_: Throwable) { 0L }
        return JSONObject().put("net", net).put("packets", packets).put("running", MaxGuardVpnService.running).put("visible", shown != null).put("dns", dns).toString()
    }

    /** Opens Android's installer for [path]. Returns "" or what went wrong.
     *  Android only lets an app that is on screen open it: after a download
     *  that ended in the background this does nothing, and the user taps
     *  Install when back. */
    @JvmStatic fun installApk(path: String): String {
        val a = shown ?: return ""
        return try {
            val uri = FileProvider.getUriForFile(app, app.packageName + ".fileprovider", File(path))
            a.startActivity(
                Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            ""
        } catch (e: Exception) {
            e.message ?: e.toString()
        }
    }

    @JvmStatic fun notifyUser(title: String, text: String) {
        MaxGuardVpnService.alert(app, title, text)
    }
}
